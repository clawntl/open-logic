//! MIDI messages.

use super::common::*;
use super::serial::Uart;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Midi {
    pub ch: usize,
    pub inverted: bool,
}

const NOTES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

fn text(status: u8, d: &[u8]) -> String {
    let ch = (status & 15) + 1;
    let note = |n: u8| format!("{}{}", NOTES[n as usize % 12], n as i32 / 12 - 1);
    match status {
        0x80..=0x8F => format!("Ch {ch} Note off {} velocity {}", note(d[0]), d[1]),
        0x90..=0x9F if d[1] == 0 => format!("Ch {ch} Note off {}", note(d[0])),
        0x90..=0x9F => format!("Ch {ch} Note on {} velocity {}", note(d[0]), d[1]),
        0xA0..=0xAF => format!("Ch {ch} Key pressure {} {}", note(d[0]), d[1]),
        0xB0..=0xBF => format!("Ch {ch} Control {} = {}", d[0], d[1]),
        0xC0..=0xCF => format!("Ch {ch} Program {}", d[0] as u32 + 1),
        0xD0..=0xDF => format!("Ch {ch} Channel pressure {}", d[0]),
        0xE0..=0xEF => format!("Ch {ch} Pitch bend {}", (d[0] as i32 | (d[1] as i32) << 7) - 8192),
        0xF1 => format!("Time code 0x{:02X}", d[0]),
        0xF2 => format!("Song position {}", d[0] as u32 | (d[1] as u32) << 7),
        0xF3 => format!("Song {}", d[0]),
        0xF6 => "Tune request".into(),
        0xF8 => "Clock".into(),
        0xFA => "Start".into(),
        0xFB => "Continue".into(),
        0xFC => "Stop".into(),
        0xFE => "Active sensing".into(),
        0xFF => "Reset".into(),
        _ => format!("Undefined 0x{status:02X}"),
    }
}

/// Data bytes that follow a status byte.
fn length(status: u8) -> usize {
    match status {
        0xC0..=0xDF | 0xF1 | 0xF3 => 1,
        0x80..=0xEF | 0xF2 => 2,
        _ => 0,
    }
}

impl Decoder for Midi {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.choice("Signal", &mut self.inverted, super::serial::IDLE);
        f.note("31250 bit/s");
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        let mut u = Uart::new(s, self.ch, 31_250)?;
        u.inverted = self.inverted;
        let mut status = 0u8;
        // the message so far; where it starts
        let (mut data, mut start) = (Vec::new(), None);
        let mut sysex: Option<(u64, usize)> = None;
        loop {
            let c = u.next(s)?;
            let put = |s: &mut Signal, start, kind, t: String| s.put(frame(self.ch, start, c.end, kind).text(t));
            if c.is_break || c.frame_bad {
                s.put(frame(self.ch, c.start, c.end, "error").word("Framing error").error())?;
                (status, sysex, start) = (0, None, None);
                data.clear();
                continue;
            }
            let v = c.value as u8;
            if v >= 0xF8 {
                put(s, c.start, "realtime", text(v, &[]))?;
                continue;
            }
            if let Some((from, n)) = sysex {
                if v < 0x80 {
                    sysex = Some((from, n + 1));
                    continue;
                }
                sysex = None;
                let t = format!("System exclusive, {n} bytes");
                if v == 0xF7 {
                    put(s, from, "sysex", t)?;
                    continue;
                }
                s.put(frame(self.ch, from, c.start, "sysex").text(t + " (not ended)").error())?;
            }
            if v >= 0x80 {
                if let Some(from) = start {
                    s.put(frame(self.ch, from, c.start, "error").word("Incomplete message").error())?;
                    data.clear();
                }
                start = None;
                // a system message ends the running status
                status = 0;
                match v {
                    0xF0 => sysex = Some((c.start, 0)),
                    0xF7 => s.put(frame(self.ch, c.start, c.end, "error").word("Unexpected end of exclusive").error())?,
                    _ if length(v) == 0 => put(s, c.start, "system", text(v, &[]))?,
                    _ => (status, start) = (v, Some(c.start)),
                }
                continue;
            }
            if status == 0 {
                s.put(frame(self.ch, c.start, c.end, "data").num(v as u64, 8).number())?;
                continue;
            }
            // without a new status byte, the last one counts
            let from = *start.get_or_insert(c.start);
            data.push(v);
            if data.len() == length(status) {
                put(s, from, if status < 0xF0 { "channel" } else { "system" }, text(status, &data))?;
                data.clear();
                start = None;
                if status >= 0xF0 {
                    status = 0;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn messages() {
        let mut w = Wave::new(1e6, 1);
        w.us(500.0);
        for b in [0x90, 60, 100, 0xF8, 64, 0, 0xF0, 1, 2, 3, 0xF7, 0xE2, 0, 64, 0xC0, 4, 0xB0, 0xFE, 7, 127, 0xB0, 0x80, 1, 2, 5] {
            w.uart(0, 31250.0, &bytes(b), false);
        }
        w.us(500.0);
        let t = said(&Midi::default(), &w);
        assert_eq!(t, "Ch 1 Note on C4 velocity 100, Clock, Ch 1 Note off E4, System exclusive, 3 bytes, Ch 3 Pitch bend 0, Ch 1 Program 5, Ch 1 Control 7 = 127, Active sensing, !Incomplete message, Ch 1 Note off C#-1 velocity 2");
    }
}
