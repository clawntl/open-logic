//! SMBus: commands and packet error checks on I2C.

use super::common::*;
use super::i2c::{ack, fields, mark, read_write, Event, Reader};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Smbus {
    pub scl: usize,
    pub sda: usize,
    pub pec: bool,
}

impl Default for Smbus {
    fn default() -> Self {
        Self { scl: 1, sda: 2, pec: false }
    }
}

const ADDRESSES: &[(u64, &str)] = &[(0x08, "Host"), (0x0C, "Alert response"), (0x61, "Device default")];

pub fn pec(b: &[u8]) -> u8 {
    let bits: Vec<bool> = b.iter().flat_map(|&b| msb(b as u64, 8)).collect();
    crc(&bits, 7, 8, 0) as u8
}

impl Decoder for Smbus {
    fn fields(&mut self, f: &mut Fields) {
        fields(f, &mut self.scl, &mut self.sda);
        f.choice("Packet error check", &mut self.pec, &[(false, "Not used"), (true, "Last byte")]);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        let mut r = Reader::new(s, self.scl, self.sda)?;
        // every byte since the start, for the check
        let mut all: Vec<u8> = Vec::new();
        let mut write = false;
        // a data byte that may turn out to be the check byte
        let mut held: Option<(u64, u64, u64, bool)> = None;
        loop {
            let e = match r.next(s) {
                Ok(e) => e,
                Err(stop) => {
                    if let Some((start, end, v, nak)) = held {
                        s.put(frame(self.sda, start, end, "data").num(v, 8).after(ack(nak)))?;
                    }
                    return Err(stop);
                }
            };
            if let Some((start, end, v, nak)) = held.take() {
                let f = frame(self.sda, start, end, if matches!(e, Event::Stop { .. }) { "pec" } else { "data" }).num(v, 8);
                s.put(if matches!(e, Event::Stop { .. }) {
                    let ok = all.split_last().is_some_and(|(last, rest)| pec(rest) == *last);
                    f.number().before("PEC ").check(ok)
                } else {
                    f.after(ack(nak))
                })?;
            }
            mark(s, self.sda, &e)?;
            let Event::Byte { start, end, v, nak, index } = e else {
                if matches!(e, Event::Start { repeated: false, .. } | Event::Stop { .. }) {
                    all.clear();
                }
                continue;
            };
            all.push(v as u8);
            let f = |kind| frame(self.sda, start, end, kind);
            if index == 0 {
                write = v & 1 == 0;
                s.put(match name_of(v >> 1, ADDRESSES) {
                    Some(n) => f("address").value(v >> 1).text(format!("{}{n}{}", read_write(v), ack(nak))),
                    None => f("address").num(v >> 1, 7).number().before(read_write(v)).after(ack(nak)),
                })?;
            } else if index == 1 && write {
                s.put(f("command").num(v, 8).number().before("Command ").after(ack(nak)))?;
            } else if self.pec {
                held = Some((start, end, v, nak));
            } else {
                s.put(f("data").num(v, 8).after(ack(nak)))?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::i2c::wave::*;
    use super::super::testing::*;
    use super::*;

    #[test]
    fn transfers() {
        // catalogue check value (CRC-8/SMBUS)
        assert_eq!(pec(b"123456789"), 0xF4);
        let mut w = Wave::new(4e6, 0xFF);
        idle(&mut w);
        write(&mut w, &[0x20 << 1, 0x05, 0x99]);
        stop(&mut w);
        write(&mut w, &[0x20 << 1, 0x06]);
        write(&mut w, &[0x41, 0x12]);
        byte(&mut w, pec(&[0x40, 0x06, 0x41, 0x12]), true);
        stop(&mut w);
        w.us(20.0);
        assert_eq!(said(&Smbus::default(), &w), "Start, Write 0x20 ACK, Command 0x05 ACK, 0x99 ACK, Stop, Start, Write 0x20 ACK, Command 0x06 ACK, Repeated start, Read 0x20 ACK, 0x12 ACK, 0xAA NAK, Stop".replace("0xAA", &format!("0x{:02X}", pec(&[0x40, 0x06, 0x41, 0x12]))));
        let t = said(&Smbus { pec: true, ..Default::default() }, &w);
        assert!(t.contains("!PEC 0x99 (wrong), Stop"), "{t}");
        assert!(t.ends_with(&format!("0x12 ACK, PEC 0x{:02X}, Stop", pec(&[0x40, 0x06, 0x41, 0x12]))), "{t}");
    }
}
