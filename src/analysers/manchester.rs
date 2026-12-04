//! Manchester and biphase codes, as words of bits.

use super::common::*;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Code {
    /// 1 rises in the middle of the bit (IEEE 802.3).
    Ieee,
    /// 1 falls (G. E. Thomas).
    Thomas,
    /// An edge at every bit boundary, and in the middle of a 1.
    Mark,
    /// The same, in the middle of a 0.
    Space,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Manchester {
    pub ch: usize,
    pub baud: u32,
    pub code: Code,
    pub bits: u32,
    pub msb_first: bool,
}

impl Default for Manchester {
    fn default() -> Self {
        Self { ch: 0, baud: 10_000, code: Code::Ieee, bits: 8, msb_first: true }
    }
}

struct Word<'a> {
    a: &'a Manchester,
    bits: Vec<bool>,
    start: u64,
    end: u64,
}

impl Word<'_> {
    fn push(&mut self, s: &mut Signal, b: bool, start: f64, end: f64) -> R<()> {
        if self.bits.is_empty() {
            self.start = start.max(0.0) as u64;
        }
        self.end = end as u64;
        self.bits.push(b);
        if self.bits.len() < self.a.bits as usize {
            return Ok(());
        }
        let v = bits_of(&self.bits, self.a.msb_first);
        self.bits.clear();
        s.put(frame(self.a.ch, self.start, self.end, "data").num(v, self.a.bits))
    }
    /// The line went quiet.
    fn finish(&mut self, s: &mut Signal) -> R<()> {
        let n = std::mem::take(&mut self.bits).len();
        if n == 0 {
            return Ok(());
        }
        s.put(frame(self.a.ch, self.start, self.end, "error").text(format!("{n} of {} bits", self.a.bits)).error())
    }
}

impl Manchester {
    fn biphase(&self) -> bool {
        matches!(self.code, Code::Mark | Code::Space)
    }
    /// The bit of the edge in its middle.
    fn mid(&self, s: &mut Signal, w: &mut Word, e: u64, bit: f64) -> R<()> {
        let up = s.level(self.ch, e)?;
        w.push(s, up == (self.code == Code::Ieee), e as f64 - bit / 2.0, e as f64 + bit / 2.0)
    }
    /// The bit between two boundaries.
    fn cell(&self, s: &mut Signal, w: &mut Word, a: u64, b: u64, edge: bool) -> R<()> {
        w.push(s, edge == (self.code == Code::Mark), a as f64, b as f64)
    }
}

impl Decoder for Manchester {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.rate("Bit rate", &mut self.baud, 10..=5_000_000, &[1000, 10_000, 125_000, 1_000_000]);
        f.choice(
            "Code",
            &mut self.code,
            &[(Code::Ieee, "Manchester (1 rises, IEEE 802.3)"), (Code::Thomas, "Manchester (1 falls)"), (Code::Mark, "Biphase mark (FM1)"), (Code::Space, "Biphase space (FM0)")],
        );
        f.number("Bits per word", &mut self.bits, 1..=64, "");
        f.choice("Bit order", &mut self.msb_first, &[(true, "MSB first"), (false, "LSB first")]);
        f.note("Words are counted from the first bit after a pause.");
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.ch])?;
        let bit = s.bit(self.baud, 4.0)?;
        let (long, quiet) = (bit * 0.75, (bit * 1.6) as u64);
        let mut w = Word { a: self, bits: Vec::new(), start: 0, end: 0 };
        let mut pos = s.start();
        let until = |s: &mut Signal, e: u64| match s.edge_until(self.ch, e, e + quiet) {
            Err(Stop::End) => Ok(None),
            r => r,
        };
        loop {
            // Edges half a bit apart leave open which of them are in the middle of bits (biphase:
            // at boundaries). The first whole bit between two edges tells.
            let mut early = vec![s.next_edge(self.ch, pos)?];
            let mut at = None;
            while let Some(e) = until(s, early[early.len() - 1])? {
                let before = early[early.len() - 1];
                early.push(e);
                if (e - before) as f64 > long {
                    at = Some(e);
                    break;
                }
                if early.len() > 8192 {
                    break;
                }
            }
            // counted back from the long one; without one, the first edge is taken to be one
            let known = if at.is_some() { early.len() % 2 } else { 0 };
            // in front of a long interval, the edges of the same kind lie in pairs
            let marks: Vec<u64> = match at {
                Some(_) => early[..early.len() - 1].iter().copied().skip(known).step_by(2).collect(),
                None => early.iter().copied().step_by(2).collect(),
            };
            pos = early[early.len() - 1];
            if self.biphase() {
                for m in marks.windows(2) {
                    self.cell(s, &mut w, m[0], m[1], true)?;
                }
            } else {
                for &m in &marks {
                    self.mid(s, &mut w, m, bit)?;
                }
            }
            let Some(mut m) = at else {
                w.finish(s)?;
                continue;
            };
            if self.biphase() {
                self.cell(s, &mut w, early[early.len() - 2], m, false)?;
            } else {
                self.mid(s, &mut w, m, bit)?;
            }
            while let Some(e) = until(s, m)? {
                let next = if (e - m) as f64 > long {
                    if self.biphase() {
                        self.cell(s, &mut w, m, e, false)?;
                    }
                    e
                } else {
                    pos = e;
                    let Some(f) = until(s, e)? else { break };
                    // half a bit after half a bit, or the phase is lost
                    if (f - e) as f64 > long {
                        s.put(frame(self.ch, m, f, "error").word("Code error").error())?;
                        pos = f;
                        break;
                    }
                    if self.biphase() {
                        self.cell(s, &mut w, m, f, true)?;
                    }
                    f
                };
                if !self.biphase() {
                    self.mid(s, &mut w, next, bit)?;
                }
                m = next;
                pos = m;
            }
            w.finish(s)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn codes() {
        for code in [Code::Ieee, Code::Thomas, Code::Mark, Code::Space] {
            let mut w = Wave::new(1e6, (code == Code::Thomas) as u8);
            w.us(500.0);
            let mut level = false;
            for word in [&[0xFFu64, 0x12, 0x00, 0xA5][..], &[0x7E], &[0xF0, 0x0F]] {
                if code == Code::Ieee || code == Code::Thomas {
                    // rest at the level of the first bit's first half, so that its first edge is in the middle
                    let first = word[0] >> 7 & 1 == 1;
                    w.set(0, first != (code == Code::Ieee)).us(500.0);
                }
                for b in word.iter().flat_map(|&v| msb(v, 8)) {
                    match code {
                        Code::Ieee => w.pulses(0, &[(!b, 50.0), (b, 50.0)]),
                        Code::Thomas => w.pulses(0, &[(b, 50.0), (!b, 50.0)]),
                        _ => {
                            level = !level;
                            let mid = if b == (code == Code::Mark) { !level } else { level };
                            let l = (level, mid);
                            level = mid;
                            w.pulses(0, &[(l.0, 50.0), (l.1, 50.0)])
                        }
                    };
                }
                if code == Code::Mark || code == Code::Space {
                    level = !level;
                    w.set(0, level);
                }
                w.us(1000.0);
            }
            let t = said(&Manchester { code, ..Default::default() }, &w);
            assert_eq!(t, "0xFF, 0x12, 0x00, 0xA5, 0x7E, 0xF0, 0x0F", "{}", code as u8);
        }
    }
}
