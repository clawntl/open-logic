//! NEC infrared remote controls (and Samsung's variant).

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Nec {
    pub ch: usize,
    pub low: bool,
}

impl Default for Nec {
    fn default() -> Self {
        Self { ch: 0, low: true }
    }
}

/// Receivers pull their output low while they see the carrier.
pub const ACTIVE: &[(bool, &str)] = &[(true, "Low (receiver)"), (false, "High")];

impl Decoder for Nec {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.choice("Pulses are", &mut self.low, ACTIVE);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.ch])?;
        s.resolve(562.5, 8.0)?;
        let us = s.us(1.0);
        let f = |a, b, kind| frame(self.ch, a, b, kind);
        let mut p = pulse(s, self.ch, s.start(), !self.low)?;
        loop {
            let nec = near(p.len(), 9000.0 * us, 0.15);
            let samsung = near(p.len(), 4500.0 * us, 0.15);
            if !nec && !samsung {
                p = pulse(s, self.ch, p.end, !self.low)?;
                continue;
            }
            let lead = p;
            let Some(q) = pulse_until(s, self.ch, p.end, !self.low, p.end + (6000.0 * us) as u64)? else {
                p = pulse(s, self.ch, p.end, !self.low)?;
                continue;
            };
            let gap = (q.start - lead.end) as f64;
            p = q;
            if nec && near(gap, 2250.0 * us, 0.2) {
                s.put(f(lead.start, q.end, "repeat").word("Repeat"))?;
                continue;
            }
            if !near(gap, 4500.0 * us, 0.2) {
                continue;
            }
            s.put(f(lead.start, q.start, "leader").word("Leader"))?;
            let mut bits: Vec<(bool, u64)> = Vec::new();
            while bits.len() < 32 {
                let Some(q) = pulse_until(s, self.ch, p.end, !self.low, p.end + (2600.0 * us) as u64)? else { break };
                let space = (q.start - p.end) as f64;
                if !near(p.len(), 562.5 * us, 0.5) {
                    break;
                }
                bits.push((space > 1125.0 * us, p.start));
                p = q;
            }
            if bits.len() < 32 {
                s.put(f(lead.start, p.end, "error").text(format!("{} of 32 bits", bits.len())).error())?;
                continue;
            }
            let v = |i: usize| (0..8).fold(0u64, |v, k| v | (bits[8 * i + k].0 as u64) << k);
            let at = |a: usize, b: usize, kind| f(bits[8 * a].1, bits.get(8 * b).map(|x| x.1).unwrap_or(p.start), kind);
            let (a, b, c, d) = (v(0), v(1), v(2), v(3));
            // the second byte: the first inverted, or more address
            s.put(if a ^ b == 0xFF || samsung && a == b {
                at(0, 2, "address").num(a, 8).number().before("Address ")
            } else {
                at(0, 2, "address").num(b << 8 | a, 16).number().before("Address ")
            })?;
            s.put(at(2, 3, "command").num(c, 8).number().before("Command "))?;
            let ok = c ^ d == 0xFF;
            s.put(at(3, 4, "check").num(d, 8).number().before("Inverse ").check(ok))?;
            // the stop pulse
            p = pulse(s, self.ch, p.end, !self.low)?;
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
        for (v, lead) in [(0xE21D_FF00u64, 9000.0), (0x1EE1_0707, 4500.0), (0x0012_1234, 9000.0)] {
            w.pulses(0, &[(false, lead), (true, 4500.0)]);
            for b in lsb(v, 32) {
                w.pulses(0, &[(false, 560.0), (true, if b { 1690.0 } else { 560.0 })]);
            }
            w.pulses(0, &[(false, 560.0), (true, 30_000.0), (false, 9000.0), (true, 2250.0), (false, 560.0), (true, 30_000.0)]);
        }
        assert_eq!(
            said(&Nec::default(), &w),
            "Leader, Address 0x00, Command 0x1D, Inverse 0xE2, Repeat, Leader, Address 0x07, Command 0xE1, Inverse 0x1E, Repeat, Leader, Address 0x1234, Command 0x12, !Inverse 0x00 (wrong), Repeat"
        );
    }
}
