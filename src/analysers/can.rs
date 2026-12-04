//! CAN 2.0 (standard and extended) and CAN FD, from the logic-level RX line.

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Can {
    pub ch: usize,
    pub bitrate: u32,
    pub fd: bool,
    pub data_bitrate: u32,
    /// Sample points, percent.
    pub sample_point: u32,
    pub data_sample_point: u32,
    pub inverted: bool,
}

impl Default for Can {
    fn default() -> Self {
        Self { ch: 0, bitrate: 500_000, fd: false, data_bitrate: 2_000_000, sample_point: 75, data_sample_point: 75, inverted: false }
    }
}

const FD_LEN: [usize; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 12, 16, 20, 24, 32, 48, 64];

enum Fail {
    Stop(Stop),
    Error(&'static str, u64),
}
impl From<Stop> for Fail {
    fn from(s: Stop) -> Self {
        Fail::Stop(s)
    }
}

/// Reads bits, following the edges as a receiver does.
struct Reader<'a> {
    s: &'a mut Signal,
    ch: usize,
    inverted: bool,
    /// Start of the next bit, its length, and the sample point in it.
    t: f64,
    bit: f64,
    sp: f64,
    stuffing: bool,
    run: (bool, u32),
    /// Bits since the start of frame, with and without stuff bits.
    wire: Vec<bool>,
    bits: Vec<bool>,
}

type Bit = (bool, u64, u64);

impl Reader<'_> {
    fn raw(&mut self) -> Result<Bit, Fail> {
        let at = (self.t + self.sp * self.bit) as u64;
        let v = self.s.level(self.ch, at)? != self.inverted;
        let start = self.t;
        self.t = self.sync(at, self.t + self.bit)?;
        Ok((v, start as u64, self.t as u64))
    }
    /// The expected bit boundary, or the edge close to it.
    fn sync(&mut self, after: u64, expected: f64) -> R<f64> {
        let e = match self.s.edge_until(self.ch, after, (expected + self.bit * 0.4) as u64) {
            Err(Stop::End) => None,
            e => e?,
        };
        Ok(e.map(|e| e as f64).filter(|e| (e - expected).abs() < self.bit * 0.4).unwrap_or(expected))
    }
    fn bit(&mut self) -> Result<Bit, Fail> {
        loop {
            let (b, s, e) = self.raw()?;
            self.wire.push(b);
            if self.stuffing && self.run.1 == 5 {
                if b == self.run.0 {
                    return Err(Fail::Error("Stuff error", s));
                }
                self.run = (b, 1);
                continue;
            }
            self.run = if b == self.run.0 { (b, self.run.1 + 1) } else { (b, 1) };
            self.bits.push(b);
            return Ok((b, s, e));
        }
    }
    fn field(&mut self, n: usize) -> Result<(u64, u64, u64), Fail> {
        let (mut v, mut start, mut end) = (0, 0, 0);
        for i in 0..n {
            let (b, s, e) = self.bit()?;
            if i == 0 {
                start = s;
            }
            end = e;
            v = v << 1 | b as u64;
        }
        Ok((v, start, end))
    }
    /// Change the bit rate at the sample point of the bit just read, as CAN FD does.
    fn switch(&mut self, bit_start: u64, bit: f64, sp: f64) -> R<()> {
        let at = bit_start as f64 + self.sp * self.bit;
        (self.bit, self.sp) = (bit, sp);
        self.t = self.sync(at as u64, at + (1.0 - sp) * bit)?;
        Ok(())
    }
}

impl Decoder for Can {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("RX", &mut self.ch);
        f.rate("Bit rate", &mut self.bitrate, 1000..=1_000_000, &[125_000, 250_000, 500_000, 1_000_000]);
        f.number("Sample point", &mut self.sample_point, 50..=95, " %");
        f.choice("Frames", &mut self.fd, &[(false, "CAN 2.0"), (true, "CAN 2.0 and FD")]);
        if self.fd || matches!(f, Fields::Tidy) {
            f.rate("Data bit rate", &mut self.data_bitrate, 1000..=8_000_000, &[1_000_000, 2_000_000, 4_000_000]);
            f.number("Data sample point", &mut self.data_sample_point, 50..=95, " %");
        }
        f.choice("Dominant is", &mut self.inverted, &[(false, "Low"), (true, "High")]);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.ch])?;
        let bit = s.bit(self.bitrate, 4.0)?;
        if self.fd {
            s.bit(self.data_bitrate, 4.0)?;
        }
        let mut pos = s.start();
        loop {
            let e = s.next_edge(self.ch, pos)?;
            pos = e;
            // A frame starts with a dominant edge after the bus was recessive for a while
            // (11 bits: ACK delimiter, end of frame, intermission).
            let recessive_since = s.prev_edge(self.ch, e - 1)?.unwrap_or(s.start());
            if s.level(self.ch, e)? != self.inverted || ((e - recessive_since) as f64) < 9.5 * bit {
                continue;
            }
            let mut r = Reader {
                s: &mut *s,
                ch: self.ch,
                inverted: self.inverted,
                t: e as f64,
                bit,
                sp: self.sample_point as f64 / 100.0,
                stuffing: true,
                run: (true, 0),
                wire: Vec::new(),
                bits: Vec::new(),
            };
            match self.frame(&mut r) {
                Ok(()) => pos = r.t as u64 - 1,
                Err(Fail::Stop(stop)) => return Err(stop),
                Err(Fail::Error(text, at)) => {
                    s.put(frame(self.ch, at, (at as f64 + bit) as u64, "error").word(text).error())?;
                    pos = at;
                }
            }
        }
    }
}

impl Can {
    fn frame(&self, r: &mut Reader) -> Result<(), Fail> {
        let make = |(v, start, end): (u64, u64, u64), kind| frame(self.ch, start, end, kind).value(v);
        let num = |(v, start, end): (u64, u64, u64), kind, bits| frame(self.ch, start, end, kind).num(v, bits);
        let nominal = (r.bit, r.sp);
        let (_, sof, _) = r.bit()?;
        let (mut id, _, mut id_end) = r.field(11)?;
        let mut rtr = r.bit()?.0; // RTR, or SRR in an extended frame
        let ext = r.bit()?.0;
        if ext {
            let (low, _, end) = r.field(18)?;
            (id, id_end) = (id << 18 | low, end);
            rtr = r.bit()?.0;
        }
        let fd = {
            // FDF: recessive in a CAN FD frame
            let (b, s, _) = r.bit()?;
            if b && !self.fd {
                return Err(Fail::Error("CAN FD frame (turn on FD)", s));
            }
            b
        };
        let mut info = String::new();
        if fd {
            rtr = false;
            r.bit()?; // res
            let (brs, start, _) = r.bit()?;
            if brs {
                r.switch(start, r.s.rate / self.data_bitrate as f64, self.data_sample_point as f64 / 100.0)?;
            }
            let esi = r.bit()?.0;
            info = format!(" FD{}{}", if brs { " BRS" } else { "" }, if esi { " ESI" } else { "" });
        } else if ext {
            r.bit()?; // r0
        }
        let id_text = if ext { format!("ID 0x{id:08X}") } else { format!("ID 0x{id:03X}") };
        r.s.put(make((id, sof, id_end), "identifier").text(id_text + if rtr { " RTR" } else { "" }))?;
        let dlc = r.field(4)?;
        r.s.put(make(dlc, "control").text(format!("DLC {}{info}", dlc.0)))?;
        let len = if fd { FD_LEN[dlc.0 as usize] } else if rtr { 0 } else { (dlc.0 as usize).min(8) };
        for _ in 0..len {
            let b = r.field(8)?;
            r.s.put(num(b, "data", 8))?;
        }
        let last_start;
        if fd {
            // A stuff bit at a fixed place before every 4 bits: stuff count (3 Gray coded bits and
            // parity), then the CRC. The stuff bit inverts the bit before it.
            let (width, poly) = if len <= 16 { (17, 0x1685B) } else { (21, 0x102899) };
            let stuffed = (r.wire.len() - r.bits.len()) as u64;
            let mut wire = std::mem::take(&mut r.wire);
            r.stuffing = false;
            let mut before = r.run.0;
            let (mut count, mut v, mut start, mut end) = (0u64, 0u64, 0, 0);
            let mut fixed_ok = true;
            for i in 0..4 + width as usize {
                if i % 4 == 0 {
                    fixed_ok &= r.raw()?.0 != before;
                }
                let (b, s, e) = r.raw()?;
                before = b;
                if i < 4 {
                    count = count << 1 | b as u64;
                    wire.push(b);
                } else {
                    if i == 4 {
                        start = s;
                    }
                    v = v << 1 | b as u64;
                }
                end = e;
            }
            let gray = (stuffed % 8) ^ (stuffed % 8) >> 1;
            let count_ok = count >> 1 == gray && count.count_ones() % 2 == 0;
            let ok = crc(&wire, poly, width, 1 << (width - 1)) as u64 == v;
            let why = if !ok { " (wrong)" } else if !count_ok { " (stuff count wrong)" } else if !fixed_ok { " (stuff error)" } else { "" };
            r.s.put(num((v, start, end), "crc", width).number().before("CRC ").after(why).bad(!why.is_empty()))?;
            last_start = r.raw()?.1; // CRC delimiter
            if r.bit != nominal.0 {
                r.switch(last_start, nominal.0, nominal.1)?;
            }
        } else {
            let want = crc(&r.bits, 0x4599, 15, 0) as u64;
            let c = r.field(15)?;
            // a stuff bit can follow the CRC's last bit
            if r.run.1 == 5 {
                let (b, s, _) = r.raw()?;
                if b == r.run.0 {
                    return Err(Fail::Error("Stuff error", s));
                }
            }
            r.s.put(num(c, "crc", 15).number().before("CRC ").check(c.0 == want))?;
            r.raw()?; // CRC delimiter
        }
        let (ack, s, e) = r.raw()?;
        r.s.put(make((!ack as u64, s, e), "ack").word(if ack { "No ACK" } else { "ACK" }).bad(ack))?;
        let (b, s, _) = r.raw()?; // ACK delimiter
        if !b {
            // CAN FD allows the acknowledge to last two bits
            if !fd {
                return Err(Fail::Error("Form error", s));
            }
            r.raw()?;
        }
        for _ in 0..7 {
            let (b, s, _) = r.raw()?;
            if !b {
                return Err(Fail::Error("Error frame", s));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::results;
    use super::super::{Display, Frame};
    use super::*;
    use crate::capture::Capture;

    /// A frame's bits on the wire, built independently of the decoder.
    fn encode(id: u32, ext: bool, data: &[u8], fd: bool, flip: Option<usize>) -> Vec<(bool, bool)> {
        let n = |v: u32, w: u32| (0..w).rev().map(move |i| v >> i & 1 == 1);
        let mut b = vec![false];
        if ext {
            b.extend(n(id >> 18, 11));
            b.extend([true, true]);
            b.extend(n(id & 0x3FFFF, 18));
            b.push(false);
        } else {
            b.extend(n(id, 11));
            b.extend([false, false]);
        }
        let mut fast_from = usize::MAX;
        if fd {
            b.extend([true, false, true]); // FDF res BRS
            fast_from = b.len();
            b.push(false); // ESI
        } else {
            b.extend(if ext { vec![false, false] } else { vec![false] });
        }
        let dlc = FD_LEN.iter().position(|&l| l == data.len()).unwrap();
        b.extend(n(dlc as u32, 4));
        for d in data {
            b.extend(n(*d as u32, 8));
        }
        if !fd {
            let c = crc(&b, 0x4599, 15, 0);
            b.extend(n(c, 15));
        }
        let mut w: Vec<(bool, bool)> = Vec::new();
        let (mut run, mut stuffed) = ((true, 0), 0u32);
        for (i, &x) in b.iter().enumerate() {
            w.push((x, i >= fast_from));
            run = if x == run.0 { (x, run.1 + 1) } else { (x, 1) };
            // FD: no stuff bit after the last data bit, a fixed one follows anyway
            if run.1 == 5 && !(fd && i + 1 == b.len()) {
                w.push((!x, i >= fast_from));
                run = (!x, 1);
                stuffed += 1;
            }
        }
        if fd {
            let (width, poly) = if data.len() <= 16 { (17, 0x1685B) } else { (21, 0x102899) };
            let g = (stuffed % 8) ^ (stuffed % 8) >> 1;
            let sc: Vec<bool> = n(g << 1 | g.count_ones() % 2, 4).collect();
            let mut all: Vec<bool> = w.iter().map(|x| x.0).collect();
            all.extend(&sc);
            let c = crc(&all, poly, width, 1 << (width - 1));
            for (i, x) in sc.into_iter().chain(n(c, width)).enumerate() {
                if i % 4 == 0 {
                    w.push((!w.last().unwrap().0, true));
                }
                w.push((x, true));
            }
        }
        if let Some(i) = flip {
            w[i].0 ^= true;
        }
        w.push((true, fd)); // CRC delimiter
        w.push((false, false)); // ACK
        w.extend([(true, false); 11]);
        w
    }

    fn wave(frames: &[Vec<(bool, bool)>], rate: f64, drift: f64) -> Capture {
        let (slow, fast) = (rate / 500e3 * drift, rate / 2e6 * drift);
        let mut data = vec![1u8; (slow * 20.0) as usize];
        let mut t = data.len() as f64;
        for f in frames {
            for (i, &(b, quick)) in f.iter().enumerate() {
                let len = match (quick, i > 0 && f[i - 1].1, f.get(i + 1).map(|x| x.1)) {
                    // the rate changes at the sample point (75 %) of BRS and of the CRC delimiter
                    (false, _, Some(true)) => 0.75 * slow + 0.25 * fast,
                    (true, _, Some(false)) => 0.75 * fast + 0.25 * slow,
                    (true, ..) => fast,
                    _ => slow,
                };
                t += len;
                data.resize(t as usize, b as u8);
            }
        }
        data.resize((t + slow * 5.0) as usize, 1);
        let mut c = Capture::new(rate as u64, 8);
        c.push_raw(&data, 1);
        c
    }

    fn check_frame(f: &[Frame], id: u32, data: &[u8]) {
        assert_eq!(f[0].value(), Some(id as u64), "{f:?}");
        let got: Vec<u8> = f.iter().filter(|f| f.kind() == "data").map(|f| f.value().unwrap() as u8).collect();
        assert_eq!(got, data);
        assert_eq!(f.last().unwrap().text(Display::Hex), "ACK", "{f:?}");
        assert!(f.iter().all(|f| !f.error), "{f:?}");
    }

    #[test]
    fn frames() {
        let mut x = 7u32;
        let mut rnd = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        };
        for k in 0..600 {
            let fd = k % 2 == 1;
            let ext = k % 4 > 1;
            let id = if ext { rnd() & 0x1FFF_FFFF } else { rnd() & 0x7FF };
            let len = if fd { FD_LEN[k % 16] } else { k % 9 };
            // runs of equal bits often, for the stuffing
            let data: Vec<u8> = (0..len).map(|_| [0, 0xFF, 0x0F, 0xF8, rnd() as u8][rnd() as usize % 5]).collect();
            let cap = wave(&[encode(id, ext, &data, fd, None), encode(0x123, false, &[1, 2], false, None)], 24e6, [1.0, 0.997, 1.003][k % 3]);
            let out: Vec<Frame> = results(&Can { fd: true, ..Default::default() }, &cap).frames.into();
            let second = out.iter().rposition(|f| f.kind() == "identifier").unwrap();
            check_frame(&out[..second], id, &data);
            check_frame(&out[second..], 0x123, &[1, 2]);
        }
    }

    /// Check values of the published CRC catalogue: the CRC of "123456789", first value 0.
    #[test]
    fn known_crcs() {
        let bits: Vec<bool> = b"123456789".iter().flat_map(|b| (0..8).rev().map(move |i| b >> i & 1 == 1)).collect();
        assert_eq!(crc(&bits, 0x4599, 15, 0), 0x059E);
        assert_eq!(crc(&bits, 0x1685B, 17, 0), 0x04F03);
        assert_eq!(crc(&bits, 0x102899, 21, 0), 0x0ED841);
    }

    /// A flipped bit is always noticed.
    #[test]
    fn errors() {
        for fd in [false, true] {
            let good = encode(0x155, false, &[0x12, 0x34, 0x56], fd, None);
            for i in 1..good.len() - 13 {
                let cap = wave(&[encode(0x155, false, &[0x12, 0x34, 0x56], fd, Some(i))], 24e6, 1.0);
                let out: Vec<Frame> = results(&Can { fd: true, ..Default::default() }, &cap).frames.into();
                let complete = out.iter().any(|f| f.text(Display::Hex) == "ACK") && out.iter().all(|f| !f.error);
                assert!(!complete, "fd {fd} bit {i}: {out:?}");
            }
        }
    }
}
