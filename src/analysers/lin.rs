//! LIN.

use super::common::*;
use super::serial::{Char, Uart};

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Sum {
    Either,
    Enhanced,
    Classic,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Lin {
    pub ch: usize,
    pub baud: u32,
    pub sum: Sum,
}

impl Default for Lin {
    fn default() -> Self {
        Self { ch: 0, baud: 19_200, sum: Sum::Either }
    }
}

/// Identifier with its two parity bits.
pub fn protect(id: u8) -> u8 {
    let b = |n: u8| id >> n & 1;
    id | (b(0) ^ b(1) ^ b(2) ^ b(4)) << 6 | (1 ^ b(1) ^ b(3) ^ b(4) ^ b(5)) << 7
}

/// Inverted sum with the carry added in.
pub fn checksum(bytes: impl Iterator<Item = u8>) -> u8 {
    !bytes.fold(0u16, |s, b| {
        let s = s + b as u16;
        if s > 255 { s - 255 } else { s }
    }) as u8
}

impl Lin {
    fn response(&self, s: &mut Signal, pid: u8, data: &[Char]) -> R<()> {
        let Some((last, data)) = data.split_last() else { return Ok(()) };
        for c in data {
            s.put(frame(self.ch, c.start, c.end, "data").num(c.value, 8).after(c.note()).bad(c.bad()))?;
        }
        let plain = || data.iter().map(|c| c.value as u8);
        let (classic, enhanced) = (checksum(plain()), checksum(std::iter::once(pid).chain(plain())));
        let v = last.value as u8;
        // diagnostic frames always have the classic one
        let sum = if pid & 0x3F >= 0x3C { Sum::Classic } else { self.sum };
        let ok = !data.is_empty() && (sum != Sum::Enhanced && v == classic || sum != Sum::Classic && v == enhanced);
        s.put(frame(self.ch, last.start, last.end, "checksum").num(v as u64, 8).number().before("Checksum ").check(ok && !last.bad()))
    }
}

impl Decoder for Lin {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.rate("Bit rate", &mut self.baud, 1000..=20_000, &[2400, 9600, 10_400, 19_200]);
        f.choice("Checksum", &mut self.sum, &[(Sum::Either, "Either"), (Sum::Enhanced, "Enhanced (2.x)"), (Sum::Classic, "Classic (1.x)")]);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        let mut u = Uart::new(s, self.ch, self.baud)?;
        let mut next: Option<Char> = None;
        loop {
            let c = match next.take() {
                Some(c) => c,
                None => u.next(s)?,
            };
            if !c.is_break {
                s.put(frame(self.ch, c.start, c.end, "data").num(c.value, 8).after(c.note()).bad(c.bad()))?;
                continue;
            }
            s.put(frame(self.ch, c.start, c.end, "break").word("Break"))?;
            let sync = u.next(s)?;
            if sync.is_break {
                next = Some(sync);
                continue;
            }
            s.put(frame(self.ch, sync.start, sync.end, "sync").num(sync.value, 8).number().before("Sync ").check(sync.value == 0x55))?;
            let id = u.next(s)?;
            if id.is_break {
                next = Some(id);
                continue;
            }
            let pid = id.value as u8;
            let ok = protect(pid & 0x3F) == pid && !id.bad();
            s.put(frame(self.ch, id.start, id.end, "identifier").num(pid as u64 & 0x3F, 6).number().before("ID ").after(if ok { "" } else { " (parity wrong)" }).bad(!ok))?;
            // the response: up to 8 data bytes and the checksum, ended by silence
            let mut data: Vec<Char> = Vec::new();
            let mut ended = Ok(());
            while data.len() < 9 {
                match u.next_until(s, (u.pos as f64 + u.bit * 50.0) as u64) {
                    Ok(Some(c)) if c.is_break => {
                        next = Some(c);
                        break;
                    }
                    Ok(Some(c)) => data.push(c),
                    Ok(None) => break,
                    Err(e) => {
                        ended = Err(e);
                        break;
                    }
                }
            }
            if data.is_empty() && ended.is_ok() {
                s.put(frame(self.ch, id.end, id.end, "response").word("No response").error())?;
            }
            self.response(s, pid, &data)?;
            ended?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn known_values() {
        // LIN 2.1 specification, section 2.8.3
        assert_eq!(checksum([0x4A, 0x55, 0x93, 0xE5].into_iter()), 0xE6);
        assert_eq!((protect(0x3C), protect(0x3D), protect(0)), (0x3C, 0x7D, 0x80));
    }
    #[test]
    fn frames() {
        let mut w = Wave::new(1e6, 1);
        let b = 1e6 / 19200.0;
        w.us(1000.0);
        for (id, data, sum) in [(0x23u8, vec![1u8, 2], Some(0x55)), (0x3C, vec![9], None), (0x10, vec![], None)] {
            w.pulses(0, &[(false, 13.0 * b), (true, 1.5 * b)]);
            w.uart(0, 19200.0, &bytes(0x55), false).uart(0, 19200.0, &bytes(protect(id)), false).us(3.0 * b);
            for d in &data {
                w.uart(0, 19200.0, &bytes(*d), false);
            }
            if !data.is_empty() {
                w.uart(0, 19200.0, &bytes(sum.unwrap_or(checksum(data.into_iter()))), false);
            }
            w.us(5000.0);
        }
        assert_eq!(said(&Lin::default(), &w), "Break, Sync 0x55, ID 0x23, 0x01, 0x02, !Checksum 0x55 (wrong), Break, Sync 0x55, ID 0x3C, 0x09, Checksum 0xF6, Break, Sync 0x55, ID 0x10, !No response");
    }
}
