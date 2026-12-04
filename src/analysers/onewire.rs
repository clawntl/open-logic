//! 1-Wire: reset and presence, ROM commands, ROM numbers and data bytes.

use super::common::*;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OneWire {
    pub ch: usize,
    pub overdrive: bool,
}

/// What the next bits are.
enum Next {
    /// Nothing known until a reset.
    Unknown,
    Command,
    Rom(Vec<u8>),
    /// Search: ROM bits found so far.
    Search(Vec<bool>),
    Data,
}

impl Decoder for OneWire {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.choice("Speed", &mut self.overdrive, &[(false, "Standard"), (true, "Overdrive")]);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.ch])?;
        // A 1 is low for up to 15 µs, a 0 for 60 µs or more (overdrive: 2 µs, 6 µs).
        let (reset, one, slot, presence_gap) = if self.overdrive { (48.0, 3.5, 10.0, 10.0) } else { (400.0, 30.0, 65.0, 75.0) };
        s.resolve(one, 3.0)?;
        let us = s.us(1.0);
        let mut next = Next::Unknown;
        // bits of the byte being received
        let mut bits: Vec<(u64, bool)> = Vec::new();
        let (mut rom_start, mut rom_end) = (0, 0);
        let mut presence_before: Option<f64> = None;
        let mut pos = s.start();
        let f = |start, end, kind| frame(self.ch, start, end, kind);
        loop {
            let Pulse { start: fall, end: rise } = pulse(s, self.ch, pos, false)?;
            pos = rise;
            let low = (rise - fall) as f64 / us;
            let presence_until = presence_before.take();
            if low >= reset {
                if !bits.is_empty() && !matches!(next, Next::Unknown) {
                    s.put(f(bits[0].0, fall, "error").text(format!("{} bits only", bits.len())).error())?;
                }
                bits.clear();
                s.put(f(fall, rise, "reset").word("Reset"))?;
                presence_before = Some(rise as f64 + presence_gap * us);
                next = Next::Command;
                continue;
            }
            if presence_until.is_some_and(|t| (fall as f64) < t) {
                s.put(f(fall, rise, "presence").word("Presence"))?;
                continue;
            }
            if presence_until.is_some() {
                s.put(f(fall, fall, "presence").word("No presence").error())?;
            }
            let bit = low < one;
            if matches!(next, Next::Unknown) {
                continue;
            }
            let end = s.end_by(self.ch, rise, ((fall as f64 + slot * us) as u64).max(rise))?;
            bits.push((fall, bit));
            if let Next::Search(found) = &mut next {
                // two bits from the devices (bit and complement), then the direction taken
                if bits.len() == 3 {
                    if found.is_empty() {
                        rom_start = bits[0].0;
                    }
                    let none = bits[0].1 && bits[1].1;
                    found.push(bits[2].1);
                    bits.clear();
                    if none {
                        s.put(f(rom_start, end, "rom").word("Search: no answer").error())?;
                        next = Next::Unknown;
                    } else if found.len() == 64 {
                        let rom: Vec<u8> = found.chunks(8).map(|c| from_lsb(c) as u8).collect();
                        let (v, text, bad) = rom_text(&rom);
                        s.put(f(rom_start, end, "rom").value(v).text(text).bad(bad))?;
                        next = Next::Data;
                    }
                }
                continue;
            }
            if bits.len() < 8 {
                continue;
            }
            let start = bits[0].0;
            let v = bits.iter().enumerate().fold(0u64, |v, (i, b)| v | (b.1 as u64) << i);
            bits.clear();
            next = match std::mem::replace(&mut next, Next::Data) {
                Next::Command => {
                    let (name, then) = match v {
                        0x33 | 0x0F => ("Read ROM", Next::Rom(Vec::new())),
                        0x55 => ("Match ROM", Next::Rom(Vec::new())),
                        0x69 => ("Overdrive Match ROM", Next::Rom(Vec::new())),
                        0xCC => ("Skip ROM", Next::Data),
                        0x3C => ("Overdrive Skip ROM", Next::Data),
                        0xA5 => ("Resume", Next::Data),
                        0xF0 => ("Search ROM", Next::Search(Vec::new())),
                        0xEC => ("Alarm Search", Next::Search(Vec::new())),
                        _ => ("Unknown ROM command", Next::Data),
                    };
                    s.put(f(start, end, "command").value(v).text(format!("{name} 0x{v:02X}")))?;
                    then
                }
                Next::Rom(mut rom) => {
                    if rom.is_empty() {
                        rom_start = start;
                    }
                    rom_end = end.max(rom_end);
                    rom.push(v as u8);
                    if rom.len() == 8 {
                        let (v, text, bad) = rom_text(&rom);
                        s.put(f(rom_start, rom_end, "rom").value(v).text(text).bad(bad))?;
                        Next::Data
                    } else {
                        Next::Rom(rom)
                    }
                }
                other => {
                    s.put(f(start, end, "data").num(v, 8))?;
                    other
                }
            };
        }
    }
}

/// ROM number, family first, with its CRC-8 (x8 + x5 + x4 + 1, LSB first) checked.
fn rom_text(rom: &[u8]) -> (u64, String, bool) {
    let crc = rom[..7].iter().fold(0u8, |mut c, &b| {
        c ^= b;
        for _ in 0..8 {
            c = if c & 1 == 1 { c >> 1 ^ 0x8C } else { c >> 1 };
        }
        c
    });
    let bad = crc != rom[7];
    let hex: Vec<String> = rom.iter().map(|b| format!("{b:02X}")).collect();
    (u64::from_le_bytes(rom.try_into().unwrap()), format!("ROM {}{}", hex.join(" "), if bad { " (CRC wrong)" } else { "" }), bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rom_crc() {
        // Example from Maxim's application note 27: family 02, serial 1CB801, CRC A2
        assert!(!rom_text(&[0x02, 0x1C, 0xB8, 0x01, 0, 0, 0, 0xA2]).2);
        assert!(rom_text(&[0x02, 0x1C, 0xB8, 0x02, 0, 0, 0, 0xA2]).2);
    }
}
