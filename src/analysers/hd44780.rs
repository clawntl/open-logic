//! HD44780 character displays, with 4 or 8 data lines.

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Hd44780 {
    pub rs: usize,
    pub e: usize,
    pub rw: Option<usize>,
    /// D4 to D7.
    pub high: [usize; 4],
    /// D0 to D3, when all are connected.
    pub low: [Option<usize>; 4],
}

impl Default for Hd44780 {
    fn default() -> Self {
        Self { rs: 0, e: 1, rw: None, high: [2, 3, 4, 5], low: [None; 4] }
    }
}

fn command(v: u64) -> String {
    let on = |bit: u64, yes: &'static str, no: &'static str| if v & bit != 0 { yes } else { no };
    match v {
        0x80.. => format!("Set DDRAM address 0x{:02X}", v & 0x7F),
        0x40.. => format!("Set CGRAM address 0x{:02X}", v & 0x3F),
        0x20.. => format!("Function set: {} lines, {}, {}", on(8, "2", "1"), on(16, "8 bit", "4 bit"), on(4, "5x10", "5x8")),
        0x10.. => format!("Shift {} {}", on(8, "display", "cursor"), on(4, "right", "left")),
        0x08.. => format!("Display {}, cursor {}, blink {}", on(4, "on", "off"), on(2, "on", "off"), on(1, "on", "off")),
        0x04.. => format!("Entry mode: {}{}", on(2, "increment", "decrement"), on(1, ", shift", "")),
        0x02.. => "Return home".into(),
        0x01 => "Clear display".into(),
        _ => "0x00".into(),
    }
}

impl Decoder for Hd44780 {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("RS", &mut self.rs);
        f.channel("E", &mut self.e);
        f.optional("R/W", &mut self.rw);
        for (d, label) in self.high.iter_mut().zip(["D4", "D5", "D6", "D7"]) {
            f.channel(label, d);
        }
        for (d, label) in self.low.iter_mut().zip(["D0", "D1", "D2", "D3"]) {
            f.optional(label, d);
        }
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        let mut all: Vec<Option<usize>> = self.high.iter().map(|&c| Some(c)).chain(self.low).collect();
        all.extend([Some(self.rs), Some(self.e), self.rw]);
        s.open_some(&all)?;
        let eight = self.low.iter().all(|c| c.is_some());
        let mut pos = s.start();
        // first half of a byte: start, value, RS, R/W
        let mut half: Option<(u64, u64, bool, bool)> = None;
        // the start-up sequence, in single halves, was seen to its end (or never)
        let mut starting = false;
        loop {
            let p = pulse(s, self.e, pos, true)?;
            pos = p.end;
            // valid as E goes low
            let at = p.end - 1;
            let mut v = 0;
            for (i, &ch) in self.high.iter().enumerate() {
                v |= (s.level(ch, at)? as u64) << i;
            }
            let rs = s.level(self.rs, at)?;
            let read = match self.rw {
                Some(ch) => s.level(ch, at)?,
                None => false,
            };
            let (start, v) = if eight {
                let mut v = v << 4;
                for (i, ch) in self.low.iter().enumerate() {
                    if let Some(ch) = ch {
                        v |= (s.level(*ch, at)? as u64) << i;
                    }
                }
                (p.start, v)
            } else {
                match half.take() {
                    // Started at: 3, 3, 3 and 2 are commands of their own.
                    None if !rs && !read && v == 3 => {
                        starting = true;
                        s.put(frame(self.e, p.start, p.end, "command").value(0x30).word("Start-up: 8 bit"))?;
                        continue;
                    }
                    None if !rs && !read && v == 2 && std::mem::take(&mut starting) => {
                        s.put(frame(self.e, p.start, p.end, "command").value(0x20).word("Start-up: 4 bit"))?;
                        continue;
                    }
                    Some((start, h, hrs, hread)) if hrs == rs && hread == read => {
                        starting = false;
                        (start, h << 4 | v)
                    }
                    _ => {
                        half = Some((p.start, v, rs, read));
                        continue;
                    }
                }
            };
            let f = |kind| frame(self.e, start, p.end, kind);
            s.put(match (rs, read) {
                (true, false) => f("data").num(v, 8),
                (true, true) => f("read").num(v, 8).before("Read "),
                (false, false) => f("command").value(v).text(command(v)),
                (false, true) => f("status").value(v).text(format!("{}, address 0x{:02X}", if v & 0x80 != 0 { "Busy" } else { "Ready" }, v & 0x7F)),
            })?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn four_bit() {
        let mut w = Wave::new(1e6, 0);
        w.us(50.0);
        let nibble = |w: &mut Wave, rs: bool, v: u64| {
            w.set(0, rs);
            for i in 0..4 {
                w.set(2 + i, v >> i & 1 == 1);
            }
            w.us(2.0).set(1, true).us(2.0).set(1, false).us(2.0);
        };
        for v in [3, 3, 3, 2] {
            nibble(&mut w, false, v);
        }
        for (rs, v) in [(false, 0x28u64), (false, 0x0C), (false, 0x01), (false, 0xC0), (true, 0x48)] {
            nibble(&mut w, rs, v >> 4);
            nibble(&mut w, rs, v & 15);
        }
        assert_eq!(
            said(&Hd44780::default(), &w),
            "Start-up: 8 bit, Start-up: 8 bit, Start-up: 8 bit, Start-up: 4 bit, Function set: 2 lines, 4 bit, 5x8, Display on, cursor off, blink off, Clear display, Set DDRAM address 0x40, 0x48"
        );
    }
}
