//! Sony SIRC infrared remote controls: 12, 15 and 20 bits.

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Sirc {
    pub ch: usize,
    pub low: bool,
}

impl Default for Sirc {
    fn default() -> Self {
        Self { ch: 0, low: true }
    }
}

impl Decoder for Sirc {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.choice("Pulses are", &mut self.low, super::nec::ACTIVE);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.ch])?;
        s.resolve(600.0, 8.0)?;
        let t = s.us(600.0);
        let mut pos = s.start();
        loop {
            let lead = pulse(s, self.ch, pos, !self.low)?;
            pos = lead.end;
            if !near(lead.len(), 4.0 * t, 0.15) {
                continue;
            }
            let mut bits: Vec<(bool, u64)> = Vec::new();
            // spaces are 0.6 ms
            while let Some(p) = pulse_until(s, self.ch, pos, !self.low, pos + (1.8 * t) as u64)? {
                if p.len() > 3.0 * t || bits.len() > 40 {
                    break;
                }
                bits.push((p.len() > 1.5 * t, p.start));
                pos = p.end;
            }
            let n = bits.len();
            let v = |a: usize, b: usize| bits[a..b].iter().enumerate().fold(0u64, |v, (i, b)| v | (b.0 as u64) << i);
            let at = |a: usize, b: usize, kind| frame(self.ch, bits[a].1, bits.get(b).map(|x| x.1).unwrap_or(pos), kind);
            if !matches!(n, 12 | 15 | 20) {
                if n > 2 {
                    s.put(frame(self.ch, lead.start, pos, "error").text(format!("{n} bits: wrong length")).error())?;
                }
                continue;
            }
            s.put(frame(self.ch, lead.start, bits[0].1, "leader").word("Leader"))?;
            s.put(at(0, 7, "command").num(v(0, 7), 7).number().before("Command "))?;
            let address = if n == 15 { 15 } else { 12 };
            s.put(at(7, address, "address").num(v(7, address), (address - 7) as u32).number().before("Address "))?;
            if n == 20 {
                s.put(at(12, 20, "extended").num(v(12, 20), 8).number().before("Extended "))?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn codes() {
        let mut w = Wave::new(1e6, 1);
        w.us(5000.0);
        for (v, n) in [(1 << 7 | 0x15u64, 12), (0xA5 << 7 | 0x2A, 15), (0x97 << 12 | 0x1A << 7 | 0x7F, 20)] {
            w.pulses(0, &[(false, 2400.0), (true, 600.0)]);
            for b in lsb(v, n) {
                w.pulses(0, &[(false, if b { 1200.0 } else { 600.0 }), (true, 600.0)]);
            }
            w.us(20_000.0);
        }
        assert_eq!(said(&Sirc::default(), &w), "Leader, Command 0x15, Address 0x01, Leader, Command 0x2A, Address 0xA5, Leader, Command 0x7F, Address 0x1A, Extended 0x97");
    }
}
