//! MDIO (Ethernet PHY management), clauses 22 and 45.

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Mdio {
    pub mdc: usize,
    pub mdio: usize,
    pub preamble: u32,
}

impl Default for Mdio {
    fn default() -> Self {
        Self { mdc: 0, mdio: 1, preamble: 32 }
    }
}

impl Decoder for Mdio {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("MDC", &mut self.mdc);
        f.channel("MDIO", &mut self.mdio);
        f.number("Preamble at least", &mut self.preamble, 1..=32, " bits");
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.mdc, self.mdio])?;
        distinct(&[self.mdc, self.mdio])?;
        let mut pos = s.start();
        let mut ones = 0;
        loop {
            let mut bit = |s: &mut Signal| -> R<(u64, bool)> {
                pos = s.edge_to(self.mdc, pos, true)?;
                Ok((pos, s.level_before(self.mdio, pos)?))
            };
            let (start, b) = bit(s)?;
            if b {
                ones += 1;
                continue;
            }
            if std::mem::take(&mut ones) < self.preamble {
                continue;
            }
            let mut b = Vec::new();
            while b.len() < 31 {
                b.push(bit(s)?);
            }
            let end = b[30].0 + (b[30].0 - b[29].0);
            let v = |a: usize, n: usize| b[a..a + n].iter().fold(0, |v, b| v << 1 | b.1 as u64);
            // the bits follow the first 0 of the start
            let at = |a: usize, n: usize, kind| frame(self.mdio, b[a].0, b.get(a + n).map(|x| x.0).unwrap_or(end), kind);
            let c45 = v(0, 1) == 0;
            let (name, bad) = match (c45, v(1, 2)) {
                (false, 1) => ("Write", false),
                (false, 2) => ("Read", false),
                (true, 0) => ("Address (clause 45)", false),
                (true, 1) => ("Write (clause 45)", false),
                (true, 2) => ("Read and increment (clause 45)", false),
                (true, _) => ("Read (clause 45)", false),
                _ => ("Unknown operation", true),
            };
            s.put(frame(self.mdio, start, b[3].0, "operation").value(v(1, 2)).word(name).bad(bad))?;
            s.put(at(3, 5, "phy").num(v(3, 5), 5).number().before(if c45 { "Port " } else { "PHY " }))?;
            s.put(at(8, 5, "register").num(v(8, 5), 5).number().before(if c45 { "Device " } else { "Register " }))?;
            let read = v(1, 2) >= 2;
            // in a read, the PHY answers with a 0 in the second turnaround bit
            let none = read && b[14].1;
            s.put(at(15, 16, "data").num(v(15, 16), 16).after(if none { " (no answer)" } else { "" }).bad(none))?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn frames() {
        let mut w = Wave::new(12e6, 2);
        w.us(5.0);
        for (head, data) in [(0b01_10_00001_00010u64, 0x1234u64), (0b01_01_00011_00000, 0x8000), (0b00_11_00001_00011, 0xABCD)] {
            let v = head << 18 | 0b10 << 16 | data;
            for b in std::iter::repeat_n(true, 32).chain(msb(v, 32)).chain([true, true]) {
                w.set(1, b).us(0.25).set(0, true).us(0.25).set(0, false);
            }
        }
        assert_eq!(said(&Mdio::default(), &w), "Read, PHY 0x01, Register 0x02, 0x1234, Write, PHY 0x03, Register 0x00, 0x8000, Read (clause 45), Port 0x01, Device 0x03, 0xABCD");
    }
}
