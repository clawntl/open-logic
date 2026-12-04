//! Wiegand (card readers).

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Wiegand {
    pub d0: usize,
    pub d1: usize,
    pub gap_ms: u32,
}

impl Default for Wiegand {
    fn default() -> Self {
        Self { d0: 0, d1: 1, gap_ms: 10 }
    }
}

impl Wiegand {
    fn show(&self, s: &mut Signal, bits: &[(bool, u64)], end: u64) -> R<()> {
        let n = bits.len();
        let v: Vec<bool> = bits.iter().map(|b| b.0).collect();
        let at = |a: usize, b: usize, kind| frame(self.d0, bits[a].1, bits.get(b).map(|x| x.1).unwrap_or(end), kind);
        // first bit: even parity of the first half; last bit: odd parity of the second
        let ones = |a: usize, b: usize| v[a..b].iter().filter(|b| **b).count();
        let code = from_msb(&v[n.saturating_sub(64)..]);
        if !matches!(n, 26 | 34) {
            if n < 4 {
                return s.put(at(0, n, "error").text(format!("{n} bits only")).error());
            }
            return s.put(at(0, n, "code").value(code).text(format!("{n} bits: 0x{code:X}")));
        }
        let facility = if n == 26 { 8 } else { 16 };
        let first = ones(0, n / 2) % 2 == 0;
        let last = ones(n / 2, n) % 2 == 1;
        let parity = |ok: bool| if ok { "Parity" } else { "Parity wrong" };
        s.put(at(0, 1, "parity").value(v[0] as u64).word(parity(first)).bad(!first))?;
        s.put(at(1, 1 + facility, "facility").num(from_msb(&v[1..1 + facility]), facility as u32).number().before("Facility "))?;
        s.put(at(1 + facility, n - 1, "card").num(from_msb(&v[1 + facility..n - 1]), 16).number().before("Card "))?;
        s.put(at(n - 1, n, "parity").value(v[n - 1] as u64).word(parity(last)).bad(!last))
    }
}

impl Decoder for Wiegand {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("D0", &mut self.d0);
        f.channel("D1", &mut self.d1);
        f.number("Ends after", &mut self.gap_ms, 1..=200, " ms");
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.d0, self.d1])?;
        distinct(&[self.d0, self.d1])?;
        let gap = (s.us(1000.0) * self.gap_ms as f64) as u64;
        let mut pos = s.start();
        let mut bits: Vec<(bool, u64)> = Vec::new();
        loop {
            let e = if bits.is_empty() {
                Some(s.next_any(&[self.d0, self.d1], pos)?)
            } else {
                match s.any_until(&[self.d0, self.d1], pos, pos + gap) {
                    Err(Stop::End) => None,
                    e => e?,
                }
            };
            let Some(e) = e else {
                self.show(s, &bits, pos)?;
                bits.clear();
                continue;
            };
            pos = e;
            for (one, ch) in [(false, self.d0), (true, self.d1)] {
                if s.level_before(ch, e)? && !s.level(ch, e)? {
                    bits.push((one, e));
                }
            }
            if bits.len() > 1000 {
                bits.clear();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn cards() {
        let mut w = Wave::new(1e6, 3);
        w.us(2000.0);
        for (v, n, flip) in [(123u64 << 16 | 45678, 24, 0u64), (0xABCD_1234, 32, 1), (0x5A, 8, 0)] {
            let mut b: Vec<bool> = msb(v, n).collect();
            if n > 8 {
                let half = n as usize / 2;
                let even = b[..half].iter().filter(|x| **x).count() % 2 == 1;
                let odd = b[half..].iter().filter(|x| **x).count() % 2 == 0;
                b.insert(0, even != (flip == 1));
                b.push(odd);
            }
            for x in b {
                w.pulses(x as usize, &[(false, 50.0), (true, 1950.0)]);
            }
            w.us(50_000.0);
        }
        assert_eq!(said(&Wiegand::default(), &w), "Parity, Facility 0x7B, Card 0xB26E, Parity, !Parity wrong, Facility 0xABCD, Card 0x1234, Parity, 8 bits: 0x5A");
    }
}
