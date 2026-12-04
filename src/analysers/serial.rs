//! Async serial (UART), and the character reader other protocols use.

use super::common::*;

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Parity {
    None,
    Even,
    Odd,
}

/// Reads characters.
pub struct Uart {
    pub ch: usize,
    pub bit: f64,
    pub bits: u32,
    pub parity: Parity,
    /// Half stop bits.
    pub stop: u32,
    pub msb_first: bool,
    pub inverted: bool,
    pub pos: u64,
}

pub struct Char {
    pub start: u64,
    pub end: u64,
    pub value: u64,
    pub parity_bad: bool,
    pub frame_bad: bool,
    /// Low for more than a whole character.
    pub is_break: bool,
}

impl Char {
    pub fn bad(&self) -> bool {
        self.parity_bad || self.frame_bad
    }
    pub fn note(&self) -> &'static str {
        match (self.parity_bad, self.frame_bad) {
            (false, false) => "",
            (true, false) => " (parity error)",
            (false, true) => " (framing error)",
            (true, true) => " (parity error) (framing error)",
        }
    }
}

impl Uart {
    /// 8 data bits, no parity, 1 stop bit. Opens the channel.
    pub fn new(s: &mut Signal, ch: usize, baud: u32) -> R<Self> {
        s.open(&[ch])?;
        Ok(Self { ch, bit: s.bit(baud, 2.0)?, bits: 8, parity: Parity::None, stop: 2, msb_first: false, inverted: false, pos: s.start() })
    }
    pub fn next(&mut self, s: &mut Signal) -> R<Char> {
        loop {
            let e = s.next_edge(self.ch, self.pos)?;
            if let Some(c) = self.at(s, e)? {
                return Ok(c);
            }
        }
    }
    /// The next character, if it starts within `limit`.
    pub fn next_until(&mut self, s: &mut Signal, limit: u64) -> R<Option<Char>> {
        while let Some(e) = s.edge_until(self.ch, self.pos, limit)? {
            if let Some(c) = self.at(s, e)? {
                return Ok(Some(c));
            }
        }
        Ok(None)
    }
    /// The character that starts at edge `e`, if one does.
    fn at(&mut self, s: &mut Signal, e: u64) -> R<Option<Char>> {
        let (bit, ch, inverted) = (self.bit, self.ch, self.inverted);
        let t = e as f64;
        let mut level = |x: f64| Ok::<bool, Stop>(s.level(ch, x as u64)? != inverted);
        self.pos = e;
        // A start bit leaves the idle level and stays there at least to its middle.
        if level(t)? || level(t + bit * 0.5)? {
            return Ok(None);
        }
        let total = (1 + self.bits + (self.parity != Parity::None) as u32) as f64;
        let mut value = 0u64;
        for i in 0..self.bits {
            let b = level(t + bit * (1.5 + i as f64))? as u64;
            value |= b << if self.msb_first { self.bits - 1 - i } else { i };
        }
        let parity_bad = match self.parity {
            Parity::None => false,
            p => {
                let ones = value.count_ones() + level(t + bit * (1.5 + self.bits as f64))? as u32;
                ones % 2 != (p == Parity::Odd) as u32
            }
        };
        let last_stop = t + bit * (total + self.stop as f64 / 2.0 - 0.5);
        let first_stop = t + bit * (total + 0.5);
        let stop_ok = level(first_stop)? && (self.stop == 2 || level(last_stop)?);
        // Low for the whole character and the stop bit: a break, until the line goes back.
        if !stop_ok && s.edge_until(ch, e, first_stop as u64)?.is_none() {
            let end = s.edge_or_end(ch, e)?;
            self.pos = end;
            return Ok(Some(Char { start: e, end, value: 0, parity_bad: false, frame_bad: false, is_break: true }));
        }
        // the next start bit may come from the first stop bit's middle on
        self.pos = first_stop as u64;
        Ok(Some(Char { start: e, end: (t + bit * total) as u64, value, parity_bad, frame_bad: !stop_ok, is_break: false }))
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Serial {
    pub ch: usize,
    pub baud: u32,
    pub bits: u32,
    /// Half stop bits: 2, 3 or 4.
    pub stop: u32,
    pub parity: Parity,
    pub msb_first: bool,
    pub inverted: bool,
}

impl Default for Serial {
    fn default() -> Self {
        Self { ch: 0, baud: 115_200, bits: 8, stop: 2, parity: Parity::None, msb_first: false, inverted: false }
    }
}

pub const PARITIES: &[(Parity, &str)] = &[(Parity::None, "None"), (Parity::Even, "Even"), (Parity::Odd, "Odd")];
pub const IDLE: &[(bool, &str)] = &[(false, "Idle high"), (true, "Idle low (inverted)")];

impl Decoder for Serial {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.rate("Bit rate", &mut self.baud, 1..=12_000_000, &[9600, 19200, 115_200, 921_600, 1_000_000]);
        f.choice("Data bits", &mut self.bits, &[(5, "5"), (6, "6"), (7, "7"), (8, "8"), (9, "9")]);
        f.choice("Parity", &mut self.parity, PARITIES);
        f.choice("Stop bits", &mut self.stop, &[(2, "1"), (3, "1.5"), (4, "2")]);
        f.msb_first(&mut self.msb_first);
        f.choice("Signal", &mut self.inverted, IDLE);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        let mut u = Uart::new(s, self.ch, self.baud)?;
        u = Uart { bits: self.bits, parity: self.parity, stop: self.stop, msb_first: self.msb_first, inverted: self.inverted, ..u };
        loop {
            let c = u.next(s)?;
            if c.is_break {
                s.put(frame(self.ch, c.start, c.end, "break").word("Break"))?;
            } else {
                s.put(frame(self.ch, c.start, c.end, "data").num(c.value, self.bits).after(c.note()).bad(c.bad()))?;
            }
        }
    }
}
