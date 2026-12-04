//! TM1637 LED display driver: two wires like I2C, but LSB first and without addresses.

use super::common::*;
use super::i2c::{mark, Event, Reader};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Tm1637 {
    pub clk: usize,
    pub dio: usize,
}

impl Default for Tm1637 {
    fn default() -> Self {
        Self { clk: 0, dio: 1 }
    }
}

/// The character a digit's segments look like.
fn seven_segment(v: u64) -> Option<char> {
    const DIGITS: [u64; 16] = [0x3F, 0x06, 0x5B, 0x4F, 0x66, 0x6D, 0x7D, 0x07, 0x7F, 0x6F, 0x77, 0x7C, 0x39, 0x5E, 0x79, 0x71];
    match v & 0x7F {
        0 => Some(' '),
        0x40 => Some('-'),
        v => DIGITS.iter().position(|&d| d == v).and_then(|i| char::from_digit(i as u32, 16)),
    }
}

impl Decoder for Tm1637 {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("CLK", &mut self.clk);
        f.channel("DIO", &mut self.dio);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        let mut r = Reader::new(s, self.clk, self.dio)?;
        let mut reading = false;
        loop {
            let e = r.next(s)?;
            mark(s, self.dio, &e)?;
            let Event::Byte { start, end, v, nak, index } = e else {
                if matches!(e, Event::Stop { .. }) {
                    reading = false;
                }
                continue;
            };
            let v = (v as u8).reverse_bits() as u64;
            let f = |kind| frame(self.dio, start, end, kind).value(v);
            s.put(if index == 0 {
                let t = match v >> 6 {
                    1 => {
                        reading = v & 3 == 2;
                        format!("{}{}", if reading { "Read keys" } else { "Write display" }, if v & 4 != 0 { ", fixed address" } else { "" })
                    }
                    2 if v & 8 != 0 => format!("Display on, brightness {}", (v & 7) + 1),
                    2 => "Display off".into(),
                    3 => format!("Address {}", v & 15),
                    _ => format!("Unknown command 0x{v:02X}"),
                };
                f("command").text(t).bad(nak || v >> 6 == 0)
            } else if reading {
                f("keys").num(v, 8).number().before("Keys ")
            } else {
                let dot = if v & 0x80 != 0 { "." } else { "" };
                let look = seven_segment(v).map(|c| format!(" '{c}{dot}'")).unwrap_or_default();
                f("digit").text(format!("0x{v:02X}{look}")).bad(nak)
            })?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::i2c::wave::*;
    use super::super::testing::*;
    use super::*;

    #[test]
    fn display() {
        let mut w = Wave::new(4e6, 0xFF);
        idle(&mut w);
        write(&mut w, &[0x40u8.reverse_bits()]);
        stop(&mut w);
        write(&mut w, &[0xC0, 0x06, 0xDB].map(u8::reverse_bits));
        stop(&mut w);
        write(&mut w, &[0x8Fu8.reverse_bits()]);
        stop(&mut w);
        let t = said(&Tm1637 { clk: SCL, dio: SDA }, &w);
        assert_eq!(t, "Start, Write display, Stop, Start, Address 0, 0x06 '1', 0xDB '2.', Stop, Start, Display on, brightness 8, Stop");
    }
}
