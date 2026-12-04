//! Lines of text, and NMEA 0183 sentences (GPS).

use super::common::*;
use super::serial::Uart;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Nmea {
    pub ch: usize,
    pub baud: u32,
    pub inverted: bool,
}

impl Default for Nmea {
    fn default() -> Self {
        Self { ch: 0, baud: 9600, inverted: false }
    }
}

/// Whether the checksum is right; None when there is none.
fn check(line: &str) -> Option<bool> {
    let body = line.strip_prefix(['$', '!'])?;
    let (text, sum) = body.rsplit_once('*')?;
    Some(u8::from_str_radix(sum, 16) == Ok(text.bytes().fold(0, |x, b| x ^ b)))
}

impl Nmea {
    fn line(&self, s: &mut Signal, start: u64, end: u64, text: &str, bad: bool) -> R<()> {
        if text.is_empty() {
            return Ok(());
        }
        let nmea = text.starts_with(['$', '!']);
        let wrong = check(text) == Some(false);
        let t = if wrong { format!("{text} (checksum wrong)") } else { text.into() };
        s.put(frame(self.ch, start, end, if nmea { "sentence" } else { "text" }).text(t).bad(bad || wrong))
    }
}

impl Decoder for Nmea {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.rate("Bit rate", &mut self.baud, 300..=1_000_000, &[4800, 9600, 38_400, 115_200]);
        f.choice("Signal", &mut self.inverted, super::serial::IDLE);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        let mut u = Uart::new(s, self.ch, self.baud)?;
        u.inverted = self.inverted;
        let (mut t, mut start, mut end, mut bad) = (String::new(), 0, 0, false);
        loop {
            let c = match u.next(s) {
                Ok(c) => c,
                Err(e) => {
                    self.line(s, start, end, &t, bad)?;
                    return Err(e);
                }
            };
            let stops = c.is_break || matches!(c.value, 10 | 13);
            if stops || t.len() >= 400 {
                self.line(s, start, end, &t, bad)?;
                t.clear();
                bad = false;
                if stops {
                    continue;
                }
            }
            if t.is_empty() {
                start = c.start;
            }
            end = c.end;
            bad |= c.bad();
            match c.value as u8 {
                b @ 0x20..=0x7E => t.push(b as char),
                b => t += &format!("\\x{b:02X}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn lines() {
        let mut w = Wave::new(1e6, 1);
        w.us(500.0);
        for b in "$GPGLL,4916.45,N,12311.12,W,225444,A,*1D\r\n$GPZDA,1*00\r\nhi\x01".bytes() {
            w.uart(0, 9600.0, &bytes(b), false);
        }
        w.us(500.0);
        assert_eq!(said(&Nmea::default(), &w), "$GPGLL,4916.45,N,12311.12,W,225444,A,*1D, !$GPZDA,1*00 (checksum wrong), hi\\x01");
    }
}
