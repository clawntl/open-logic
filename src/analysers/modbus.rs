//! Modbus RTU.

use super::common::*;
use super::serial::{Char, Parity, Uart, PARITIES};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Modbus {
    pub ch: usize,
    pub baud: u32,
    pub parity: Parity,
    pub stop: u32,
    pub inverted: bool,
}

impl Default for Modbus {
    fn default() -> Self {
        Self { ch: 0, baud: 9600, parity: Parity::Even, stop: 2, inverted: false }
    }
}

const FUNCTIONS: &[(u64, &str)] = &[
    (1, "Read coils"),
    (2, "Read discrete inputs"),
    (3, "Read holding registers"),
    (4, "Read input registers"),
    (5, "Write single coil"),
    (6, "Write single register"),
    (7, "Read exception status"),
    (8, "Diagnostics"),
    (11, "Get comm event counter"),
    (12, "Get comm event log"),
    (15, "Write multiple coils"),
    (16, "Write multiple registers"),
    (17, "Report server ID"),
    (20, "Read file record"),
    (21, "Write file record"),
    (22, "Mask write register"),
    (23, "Read/write multiple registers"),
    (24, "Read FIFO queue"),
    (43, "Encapsulated interface"),
];
const EXCEPTIONS: &[(u64, &str)] = &[
    (1, "Illegal function"),
    (2, "Illegal data address"),
    (3, "Illegal data value"),
    (4, "Server device failure"),
    (5, "Acknowledge"),
    (6, "Server device busy"),
    (8, "Memory parity error"),
    (10, "Gateway path unavailable"),
    (11, "Gateway target failed to respond"),
];

pub fn crc16(bytes: impl Iterator<Item = u8>) -> u16 {
    bytes.fold(0xFFFF, |mut c, b| {
        c ^= b as u16;
        for _ in 0..8 {
            c = if c & 1 == 1 { c >> 1 ^ 0xA001 } else { c >> 1 };
        }
        c
    })
}

impl Modbus {
    fn message(&self, s: &mut Signal, m: &[Char]) -> R<()> {
        if m.len() < 4 {
            let (Some(a), Some(b)) = (m.first(), m.last()) else { return Ok(()) };
            return s.put(frame(self.ch, a.start, b.end, "error").text(format!("Too short ({} bytes)", m.len())).error());
        }
        let v = |i: usize| m[i].value;
        let at = |i: usize, kind| frame(self.ch, m[i].start, m[i].end, kind).bad(m[i].bad());
        let f = at(0, "address");
        s.put(if v(0) == 0 { f.value(0).word("Broadcast") } else { f.num(v(0), 8).number().before("Address ") })?;
        let exception = v(1) & 0x80 != 0;
        let name = name_of(v(1) & 0x7F, FUNCTIONS).map(|n| n.to_string()).unwrap_or(format!("Function {}", v(1) & 0x7F));
        s.put(at(1, "function").value(v(1)).text(if exception { name + " failed" } else { name }))?;
        let n = m.len() - 2;
        for i in 2..n {
            match name_of(v(i), EXCEPTIONS).filter(|_| exception && i == 2) {
                Some(e) => s.put(at(i, "exception").value(v(i)).word(e))?,
                None => s.put(at(i, "data").num(v(i), 8))?,
            }
        }
        let crc = v(n) | v(n + 1) << 8;
        let ok = crc16(m[..n].iter().map(|c| c.value as u8)) as u64 == crc;
        s.put(frame(self.ch, m[n].start, m[n + 1].end, "crc").num(crc, 16).number().before("CRC ").check(ok))
    }
}

impl Decoder for Modbus {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.rate("Bit rate", &mut self.baud, 300..=1_000_000, &[9600, 19_200, 38_400, 115_200]);
        f.choice("Parity", &mut self.parity, PARITIES);
        f.choice("Stop bits", &mut self.stop, &[(2, "1"), (4, "2")]);
        f.choice("Signal", &mut self.inverted, super::serial::IDLE);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        let mut u = Uart::new(s, self.ch, self.baud)?;
        (u.parity, u.stop, u.inverted) = (self.parity, self.stop, self.inverted);
        // A message ends with 3.5 characters of silence (from 19200 bit/s up, 1.75 ms), and none
        // has gaps of 1.5. Some senders are less strict.
        let gap = (u.bit * 11.0 * 2.5).max(s.us(1000.0).min(u.bit * 11.0 * 8.0));
        let mut m: Vec<Char> = Vec::new();
        loop {
            let c = if m.is_empty() { u.next(s).map(Some) } else { u.next_until(s, (u.pos as f64 + gap) as u64) };
            match c {
                Ok(Some(c)) if !c.is_break && m.len() < 256 => m.push(c),
                Ok(c) => {
                    self.message(s, &m)?;
                    m.clear();
                    if let Some(c) = c {
                        if c.is_break {
                            s.put(frame(self.ch, c.start, c.end, "break").word("Break"))?;
                        } else {
                            m.push(c);
                        }
                    }
                }
                Err(e) => {
                    self.message(s, &m)?;
                    return Err(e);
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
        // catalogue check value (CRC-16/MODBUS)
        assert_eq!(crc16(b"123456789".iter().copied()), 0x4B37);
        let mut w = Wave::new(1e6, 1);
        w.us(8000.0);
        for m in [&[0x11u8, 3, 0, 0x6B, 0, 3, 0x76, 0x87][..], &[0x11, 0x83, 2, 0xC1, 0x34], &[1, 6, 0, 0, 0, 0]] {
            for &b in m {
                let mut bits = bytes(b);
                bits.push(b.count_ones() % 2 == 1);
                w.uart(0, 9600.0, &bits, false);
            }
            w.us(5000.0);
        }
        assert_eq!(said(&Modbus::default(), &w), "Address 0x11, Read holding registers, 0x00, 0x6B, 0x00, 0x03, CRC 0x8776, Address 0x11, Read holding registers failed, Illegal data address, CRC 0x34C1, Address 0x01, Write single register, 0x00, 0x00, !CRC 0x0000 (wrong)");
    }
}
