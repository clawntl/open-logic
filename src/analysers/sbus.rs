//! S.BUS (radio control).

use super::common::*;
use super::serial::{Char, Parity, Uart};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Sbus {
    pub ch: usize,
    pub inverted: bool,
}

impl Default for Sbus {
    fn default() -> Self {
        Self { ch: 0, inverted: true }
    }
}

impl Decoder for Sbus {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.choice("Signal", &mut self.inverted, super::serial::IDLE);
        f.note("100 kbit/s, even parity, 2 stop bits");
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        let mut u = Uart::new(s, self.ch, 100_000)?;
        (u.parity, u.stop, u.inverted) = (Parity::Even, 4, self.inverted);
        let mut m: Vec<Char> = Vec::new();
        loop {
            let limit = (u.pos as f64 + s.us(1000.0)) as u64;
            let c = if m.is_empty() { Some(u.next(s)?) } else { u.next_until(s, limit)? };
            match c {
                Some(c) if !c.is_break => m.push(c),
                _ => {
                    if let (Some(a), Some(b)) = (m.first(), m.last()) {
                        s.put(frame(self.ch, a.start, b.end, "error").text(format!("{} of 25 bytes", m.len())).error())?;
                    }
                    m.clear();
                    continue;
                }
            }
            if m[0].value != 0x0F {
                s.put(frame(self.ch, m[0].start, m[0].end, "error").num(m[0].value, 8).number().before("Not a header: ").error())?;
                m.clear();
            }
            if m.len() < 25 {
                continue;
            }
            s.put(frame(self.ch, m[0].start, m[0].end, "header").num(0x0F, 8).number().before("Header "))?;
            let bits: Vec<bool> = m[1..23].iter().flat_map(|c| lsb(c.value, 8)).collect();
            // channels don't keep to byte boundaries: shown in proportion
            let (a, b) = (m[1].start as f64, m[22].end as f64);
            let bad = m[1..23].iter().any(|c| c.bad());
            for (i, v) in bits.chunks(11).enumerate() {
                let at = |i: usize| (a + (b - a) * i as f64 / 16.0) as u64;
                s.put(frame(self.ch, at(i), at(i + 1), "channel").num(from_lsb(v), 11).number().before("Ch ").index(i + 1).bad(bad))?;
            }
            let f = m[23].value;
            let mut t = format!("Ch 17 {}, Ch 18 {}", if f & 1 != 0 { "on" } else { "off" }, if f & 2 != 0 { "on" } else { "off" });
            for (bit, name) in [(4, ", frame lost"), (8, ", failsafe")] {
                if f & bit != 0 {
                    t += name;
                }
            }
            s.put(frame(self.ch, m[23].start, m[23].end, "flags").value(f).text(t).bad(m[23].bad()))?;
            // S.BUS2 uses other end bytes
            s.put(frame(self.ch, m[24].start, m[24].end, "end").num(m[24].value, 8).number().before("End ").bad(m[24].bad()))?;
            m.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn frame_of_16() {
        let mut bits: Vec<bool> = lsb(0x0F, 8).collect();
        for i in 0..16 {
            bits.extend(lsb(100 + i * 111, 11));
        }
        bits.extend(lsb(0b0110, 8));
        bits.extend(lsb(0, 8));
        let mut w = Wave::new(2e6, 0);
        w.us(3000.0);
        for c in bits.chunks(8) {
            let mut b = c.to_vec();
            b.push(c.iter().filter(|b| **b).count() % 2 == 1);
            w.uart(0, 100e3, &b, true).us(10.0);
        }
        w.us(3000.0);
        let t = texts(&Sbus::default(), &w);
        assert_eq!(t.len(), 19);
        for i in 0..16 {
            assert_eq!(t[1 + i], format!("Ch {}: 0x{:03X}", i + 1, 100 + i * 111));
        }
        assert_eq!(t[17], "Ch 17 off, Ch 18 on, frame lost");
    }
}
