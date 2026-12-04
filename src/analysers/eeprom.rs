//! I2C EEPROMs (24xx).

use super::common::*;
use super::i2c::{ack, fields, mark, Event, Reader};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Eeprom {
    pub scl: usize,
    pub sda: usize,
    pub address_bytes: u32,
}

impl Default for Eeprom {
    fn default() -> Self {
        Self { scl: 1, sda: 2, address_bytes: 2 }
    }
}

impl Decoder for Eeprom {
    fn fields(&mut self, f: &mut Fields) {
        fields(f, &mut self.scl, &mut self.sda);
        f.choice("Memory address", &mut self.address_bytes, &[(1, "1 byte (up to 16 kbit)"), (2, "2 bytes (32 kbit and more)")]);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        let mut r = Reader::new(s, self.scl, self.sda)?;
        let n = self.address_bytes as usize;
        let (mut mine, mut read) = (false, false);
        let (mut from, mut address) = (0, 0);
        loop {
            let e = r.next(s)?;
            mark(s, self.sda, &e)?;
            let Event::Byte { start, end, v, nak, index } = e else { continue };
            let f = |kind| frame(self.sda, start, end, kind);
            if index == 0 {
                // 1010 and three bits of device address (of memory address, in some sizes)
                (mine, read) = (v >> 4 == 0xA, v & 1 == 1);
                s.put(if mine {
                    f("control").num(v >> 1 & 7, 3).number().before(if read { "Read, device " } else { "Write, device " }).after(ack(nak))
                } else {
                    f("control").num(v >> 1, 7).number().before("Not an EEPROM: ").after(ack(nak))
                })?;
            } else if mine && !read && index <= n {
                if index == 1 {
                    (from, address) = (start, 0);
                }
                address = address << 8 | v;
                if index == n {
                    s.put(frame(self.sda, from, end, "address").num(address, 8 * n as u32).number().before("Address ").after(ack(nak)))?;
                }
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
        let mut w = Wave::new(4e6, 0xFF);
        idle(&mut w);
        write(&mut w, &[0xA2, 0x12, 0x34, 0x55]);
        stop(&mut w);
        write(&mut w, &[0xA0, 0, 1]);
        write(&mut w, &[0xA1, 0x66]);
        byte(&mut w, 0x77, true);
        stop(&mut w);
        assert_eq!(said(&Eeprom::default(), &w), "Start, Write, device 0x1 ACK, Address 0x1234 ACK, 0x55 ACK, Stop, Start, Write, device 0x0 ACK, Address 0x0001 ACK, Repeated start, Read, device 0x0 ACK, 0x66 ACK, 0x77 NAK, Stop");
    }
}
