//! HDLC: flags, bit stuffing and the 16-bit check.

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Hdlc {
    pub ch: usize,
    pub baud: u32,
    pub nrzi: bool,
    pub inverted: bool,
}

impl Default for Hdlc {
    fn default() -> Self {
        Self { ch: 0, baud: 1_000_000, nrzi: false, inverted: false }
    }
}

/// CRC-16/X-25, without its last inversion.
pub fn fcs(bytes: impl Iterator<Item = u8>) -> u16 {
    bytes.fold(0xFFFF, |mut c, b| {
        c ^= b as u16;
        for _ in 0..8 {
            c = if c & 1 == 1 { c >> 1 ^ 0x8408 } else { c >> 1 };
        }
        c
    })
}

impl Hdlc {
    fn show(&self, s: &mut Signal, bits: &[(bool, u64, u64)]) -> R<()> {
        let Some((first, last)) = bits.first().zip(bits.last()) else { return Ok(()) };
        if bits.len() % 8 != 0 || bits.len() < 24 {
            return s.put(frame(self.ch, first.1, last.2, "error").text(format!("{} bits: not a frame", bits.len())).error());
        }
        let bytes: Vec<(u64, u64, u64)> = bits.chunks(8).map(|c| (c.iter().enumerate().fold(0, |v, (i, b)| v | (b.0 as u64) << i), c[0].1, c[7].2)).collect();
        let n = bytes.len() - 2;
        for &(v, a, b) in &bytes[..n] {
            s.put(frame(self.ch, a, b, "data").num(v, 8))?;
        }
        let ok = fcs(bytes.iter().map(|b| b.0 as u8)) == 0xF0B8;
        s.put(frame(self.ch, bytes[n].1, last.2, "fcs").num(bytes[n].0 | bytes[n + 1].0 << 8, 16).number().before("FCS ").check(ok))
    }
}

impl Decoder for Hdlc {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.rate("Bit rate", &mut self.baud, 100..=10_000_000, &[9600, 64_000, 1_000_000]);
        f.choice("Code", &mut self.nrzi, &[(false, "NRZ"), (true, "NRZI")]);
        f.choice("Signal", &mut self.inverted, &[(false, "Normal"), (true, "Inverted")]);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.ch])?;
        let bit = s.bit(self.baud, 3.0)?;
        // bits since the last flag; None outside frames
        let mut got: Option<Vec<(bool, u64, u64)>> = None;
        let mut ones = 0;
        let mut pos = s.next_edge(self.ch, s.start())?;
        loop {
            let e = s.next_edge(self.ch, pos)?;
            let level = s.level(self.ch, pos)? != self.inverted;
            let n = ((e - pos) as f64 / bit).round().max(1.0) as u64;
            for i in 0..n.min(16) {
                let v = if self.nrzi { i > 0 } else { level };
                let (a, b) = (pos + (i as f64 * bit) as u64, (pos + ((i + 1) as f64 * bit) as u64).min(e));
                if v {
                    ones += 1;
                    if ones >= 7 {
                        // idle, or the sender gave up
                        if ones == 7 {
                            if let Some(f) = got.take().filter(|f| f.len() > 7) {
                                s.put(frame(self.ch, f[0].1, b, "abort").word("Abort").error())?;
                            }
                        }
                        continue;
                    }
                }
                if !v && ones == 6 {
                    if let Some(f) = &got {
                        // without the flag's first seven bits
                        let len = f.len().saturating_sub(7);
                        self.show(s, &f[..len])?;
                    }
                    let from = (b as f64 - 8.0 * bit).max(s.start() as f64) as u64;
                    s.put(frame(self.ch, from, b, "flag").word("Flag"))?;
                    got = Some(Vec::new());
                    ones = 0;
                    continue;
                }
                if !v && ones == 5 {
                    ones = 0; // stuffed
                    continue;
                }
                if !v {
                    ones = 0;
                }
                if let Some(f) = &mut got {
                    f.push((v, a, b));
                    if f.len() > 100_000 {
                        got = None;
                    }
                }
            }
            pos = e;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn frames() {
        // catalogue check value (CRC-16/IBM-SDLC)
        assert_eq!(!fcs(b"123456789".iter().copied()), 0x906E);
        for nrzi in [false, true] {
            let mut w = Wave::new(10e6, 0);
            w.us(20.0);
            let mut out: Vec<bool> = lsb(0x7E7E, 16).collect();
            for data in [&[0xFFu8, 0x03, 0x7E, 0x1F][..], &[0x55, 0xAA]] {
                let c = !fcs(data.iter().copied());
                let mut ones = 0;
                for b in data.iter().copied().chain(c.to_le_bytes()).flat_map(|b| lsb(b as u64, 8)) {
                    out.push(b);
                    ones = if b { ones + 1 } else { 0 };
                    if ones == 5 {
                        out.push(false);
                        ones = 0;
                    }
                }
                out.extend(lsb(0x7E, 8));
            }
            let mut level = false;
            for b in out {
                level = if nrzi { level != !b } else { b };
                w.set(0, level).us(1.0);
            }
            w.set(0, !level).us(3.0).set(0, level).us(5.0);
            let t = said(&Hdlc { nrzi, ..Default::default() }, &w);
            let c = |d: &[u8]| format!("FCS 0x{:04X}", !fcs(d.iter().copied()));
            let want = format!("Flag, 0xFF, 0x03, 0x7E, 0x1F, {}, Flag, 0x55, 0xAA, {}, Flag", c(&[0xFF, 3, 0x7E, 0x1F]), c(&[0x55, 0xAA]));
            assert!(t.ends_with(&want) && !t.contains('!'), "{nrzi} {t}");
        }
    }
}
