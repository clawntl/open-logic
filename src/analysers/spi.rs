//! SPI, modes 0 to 3, and the word reader for protocols on top of SPI.

use super::common::*;

pub enum Event {
    /// A word on MOSI and MISO.
    Word { start: u64, end: u64, v: [u64; 2] },
    /// Enable became active or inactive.
    Enable,
    /// Enable moved in the middle of a word.
    Cut { start: u64, end: u64, bits: u32 },
}

pub struct Reader {
    pub clk: usize,
    pub lines: [Option<usize>; 2],
    pub cs: Option<usize>,
    pub cs_high: bool,
    pub rising: bool,
    pub bits: u32,
    pub msb_first: bool,
    pos: u64,
    n: u32,
    start: u64,
    last: u64,
    v: [u64; 2],
    next: Option<Event>,
}

impl Reader {
    /// 8 bits, MSB first, modes 0 and 3, enable active low. Opens the channels.
    pub fn new(s: &mut Signal, clk: usize, lines: [Option<usize>; 2], cs: Option<usize>) -> R<Self> {
        s.open_some(&[Some(clk), lines[0], lines[1], cs])?;
        Ok(Self { clk, lines, cs, cs_high: false, rising: true, bits: 8, msb_first: true, pos: s.start(), n: 0, start: 0, last: 0, v: [0; 2], next: None })
    }
    pub fn next(&mut self, s: &mut Signal) -> R<Event> {
        if let Some(e) = self.next.take() {
            return Ok(e);
        }
        loop {
            let t = match self.cs {
                Some(cs) => s.next_any(&[self.clk, cs], self.pos)?,
                None => s.next_edge(self.clk, self.pos)?,
            };
            self.pos = t;
            let mut word = None;
            // When enable moves at the clock edge itself, the level just before it counts.
            let enabled = match self.cs {
                Some(cs) => s.level_before(cs, t)? == self.cs_high,
                None => true,
            };
            if enabled && s.level(self.clk, t)? == self.rising && s.level_before(self.clk, t)? != self.rising {
                word = self.clock(s, t)?;
            }
            if let Some(cs) = self.cs {
                let now = s.level(cs, t)? == self.cs_high;
                if now != enabled {
                    let cut = (self.n > 0).then_some(Event::Cut { start: self.start, end: t, bits: self.n });
                    self.n = 0;
                    let e = Event::Enable;
                    // a word can't be finished and cut at once
                    return Ok(match word.or(cut) {
                        Some(first) => {
                            self.next = Some(e);
                            first
                        }
                        None => e,
                    });
                }
            }
            if let Some(w) = word {
                return Ok(w);
            }
        }
    }
    fn clock(&mut self, s: &mut Signal, t: u64) -> R<Option<Event>> {
        if self.n == 0 {
            (self.start, self.v) = (t, [0; 2]);
        }
        for (v, ch) in self.v.iter_mut().zip(self.lines) {
            if let Some(ch) = ch {
                *v |= (s.level(ch, t)? as u64) << if self.msb_first { self.bits - 1 - self.n } else { self.n };
            }
        }
        self.n += 1;
        let before = std::mem::replace(&mut self.last, t);
        if self.n < self.bits {
            return Ok(None);
        }
        // the word ends with the clock pulse, or with enable
        let limit = t + if self.n > 1 { (t - before).max(2) } else { 2 };
        let e = match self.cs {
            Some(cs) => s.any_until(&[self.clk, cs], t, limit),
            None => s.edge_until(self.clk, t, limit),
        };
        let end = match e {
            Ok(e) => e.unwrap_or(limit),
            Err(Stop::End) => s.end().min(limit),
            Err(e) => return Err(e),
        };
        self.n = 0;
        Ok(Some(Event::Word { start: self.start, end, v: self.v }))
    }
}

/// Reports a word that was cut short.
pub fn cut(s: &mut Signal, lines: [Option<usize>; 2], e: &Event, of: u32) -> R<()> {
    if let Event::Cut { start, end, bits } = *e {
        for ch in lines.into_iter().flatten() {
            s.put(frame(ch, start, end, "error").text(format!("{bits} of {of} bits")).error())?;
        }
    }
    Ok(())
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Spi {
    pub clk: usize,
    pub mosi: Option<usize>,
    pub miso: Option<usize>,
    pub cs: Option<usize>,
    pub mode: u8,
    pub bits: u32,
    pub msb_first: bool,
    pub cs_high: bool,
}

impl Default for Spi {
    fn default() -> Self {
        Self { clk: 3, mosi: Some(4), miso: Some(5), cs: Some(6), mode: 0, bits: 8, msb_first: true, cs_high: false }
    }
}

impl Decoder for Spi {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Clock", &mut self.clk);
        f.optional("MOSI", &mut self.mosi);
        f.optional("MISO", &mut self.miso);
        f.optional("Enable (CS)", &mut self.cs);
        f.choice("Mode", &mut self.mode, &[(0, "0"), (1, "1"), (2, "2"), (3, "3")]);
        f.number("Bits per word", &mut self.bits, 1..=64, "");
        f.msb_first(&mut self.msb_first);
        f.choice("Enable is active", &mut self.cs_high, &[(false, "Low"), (true, "High")]);
        if self.cs.is_none() {
            f.warn("Without Enable, words are counted from the first clock edge of the capture.");
        }
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        let lines = [self.mosi, self.miso];
        let mut r = Reader::new(s, self.clk, lines, self.cs)?;
        if lines == [None, None] {
            return config("Choose MOSI, MISO or both.");
        }
        // Modes 0 and 3 sample on the rising edge, 1 and 2 on the falling one.
        r.rising = self.mode == 0 || self.mode == 3;
        (r.bits, r.msb_first, r.cs_high) = (self.bits, self.msb_first, self.cs_high);
        loop {
            let e = r.next(s)?;
            cut(s, lines, &e, self.bits)?;
            if let Event::Word { start, end, v, .. } = e {
                for (v, ch) in v.into_iter().zip(lines) {
                    if let Some(ch) = ch {
                        s.put(frame(ch, start, end, "data").num(v, self.bits))?;
                    }
                }
            }
        }
    }
}
