//! I3C: addresses, common commands, dynamic address assignment and data with its parity, and the
//! HDR modes DDR, TSP and TSL. The others are marked up to where they end.

use super::common::*;
use super::hdr;
use super::i2c::{ack, fields, mark, read_write, Event, Reader};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct I3c {
    pub scl: usize,
    pub sda: usize,
}

impl Default for I3c {
    fn default() -> Self {
        Self { scl: 1, sda: 2 }
    }
}

const COMMANDS: &[(u64, &str)] = &[
    (0x00, "ENEC"),
    (0x01, "DISEC"),
    (0x02, "ENTAS0"),
    (0x03, "ENTAS1"),
    (0x04, "ENTAS2"),
    (0x05, "ENTAS3"),
    (0x06, "RSTDAA"),
    (0x07, "ENTDAA"),
    (0x08, "DEFSLVS"),
    (0x09, "SETMWL"),
    (0x0A, "SETMRL"),
    (0x0B, "ENTTM"),
    (0x20, "ENTHDR0 (DDR)"),
    (0x21, "ENTHDR1 (TSP)"),
    (0x22, "ENTHDR2 (TSL)"),
    (0x23, "ENTHDR3 (BT)"),
    (0x24, "ENTHDR4"),
    (0x25, "ENTHDR5"),
    (0x26, "ENTHDR6"),
    (0x27, "ENTHDR7"),
    (0x28, "SETXTIME"),
    (0x29, "SETAASA"),
    (0x2A, "RSTACT"),
    (0x80, "ENEC (direct)"),
    (0x81, "DISEC (direct)"),
    (0x82, "ENTAS0 (direct)"),
    (0x83, "ENTAS1 (direct)"),
    (0x84, "ENTAS2 (direct)"),
    (0x85, "ENTAS3 (direct)"),
    (0x86, "RSTDAA (direct)"),
    (0x87, "SETDASA"),
    (0x88, "SETNEWDA"),
    (0x89, "SETMWL (direct)"),
    (0x8A, "SETMRL (direct)"),
    (0x8B, "GETMWL"),
    (0x8C, "GETMRL"),
    (0x8D, "GETPID"),
    (0x8E, "GETBCR"),
    (0x8F, "GETDCR"),
    (0x90, "GETSTATUS"),
    (0x91, "GETACCMST"),
    (0x94, "GETMXDS"),
    (0x95, "GETCAPS"),
    (0x98, "SETXTIME (direct)"),
    (0x99, "GETXTIME"),
    (0x9A, "RSTACT (direct)"),
];

impl Decoder for I3c {
    fn fields(&mut self, f: &mut Fields) {
        fields(f, &mut self.scl, &mut self.sda);
        f.note("Data is taken to be I3C's, with parity in place of the acknowledge. HDR-BT is marked but not decoded.");
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        let mut r = Reader::new(s, self.scl, self.sda)?;
        let (mut read, mut broadcast, mut command) = (false, false, None);
        // dynamic address assignment: 1 the device's numbers come, 2 its new address
        let mut daa = 0;
        loop {
            let e = r.next(s)?;
            mark(s, self.sda, &e)?;
            let Event::Byte { start, end, v, nak, index } = e else {
                r.size = 9;
                daa = 0;
                if matches!(e, Event::Stop { .. } | Event::Start { repeated: false, .. }) {
                    command = None;
                }
                continue;
            };
            let f = |kind| frame(self.sda, start, end, kind);
            if daa == 1 {
                // 48 bits of provisioned ID, BCR, DCR
                let v = v << 1 | nak as u64;
                s.put(f("device").value(v).text(format!("PID 0x{:012X} BCR 0x{:02X} DCR 0x{:02X}", v >> 16, v >> 8 & 0xFF, v & 0xFF)))?;
                (r.size, daa) = (9, 2);
            } else if daa == 2 {
                let ok = (v >> 1).count_ones() % 2 != v as u32 & 1;
                s.put(f("address").num(v >> 1, 7).number().before("New address ").after(match (ok, nak) {
                    (false, _) => " (parity wrong)",
                    (_, nak) => ack(nak),
                }).bad(!ok))?;
                daa = 0;
            } else if index == 0 {
                (broadcast, read) = (v >> 1 == 0x7E, v & 1 == 1);
                s.put(if broadcast {
                    f("address").value(0x7E).text(format!("{}broadcast{}", read_write(v), ack(nak)))
                } else {
                    f("address").num(v >> 1, 7).number().before(read_write(v)).after(ack(nak))
                })?;
                if broadcast && read && command == Some(7) && !nak {
                    (r.size, daa) = (64, 1);
                }
            } else {
                // the ninth bit: odd parity of what is written; whether more follows, when reading
                let ok = read || v.count_ones() % 2 != nak as u32;
                let note = match (ok, read, nak) {
                    (false, ..) => " (parity wrong)",
                    (_, true, false) => " (last)",
                    _ => "",
                };
                let is_command = broadcast && !read && index == 1;
                if is_command {
                    command = Some(v);
                }
                s.put(match name_of(v, COMMANDS).filter(|_| is_command) {
                    Some(n) => f("command").value(v).text(format!("{n}{note}")).bad(!ok),
                    None if is_command => f("command").num(v, 8).number().before("Command ").after(note).bad(!ok),
                    None => f("data").num(v, 8).after(note).bad(!ok),
                })?;
                if is_command && (0x20..=0x27).contains(&v) {
                    let from = hdr::decode(s, self.scl, self.sda, r.position(), v & 7)?;
                    r.go_on_from(from);
                }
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
        let odd = |v: u8| v.count_ones() % 2 == 0;
        let mut w = Wave::new(4e6, 0xFF);
        idle(&mut w);
        // ENTDAA, one device
        write(&mut w, &[0x7E << 1]);
        byte(&mut w, 7, odd(7));
        write(&mut w, &[0x7E << 1 | 1]);
        let id = 0x0123_4567_89AB_0EC4u64;
        for i in (0..64).rev() {
            bit(&mut w, id >> i & 1 == 1);
        }
        let a = 0x08u8;
        byte(&mut w, a << 1 | (a.count_ones() % 2 == 0) as u8, false);
        stop(&mut w);
        // a private write and read
        write(&mut w, &[a << 1]);
        byte(&mut w, 0x31, odd(0x31));
        byte(&mut w, 0x30, !odd(0x30));
        write(&mut w, &[a << 1 | 1]);
        byte(&mut w, 0x55, true);
        byte(&mut w, 0x56, false);
        stop(&mut w);
        // ENTHDR0, something, exit
        write(&mut w, &[0x7E << 1]);
        byte(&mut w, 0x20, odd(0x20));
        w.set(SDA, true).us(1.0).set(SCL, true).us(1.0).set(SDA, false).us(1.0).set(SCL, false).us(1.0);
        for _ in 0..4 {
            w.set(SDA, true).us(0.5).set(SDA, false).us(0.5);
        }
        stop(&mut w);
        assert_eq!(
            said(&I3c::default(), &w),
            "Start, Write broadcast ACK, ENTDAA, Repeated start, Read broadcast ACK, PID 0x0123456789AB BCR 0x0E DCR 0xC4, New address 0x08 ACK, Stop, \
             Start, Write 0x08 ACK, 0x31, !0x30 (parity wrong), Repeated start, Read 0x08 ACK, 0x55, 0x56 (last), Stop, \
             Start, Write broadcast ACK, ENTHDR0 (DDR), !Preamble 10, HDR exit, Stop"
        );
    }

    /// Enters an HDR mode; SCL is low after it.
    fn enter(w: &mut Wave, mode: u8) {
        idle(w);
        write(w, &[0x7E << 1]);
        byte(w, 0x20 | mode, odd(0x20 | mode));
    }
    fn odd(v: u8) -> bool {
        v.count_ones() % 2 == 0
    }
    fn exit(w: &mut Wave) {
        w.set(SCL, false).us(1.0).set(SDA, true).us(1.0);
        for _ in 0..4 {
            w.set(SDA, false).us(1.0).set(SDA, true).us(1.0);
        }
        w.set(SDA, false).us(1.0);
        stop(w);
    }
    fn restart(w: &mut Wave) {
        w.set(SCL, false).us(1.0).set(SDA, true).us(1.0).set(SDA, false).us(1.0).set(SDA, true).us(1.0).set(SDA, false).us(1.0).set(SDA, true).us(1.0).set(SCL, true).us(1.0);
    }
    /// Odd parity of the odd bits and of the even bits.
    fn parity(v: u16) -> u32 {
        let one = |mask: u16| (v & mask).count_ones() % 2;
        one(0xAAAA) << 1 | (one(0x5555) ^ 1)
    }
    struct Ddr {
        scl: bool,
        crc: Vec<bool>,
    }
    impl Ddr {
        fn bits(&mut self, w: &mut Wave, v: u32, n: u32) {
            for b in msb(v as u64, n) {
                w.us(0.5).set(SDA, b).us(0.5);
                self.scl = !self.scl;
                w.set(SCL, self.scl);
            }
        }
        fn word(&mut self, w: &mut Wave, preamble: u32, v: u16, wrong: bool) {
            self.crc.extend(msb(v as u64, 16));
            self.bits(w, preamble << 18 | (v as u32) << 2 | parity(v) ^ wrong as u32, 20);
        }
        fn end(&mut self, w: &mut Wave) {
            let c = crc(&self.crc, 5, 5, 0x1F);
            self.bits(w, (0b01_1100 << 5 | c) << 2 | 3, 13);
        }
    }

    #[test]
    fn ddr() {
        let mut w = Wave::new(8e6, 0xFF);
        enter(&mut w, 0);
        let mut d = Ddr { scl: false, crc: vec![] };
        d.word(&mut w, 1, 0x05 << 8 | 0x08 << 1, false);
        d.word(&mut w, 2, 0x1234, false);
        d.word(&mut w, 3, 0xFFFE, true);
        d.end(&mut w);
        restart(&mut w);
        // after a restart the clock is high: it falls, and the first bit is at a rising edge
        w.us(1.0).set(SCL, false);
        let mut d = Ddr { scl: false, crc: vec![] };
        d.word(&mut w, 1, 0x8000 | 0x06 << 8 | 0x08 << 1 | 1, false);
        d.word(&mut w, 2, 0xA55A, false);
        d.end(&mut w);
        restart(&mut w);
        w.us(1.0).set(SCL, false);
        let mut d = Ddr { scl: false, crc: vec![] };
        d.word(&mut w, 1, 0x8000 | 0x06 << 8 | 0x09 << 1, false);
        d.bits(&mut w, 3, 2);
        exit(&mut w);
        assert_eq!(
            said(&I3c::default(), &w),
            "Start, Write broadcast ACK, ENTHDR0 (DDR), Write command 0x05 to 0x08, 0x1234, !0xFFFE (parity wrong), CRC 0x0C, HDR restart, \
             Read command 0x06 from 0x08, 0xA55A, CRC 0x1A, HDR restart, Read command 0x06 from 0x09, NACK, HDR exit, Stop"
        );
    }

    /// Ternary symbols: 0 both lines change, 1 SCL, 2 SDA.
    fn ternary(w: &mut Wave, at: &mut (bool, bool), v: u16, legacy: bool) {
        let one = |mask: u16| (v & mask).count_ones() % 2;
        let word = (v as u32) << 2 | one(0xAAAA) << 1 | one(0x5555);
        for k in (0..6).rev() {
            let x = word >> (3 * k) & 7;
            for trit in [x / 3, x % 3] {
                // a rise of SCL that the next symbol wouldn't end gets one that does
                if legacy && at.0 && trit != 0 {
                    at.0 = false;
                    w.set(SCL, false).us(1.0);
                }
                if trit != 2 {
                    at.0 = !at.0;
                }
                if trit != 1 {
                    at.1 = !at.1;
                }
                w.set(SCL, at.0).set(SDA, at.1).us(1.0);
            }
        }
    }
    #[test]
    fn ternary_modes() {
        for legacy in [false, true] {
            let mut w = Wave::new(8e6, 0xFF);
            enter(&mut w, 1 + legacy as u8);
            let mut at = (false, odd(0x21 + legacy as u8));
            for v in [0x05u16 << 8 | 0x08 << 1, 0x1234, 0xFFFF, 0x0000, 0x9AC7] {
                ternary(&mut w, &mut at, v, legacy);
            }
            restart(&mut w);
            let mut at = (true, true);
            for v in [0x8600u16 | 0x09 << 1, 0xDEAD] {
                ternary(&mut w, &mut at, v, legacy);
            }
            exit(&mut w);
            let name = if legacy { "ENTHDR2 (TSL)" } else { "ENTHDR1 (TSP)" };
            assert_eq!(
                said(&I3c::default(), &w),
                format!("Start, Write broadcast ACK, {name}, Write command 0x05 to 0x08, 0x1234, 0xFFFF, 0x0000, 0x9AC7, HDR restart, Read command 0x06 from 0x09, 0xDEAD, HDR exit, Stop")
            );
        }
    }
}
