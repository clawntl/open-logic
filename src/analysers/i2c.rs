//! I2C: start, stop, addresses (7 and 10 bit), data and acknowledge. Also the event reader for
//! protocols on top of I2C.

use super::common::*;

pub enum Event {
    Start { at: u64, repeated: bool },
    Stop { at: u64 },
    /// Eight bits and the acknowledge bit (true: not acknowledged). `index` counts from the
    /// (repeated) start.
    Byte { start: u64, end: u64, v: u64, nak: bool, index: usize },
    /// A start or stop in the middle of a byte.
    Cut { start: u64, end: u64, bits: usize },
}

pub struct Reader {
    scl: usize,
    sda: usize,
    /// Bits per byte with the acknowledge bit.
    pub size: usize,
    pos: u64,
    /// Between a start and a stop.
    active: bool,
    index: usize,
    bits: Vec<(u64, bool)>,
    next: Option<Event>,
}

impl Reader {
    pub fn new(s: &mut Signal, scl: usize, sda: usize) -> R<Self> {
        s.open(&[scl, sda])?;
        if scl == sda {
            return config("Clock and data are the same channel.");
        }
        Ok(Self { scl, sda, size: 9, pos: s.start(), active: false, index: 0, bits: Vec::new(), next: None })
    }
    pub fn next(&mut self, s: &mut Signal) -> R<Event> {
        if let Some(e) = self.next.take() {
            return Ok(e);
        }
        loop {
            let t = s.next_any(&[self.scl, self.sda], self.pos)?;
            self.pos = t;
            let (was_scl, scl) = (s.level_before(self.scl, t)?, s.level(self.scl, t)?);
            let (was_sda, sda) = (s.level_before(self.sda, t)?, s.level(self.sda, t)?);
            if was_scl && scl && sda != was_sda {
                // SDA moves while SCL stays high: start or stop. The clock pulse it happens in has
                // been taken as a data bit; more than that one is a byte cut short.
                let cut = (self.bits.len() > 1).then(|| Event::Cut { start: self.bits[0].0, end: t, bits: self.bits.len() - 1 });
                self.bits.clear();
                self.index = 0;
                let e = if sda { Event::Stop { at: t } } else { Event::Start { at: t, repeated: self.active } };
                self.active = !sda;
                if let Some(cut) = cut {
                    self.next = Some(e);
                    return Ok(cut);
                }
                return Ok(e);
            }
            if self.active && scl && !was_scl {
                self.bits.push((t, sda));
                if self.bits.len() < self.size {
                    continue;
                }
                let n = self.size - 1;
                let v = self.bits[..n].iter().fold(0u64, |v, b| v << 1 | b.1 as u64);
                let (start, nak) = (self.bits[0].0, self.bits[n].1);
                let end = s.end_by(self.scl, t, t + (t - self.bits[n.saturating_sub(1)].0).max(2))?;
                self.bits.clear();
                self.index += 1;
                return Ok(Event::Byte { start, end, v, nak, index: self.index - 1 });
            }
        }
    }
    /// Where the next event is looked for. Something else may read the lines from here on and
    /// say how far it got.
    pub fn position(&self) -> u64 {
        self.pos
    }
    pub fn go_on_from(&mut self, pos: u64) {
        self.pos = pos;
        self.bits.clear();
    }
}

/// Start and stop marks, and bytes cut short: the same in every protocol.
pub fn mark(s: &mut Signal, sda: usize, e: &Event) -> R<()> {
    match *e {
        Event::Start { at, repeated } => s.put(frame(sda, at, at, "start").word(if repeated { "Repeated start" } else { "Start" })),
        Event::Stop { at } => s.put(frame(sda, at, at, "stop").word("Stop")),
        Event::Cut { start, end, bits } => s.put(frame(sda, start, end, "error").text(format!("Incomplete byte ({bits} bits)")).error()),
        Event::Byte { .. } => Ok(()),
    }
}

pub fn ack(nak: bool) -> &'static str {
    if nak { " NAK" } else { " ACK" }
}
pub fn read_write(v: u64) -> &'static str {
    if v & 1 == 1 { "Read " } else { "Write " }
}
pub fn fields(f: &mut Fields, scl: &mut usize, sda: &mut usize) {
    f.channel("SCL", scl);
    f.channel("SDA", sda);
    if scl == sda {
        f.warn("SCL and SDA are the same channel.");
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct I2c {
    pub scl: usize,
    pub sda: usize,
}

impl Default for I2c {
    fn default() -> Self {
        Self { scl: 1, sda: 2 }
    }
}

impl Decoder for I2c {
    fn fields(&mut self, f: &mut Fields) {
        fields(f, &mut self.scl, &mut self.sda);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        let mut r = Reader::new(s, self.scl, self.sda)?;
        // 10-bit address: its first byte, waiting for the second
        let mut ten: Option<u64> = None;
        loop {
            let e = r.next(s)?;
            mark(s, self.sda, &e)?;
            let Event::Byte { start, end, v, nak, index } = e else {
                ten = None;
                continue;
            };
            let f = |kind| frame(self.sda, start, end, kind);
            s.put(if index == 0 && v & 0xF8 == 0xF0 {
                // 11110aa + R/W. A write sends the other 8 bits next; a read (after a repeated
                // start) only repeats this byte.
                let high = v >> 1 & 3;
                ten = (v & 1 == 0).then_some(high);
                f("address").value(high).text(format!("{}10-bit, high bits {high}{}", read_write(v), ack(nak)))
            } else if index == 0 {
                f("address").num(v >> 1, 7).number().before(read_write(v)).after(ack(nak))
            } else if let Some(h) = ten.take() {
                f("address").num(h << 8 | v, 10).number().before("Write ").after(ack(nak))
            } else {
                f("data").num(v, 8).after(ack(nak))
            })?;
        }
    }
}

/// For tests of protocols on I2C.
#[cfg(test)]
pub mod wave {
    use super::super::testing::Wave;
    pub const SCL: usize = 1;
    pub const SDA: usize = 2;
    pub fn idle(w: &mut Wave) {
        w.set(SCL, true).set(SDA, true).us(20.0);
    }
    pub fn start(w: &mut Wave) {
        w.set(SDA, true).us(1.0).set(SCL, true).us(2.0).set(SDA, false).us(2.0).set(SCL, false).us(1.0);
    }
    pub fn stop(w: &mut Wave) {
        w.set(SDA, false).us(1.0).set(SCL, true).us(2.0).set(SDA, true).us(10.0);
    }
    pub fn bit(w: &mut Wave, b: bool) {
        w.set(SDA, b).us(1.0).set(SCL, true).us(2.0).set(SCL, false).us(1.0);
    }
    /// Eight bits and the ninth.
    pub fn byte(w: &mut Wave, v: u8, ninth: bool) {
        for i in (0..8).rev() {
            bit(w, v >> i & 1 == 1);
        }
        bit(w, ninth);
    }
    /// Start, bytes (all acknowledged), no stop.
    pub fn write(w: &mut Wave, b: &[u8]) {
        start(w);
        for &v in b {
            byte(w, v, false);
        }
    }
}
