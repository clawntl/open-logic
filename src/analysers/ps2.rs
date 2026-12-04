//! PS/2 keyboards and mice, both directions.

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Ps2 {
    pub clk: usize,
    pub data: usize,
}

impl Default for Ps2 {
    fn default() -> Self {
        Self { clk: 0, data: 1 }
    }
}

impl Ps2 {
    fn show(&self, s: &mut Signal, start: u64, end: u64, bits: &[bool], host: bool) -> R<()> {
        // 8 data bits, parity, stop
        let v = from_lsb(&bits[..8]);
        let parity_ok = bits[..9].iter().filter(|b| **b).count() % 2 == 1;
        let after = match (parity_ok, bits[9]) {
            (false, _) => " (parity error)",
            (_, false) => " (no stop bit)",
            _ => "",
        };
        let f = frame(self.data, start, end, if host { "host" } else { "device" }).num(v, 8).after(after).bad(!after.is_empty());
        s.put(if host { f.before("To device ") } else { f })
    }
}

impl Decoder for Ps2 {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Clock", &mut self.clk);
        f.channel("Data", &mut self.data);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.clk, self.data])?;
        distinct(&[self.clk, self.data])?;
        s.resolve(30.0, 2.0)?;
        // clocks are 60 to 100 µs apart; a host asks to send by keeping the clock low for 100 µs
        let (gap, hold) = (s.us(250.0) as u64, s.us(70.0));
        let mut pos = s.start();
        loop {
            let p = pulse(s, self.clk, pos, false)?;
            pos = p.end;
            let host = p.len() >= hold && !s.level(self.data, p.end)?;
            let start = p.start;
            if !host && s.level_before(self.data, p.start)? && s.level(self.data, p.start)? {
                continue; // no start bit
            }
            // host: data is read while the clock is high; device: before it goes low
            let mut bits = Vec::new();
            let want = if host { 11 } else { 10 };
            let mut end = p.end;
            while bits.len() < want {
                let limit = if host && bits.is_empty() { pos + s.us(20_000.0) as u64 } else { pos + gap };
                let Some(p) = pulse_until(s, self.clk, pos, false, limit)? else { break };
                let at = if host { p.end } else { p.start };
                // the acknowledge is read in the middle of its pulse
                let at = if host && bits.len() == 10 { (p.start + p.end) / 2 } else { at };
                bits.push(s.level(self.data, at)?);
                (pos, end) = (p.end, p.end);
            }
            if bits.len() < want {
                s.put(frame(self.data, start, end, "error").text(format!("{} of {want} bits", bits.len())).error())?;
                continue;
            }
            self.show(s, start, end, &bits, host)?;
            if host {
                let no = bits[10];
                s.put(frame(self.data, end, end, "ack").word(if no { "No acknowledge" } else { "Acknowledge" }).bad(no))?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn both_ways() {
        let mut w = Wave::new(1e6, 3);
        w.us(500.0);
        let device = |w: &mut Wave, v: u8, bad: bool| {
            let mut b = vec![false];
            b.extend(bytes(v));
            b.extend([(v.count_ones() % 2 == 0) != bad, true]);
            for x in b {
                w.set(1, x).us(20.0).set(0, false).us(40.0).set(0, true).us(20.0);
            }
            w.us(1000.0);
        };
        device(&mut w, 0x1C, false);
        device(&mut w, 0xF0, true);
        // host: clock low 120 µs, data low, clock released; the device clocks
        w.set(0, false).us(120.0).set(1, false).us(5.0).set(0, true).us(300.0);
        let v = 0xEDu8;
        let mut b = bytes(v);
        b.extend([v.count_ones() % 2 == 0, true]);
        for x in b {
            w.set(0, false).us(5.0).set(1, x).us(35.0).set(0, true).us(40.0);
        }
        w.set(1, false).us(10.0).set(0, false).us(40.0).set(0, true).set(1, true).us(1000.0);
        assert_eq!(said(&Ps2::default(), &w), "0x1C, !0xF0 (parity error), To device 0xED, Acknowledge");
    }
}
