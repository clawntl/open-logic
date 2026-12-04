//! Parallel data, with or without a clock.

use super::common::*;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Edge {
    Rising,
    Falling,
    Both,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Parallel {
    pub clk: Option<usize>,
    pub edge: Edge,
    pub data: [Option<usize>; 8],
}

impl Default for Parallel {
    fn default() -> Self {
        Self { clk: Some(7), edge: Edge::Rising, data: [Some(0), Some(1), Some(2), Some(3), Some(4), Some(5), Some(6), None] }
    }
}

impl Parallel {
    fn value(&self, s: &mut Signal, t: u64) -> R<u64> {
        let mut v = 0;
        for (i, ch) in self.data.iter().enumerate() {
            if let Some(ch) = ch {
                v |= (s.level(*ch, t)? as u64) << i;
            }
        }
        Ok(v)
    }
}

impl Decoder for Parallel {
    fn fields(&mut self, f: &mut Fields) {
        f.optional("Clock", &mut self.clk);
        if self.clk.is_some() || matches!(f, Fields::Tidy) {
            f.choice("Valid on", &mut self.edge, &[(Edge::Rising, "Rising edge"), (Edge::Falling, "Falling edge"), (Edge::Both, "Both")]);
        }
        for (d, label) in self.data.iter_mut().zip(["D0", "D1", "D2", "D3", "D4", "D5", "D6", "D7"]) {
            f.optional(label, d);
        }
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        let mut all = self.data.to_vec();
        all.push(self.clk);
        s.open_some(&all)?;
        let data: Vec<usize> = self.data.iter().flatten().copied().collect();
        let Some(&ch) = data.first() else { return config("Choose at least one data channel.") };
        let bits = self.data.iter().rposition(|d| d.is_some()).map_or(1, |i| i as u32 + 1);
        let mut pos = s.start();
        let Some(clk) = self.clk else {
            // one result for as long as nothing changes
            loop {
                let v = self.value(s, pos)?;
                let (end, stop) = match s.next_any(&data, pos) {
                    Ok(e) => (e, None),
                    Err(Stop::End) => (s.end(), Some(Stop::End)),
                    Err(e) => return Err(e),
                };
                s.put(frame(ch, pos, end, "data").num(v, bits))?;
                if let Some(stop) = stop {
                    return Err(stop);
                }
                pos = end;
            }
        };
        let mut period = 2;
        loop {
            let e = s.next_edge(clk, pos)?;
            pos = e;
            let up = s.level(clk, e)?;
            if up && self.edge == Edge::Falling || !up && self.edge == Edge::Rising {
                continue;
            }
            // when data changes at the clock edge itself, what was there before counts
            let before = e.saturating_sub(1).max(s.start());
            let v = self.value(s, before)?;
            let mut end = s.end_by(clk, e, e + period)?;
            if self.edge != Edge::Both && end < e + period {
                end = s.end_by(clk, end, e + period)?;
            }
            period = (end - e).max(2) * 2;
            s.put(frame(ch, e, end, "data").num(v, bits))?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn words() {
        let mut w = Wave::new(1e6, 0);
        w.us(20.0);
        for v in [0x12u64, 0x7F, 0x00] {
            for i in 0..7 {
                w.set(i, v >> i & 1 == 1);
            }
            w.us(5.0).set(7, true).us(5.0).set(7, false);
        }
        w.us(5.0);
        assert_eq!(said(&Parallel::default(), &w), "0x12, 0x7F, 0x00");
        let a = Parallel { clk: None, data: [Some(0), Some(1), Some(2), None, None, None, None, None], ..Default::default() };
        assert_eq!(said(&a, &w), "0x0, 0x2, 0x7, 0x0");
    }
}
