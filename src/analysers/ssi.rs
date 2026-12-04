//! SSI encoders: the data comes out on rising clock edges, the pauses separate the words.

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Ssi {
    pub clk: usize,
    pub data: usize,
    pub bits: u32,
    pub gray: bool,
}

impl Default for Ssi {
    fn default() -> Self {
        Self { clk: 0, data: 1, bits: 13, gray: false }
    }
}

pub fn from_gray(v: u64) -> u64 {
    (0..6).fold(v, |v, i| v ^ v >> (1 << i))
}

impl Decoder for Ssi {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Clock", &mut self.clk);
        f.channel("Data", &mut self.data);
        f.number("Bits", &mut self.bits, 1..=64, "");
        f.choice("Code", &mut self.gray, &[(false, "Binary"), (true, "Gray")]);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.clk, self.data])?;
        distinct(&[self.clk, self.data])?;
        let mut pos = s.start();
        loop {
            // the clock rests high
            let first = s.edge_to(self.clk, pos, false)?;
            let (mut fall, mut bits, mut v, mut ended) = (first, 0, 0u64, None);
            let mut end = first;
            while ended.is_none() {
                let rise = s.next_edge(self.clk, fall)?;
                let low = rise - fall;
                let next = match s.edge_until(self.clk, rise, rise + low * 10) {
                    Ok(n) => n,
                    Err(Stop::End) if s.end() > rise + low => None,
                    Err(e) => return Err(e),
                };
                let at = (rise + low * 3 / 4).min(next.unwrap_or(u64::MAX) - 1).max(rise);
                if bits < self.bits {
                    v = v << 1 | s.level(self.data, at)? as u64;
                    end = rise + low;
                }
                bits += 1;
                match next {
                    Some(n) => fall = n,
                    None => ended = Some(rise),
                }
            }
            pos = ended.unwrap_or(pos);
            if bits < self.bits {
                s.put(frame(self.data, first, end, "error").text(format!("{bits} of {} bits", self.bits)).error())?;
                continue;
            }
            let v = if self.gray { from_gray(v) } else { v };
            s.put(frame(self.data, first, end, "position").num(v, self.bits).number())?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn words() {
        for v in 0..64u64 {
            assert_eq!(from_gray(v ^ v >> 1), v);
        }
        let mut w = Wave::new(4e6, 3);
        w.us(50.0);
        for (v, n) in [(0x1ABCu64, 13), (0x0555, 14), (0x7, 3)] {
            w.set(0, false).us(1.0);
            for b in msb(v, n) {
                w.set(0, true).us(0.25).set(1, b).us(0.75).set(0, false).us(1.0);
            }
            // a last pulse without data
            if n == 14 {
                w.set(0, true).us(1.0).set(0, false).us(1.0);
            }
            w.set(0, true).us(30.0);
        }
        assert_eq!(said(&Ssi::default(), &w), format!("0x1ABC, 0x{:04X}, !4 of 13 bits", 0x555 >> 1));
    }
}
