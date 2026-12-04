//! USB, low and full speed, from D+ and D−.

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Usb {
    pub dp: usize,
    pub dm: usize,
    pub full: bool,
}

impl Default for Usb {
    fn default() -> Self {
        Self { dp: 0, dm: 1, full: true }
    }
}

const PIDS: [&str; 16] = ["Reserved", "OUT", "ACK", "DATA0", "PING", "SOF", "NYET", "DATA2", "SPLIT", "IN", "NAK", "DATA1", "PRE", "SETUP", "STALL", "MDATA"];

#[derive(Clone, Copy, PartialEq)]
enum Line {
    J,
    K,
    Se0,
    Se1,
}

struct Packet {
    /// Value, start and end of each bit after the sync, without stuff bits.
    bits: Vec<(bool, u64, u64)>,
    start: u64,
    end: u64,
    /// Ended by SE0, as it should be.
    complete: bool,
    stuff_bad: bool,
}

impl Packet {
    fn value(&self, a: usize, n: usize) -> u64 {
        (0..n).fold(0u64, |v, i| v | (self.bits[a + i].0 as u64) << i)
    }
    /// The identifier, length and CRC are right.
    fn good(&self) -> bool {
        if self.bits.len() < 8 || self.stuff_bad {
            return false;
        }
        let pid = self.value(0, 8);
        let values: Vec<bool> = self.bits[8..].iter().map(|b| b.0).collect();
        pid & 15 == !(pid >> 4) & 15
            && match pid & 15 {
                1 | 4 | 5 | 9 | 13 => values.len() == 16 && crc(&values, 5, 5, 0x1F) == 0b01100,
                3 | 7 | 11 | 15 => values.len() >= 16 && values.len() % 8 == 0 && crc(&values, 0x8005, 16, 0xFFFF) == 0x800D,
                _ => values.is_empty(),
            }
    }
}

impl Usb {
    fn line(&self, s: &mut Signal, t: u64) -> R<Line> {
        Ok(match (s.level(self.dp, t)?, s.level(self.dm, t)?) {
            (false, false) => Line::Se0,
            (true, true) => Line::Se1,
            (dp, _) if dp == self.full => Line::J,
            _ => Line::K,
        })
    }
    /// Next change after `t` to a state that lasts: the lines don't switch at the same sample.
    fn change(&self, s: &mut Signal, t: u64, from: Line, bit: f64) -> R<(u64, Line)> {
        let mut e = t;
        let mut left: Option<u64> = None;
        loop {
            e = s.next_any(&[self.dp, self.dm], e)?;
            let l = self.line(s, e)?;
            if l == from {
                left = None;
                continue;
            }
            let began = *left.get_or_insert(e);
            if matches!(l, Line::J | Line::K) {
                return Ok((began, l));
            }
            // SE0 or SE1: real when it stays
            let limit = e + (bit * 0.75).ceil() as u64;
            if s.any_until(&[self.dp, self.dm], e, limit)?.is_none_or(|n| n - e >= (bit * 0.75).max(2.0) as u64) {
                return Ok((began, l));
            }
        }
    }
    /// The line changes of a packet that starts at `start`, up to its end (SE0) or a quiet line.
    fn edges(&self, s: &mut Signal, start: u64, bit: f64) -> R<Vec<(u64, Line)>> {
        let mut edges = vec![(start, Line::K)];
        let (mut edge, mut now) = (start, Line::K);
        loop {
            let limit = edge + (bit * 12.0) as u64;
            if s.any_until(&[self.dp, self.dm], edge, limit)?.is_none() {
                return Ok(edges);
            }
            (edge, now) = self.change(s, edge, now, bit)?;
            edges.push((edge, now));
            if matches!(now, Line::Se0 | Line::Se1) || edges.len() > 12_000 {
                return Ok(edges);
            }
        }
    }
    /// Reads a packet. With two samples per bit an edge can be where either of two bits would put
    /// it, until the bit length and the phase are known well: a packet that doesn't pass its checks
    /// is read with others, and the reading that fits the edges best is taken. `rate` keeps the bit
    /// length that worked last.
    fn best(&self, edges: &[(u64, Line)], bit: f64, rate: &mut f64) -> Packet {
        let (first, _) = packet(edges, bit * *rate, 0.0, 0.0);
        if bit >= 8.0 || edges[edges.len() - 1].1 != Line::Se0 || first.good() {
            return first;
        }
        let mut found: Option<(f64, f64, Packet)> = None;
        let tries = [0.0, 1e-3, -1e-3, 2.5e-3, -2.5e-3].into_iter().flat_map(|k| [0.0, 0.25, -0.25, 0.4, -0.4].into_iter().flat_map(move |phase| [0.0, 0.03, 0.12].map(|gain| (k, phase, gain))));
        for (k, phase, gain) in tries {
                let (mut p, misfit) = packet(edges, bit * (1.0 + k), phase, gain);
                if !p.good() && p.bits.len() % 8 == 1 {
                    // a hub may make the last bit longer
                    p.bits.pop();
                }
                if p.good() && found.as_ref().is_none_or(|f| misfit < f.0) {
                    found = Some((misfit, 1.0 + k, p));
                }
            }
        match found {
            Some((_, k, p)) => {
                *rate = k;
                p
            }
            None => first,
        }
    }
    fn show(&self, s: &mut Signal, p: &Packet) -> R<()> {
        let whole = || frame(self.dp, p.start, p.end, "error");
        if p.bits.len() < 8 {
            return s.put(whole().text(format!("Not a packet ({} bits)", p.bits.len())).error());
        }
        let v = |a: usize, n: usize| p.value(a, n);
        let at = |a: usize, n: usize, kind| frame(self.dp, p.bits[a].1, p.bits[a + n - 1].2, kind);
        s.put(frame(self.dp, p.start, p.bits[0].1, "sync").word("Sync"))?;
        let pid = v(0, 8);
        let ok = pid & 15 == !(pid >> 4) & 15;
        s.put(at(0, 8, "pid").value(pid).text(format!("{}{}", PIDS[pid as usize & 15], if ok { "" } else { " (PID wrong)" })).bad(!ok))?;
        let rest = p.bits.len() - 8;
        let values: Vec<bool> = p.bits[8..].iter().map(|b| b.0).collect();
        if !ok {
        } else if matches!(pid & 15, 1 | 4 | 5 | 9 | 13) && rest == 16 {
            if pid & 15 == 5 {
                s.put(at(8, 11, "frame").num(v(8, 11), 11).number().before("Frame "))?;
            } else {
                s.put(at(8, 7, "address").num(v(8, 7), 7).number().before("Address "))?;
                s.put(at(15, 4, "endpoint").num(v(15, 4), 4).number().before("Endpoint "))?;
            }
            s.put(at(19, 5, "crc").num(v(19, 5), 5).number().before("CRC ").check(crc(&values, 5, 5, 0x1F) == 0b01100))?;
        } else if matches!(pid & 15, 3 | 7 | 11 | 15) && rest >= 16 && rest % 8 == 0 {
            for i in (8..rest - 8).step_by(8) {
                s.put(at(i, 8, "data").num(v(i, 8), 8))?;
            }
            let last = p.bits.len() - 16;
            s.put(at(last, 16, "crc").num(v(last, 16), 16).number().before("CRC ").check(crc(&values, 0x8005, 16, 0xFFFF) == 0x800D))?;
        } else if !(matches!(pid & 15, 2 | 6 | 10 | 12 | 14) && rest == 0) {
            s.put(at(8.min(p.bits.len() - 1), rest.max(1), "error").text(format!("{rest} bits: wrong length")).error())?;
        }
        if p.stuff_bad {
            s.put(whole().word("Stuff error").error())?;
        }
        if !p.complete && pid & 15 != 12 {
            s.put(frame(self.dp, p.end, p.end, "error").word("No end of packet").error())?;
        }
        Ok(())
    }
}

/// A packet from its line changes, and how badly they fit. An edge happened somewhere in the sample
/// before it was seen, so the clock follows an edge
/// that is further away than that, and the others by `gain`.
fn packet(edges: &[(u64, Line)], bit: f64, phase: f64, gain: f64) -> (Packet, f64) {
    let start = edges[0].0;
    let mut p = Packet { bits: Vec::new(), start, end: start, complete: false, stuff_bad: false };
    let mut t = start as f64 + phase;
    let (mut ones, mut synced, mut zeros, mut misfit) = (0, false, 0, 0.0);
    for &(e, to) in &edges[1..] {
        let mut n = ((e as f64 - t) / bit).round().max(1.0) as u32;
        if zeros == 0 && e as f64 - t < bit * 1.8 {
            n = 1;
        }
        // the first bit of the interval is the 0 that changed the line, the others are ones
        for i in 0..n.min(9) {
            let v = i > 0;
            let (a, b) = (t + i as f64 * bit, t + (i + 1) as f64 * bit);
            if !synced {
                // KJKJKJKK: zeros and a one
                zeros = if v { zeros } else { zeros + 1 };
                if v {
                    if zeros < 3 {
                        p.end = e;
                        return (p, misfit);
                    }
                    (synced, ones) = (true, 1);
                }
                continue;
            }
            if v {
                ones += 1;
                p.stuff_bad |= ones > 6;
                p.bits.push((v, a as u64, b as u64));
            } else {
                if ones != 6 {
                    p.bits.push((v, a as u64, b as u64));
                }
                ones = 0;
            }
        }
        t += n as f64 * bit;
        let off = e as f64 - t;
        let over = off - off.clamp(-0.5, 0.5);
        t += over + (off - over) * gain;
        misfit += over.abs();
        p.end = e;
        p.complete = to == Line::Se0;
    }
    (p, misfit)
}

impl Decoder for Usb {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("D+", &mut self.dp);
        f.channel("D−", &mut self.dm);
        f.choice("Speed", &mut self.full, &[(true, "Full (12 Mbit/s)"), (false, "Low (1.5 Mbit/s)")]);
        if self.full {
            f.note("Full speed needs at least 24 MS/s. Damaged packets are shown as they were read.");
        }
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.dp, self.dm])?;
        distinct(&[self.dp, self.dm])?;
        let bit = s.bit(if self.full { 12_000_000 } else { 1_500_000 }, 2.0)?;
        let mut pos = s.start();
        let mut now = self.line(s, pos)?;
        let mut rate = 1.0;
        loop {
            let (e, to) = self.change(s, pos, now, bit)?;
            let was = now;
            (pos, now) = (e, to);
            match (was, to) {
                (Line::J, Line::K) => {
                    let edges = self.edges(s, e, bit)?;
                    let p = self.best(&edges, bit, &mut rate);
                    self.show(s, &p)?;
                    pos = p.end;
                    now = self.line(s, pos)?;
                    if now == Line::K && pos == e {
                        continue;
                    }
                }
                (_, Line::Se0) => {
                    // the host resets with 10 ms of it; a device takes 2.5 µs
                    let (end, _) = self.change(s, e, to, bit)?;
                    if (end - e) as f64 >= s.us(2.5) {
                        s.put(frame(self.dp, e, end, "reset").word("Reset"))?;
                    }
                    pos = end;
                    now = self.line(s, pos)?;
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    fn send(w: &mut Wave, full: bool, rate: f64, bits: &[bool], skew: f64) {
        let us = 1e6 / rate;
        let mut j = true;
        let mut ones = 0;
        let mut put = |w: &mut Wave, v: bool| {
            if !v {
                j = !j;
            }
            w.set(0, j == full).us(skew).set(1, j != full).us(us - skew);
        };
        for &b in [false; 7].iter().chain(&[true]).chain(bits) {
            put(w, b);
            ones = if b { ones + 1 } else { 0 };
            if ones == 6 {
                put(w, false);
                ones = 0;
            }
        }
        w.set(0, false).set(1, false).us(2.0 * us).set(0, full).set(1, !full).us(us * 8.0);
    }

    /// Seen on every bus: SETUP to address 0 is 2D 00 10, the start of frame 1 A5 01 E8.
    #[test]
    fn known_crcs() {
        for packet in [0x1000u64, 0xE801] {
            let bits: Vec<bool> = lsb(packet, 16).collect();
            assert_eq!(crc(&bits, 5, 5, 0x1F), 0b01100);
        }
    }

    #[test]
    fn packets() {
        for (full, rate, sample, skew) in [(true, 12e6, 24e6, 0.0), (true, 12e6 * 1.0005, 24e6, 0.02), (true, 12e6 * 0.9995, 24e6, 0.0), (true, 12e6, 48e6, 0.01), (false, 1.5e6, 24e6, 0.1), (false, 1.5e6 * 1.015, 6e6, 0.0)] {
            let mut w = Wave::new(sample, if full { 1 } else { 2 });
            w.us(3.013);
            let pid = |p: u64| lsb(p | (!p & 15) << 4, 8).collect::<Vec<_>>();
            let mut p = pid(13);
            p.extend(lsb(0x15, 7).chain(lsb(0xE, 4)));
            let c = crc(&p[8..], 5, 5, 0x1F) ^ 0x1F;
            p.extend(msb(c as u64, 5));
            send(&mut w, full, rate, &p, skew);
            let mut p = pid(3);
            for b in [0xFFu64, 0xFF, 0x00, 0x7E, 0x12] {
                p.extend(lsb(b, 8));
            }
            let c = crc(&p[8..], 0x8005, 16, 0xFFFF) ^ 0xFFFF;
            p.extend(msb(c as u64, 16));
            send(&mut w, full, rate, &p, skew);
            send(&mut w, full, rate, &pid(2), skew);
            w.us(5.0);
            let t = said(&Usb { full, ..Default::default() }, &w);
            let crc16 = (c as u16).reverse_bits();
            assert_eq!(t, format!("Sync, SETUP, Address 0x15, Endpoint 0xE, CRC 0x1D, Sync, DATA0, 0xFF, 0xFF, 0x00, 0x7E, 0x12, CRC 0x{crc16:04X}, Sync, ACK"), "{full} {rate} {sample}");
        }
    }

    /// Two samples per bit, at every phase, with clocks as far off as USB allows and some jitter.
    #[test]
    fn two_samples_per_bit() {
        let mut r = Rng(0x1234_5678);
        let mut f = move || r.next() as f64 / u32::MAX as f64;
        for jitter in [0.0, 0.1, 0.2, 0.3, 0.4] {
            let (mut want, mut got) = (0, 0);
            for _ in 0..40 {
                let mut w = Wave::new(24e6, 1);
                w.us(3.0 + f());
                let rate = 12e6 * (1.0 + (f() - 0.5) * 0.005);
                let mut sent = vec![];
                for k in 0..12 {
                    let size = [0, 8, 64, 64, if k == 11 { 1023 } else { 33 }][(f() * 4.99) as usize];
                    let mut p: Vec<bool> = lsb(0xC3, 8).collect();
                    for _ in 0..size {
                        p.extend(lsb((f() * 256.0) as u64, 8));
                    }
                    let c = crc(&p[8..], 0x8005, 16, 0xFFFF) ^ 0xFFFF;
                    p.extend(msb(c as u64, 16));
                    sent.push(p);
                    sent.push(lsb(0xD2, 8).collect());
                    // SOF with its CRC
                    let mut p: Vec<bool> = lsb(0xA5, 8).chain(lsb((f() * 2048.0) as u64, 11)).collect();
                    let c = crc(&p[8..], 5, 5, 0x1F) ^ 0x1F;
                    p.extend(msb(c as u64, 5));
                    sent.push(p);
                }
                for p in &sent {
                    jittery(&mut w, 1e6 / rate, p, jitter / 24.0, &mut f);
                }
                w.us(5.0);
                let cap = w.capture();
                let shared = results(&Usb::default(), &cap);
                want += sent.len();
                let texts: Vec<String> = shared.frames.iter().map(|f| format!("{}{}", if f.error { "!" } else { "" }, f.text(super::super::Display::Hex))).collect();
                // packets one by one
                let parts: Vec<Vec<String>> = texts.split(|t| t == "Sync").skip(1).map(|p| p.to_vec()).collect();
                for (i, p) in sent.iter().enumerate() {
                    let mut expect = vec![];
                    match from_lsb(&p[..8]) {
                        0xC3 => {
                            expect.push("DATA0".to_string());
                            let n = p.len();
                            expect.extend(p[8..n - 16].chunks(8).map(|b| format!("0x{:02X}", from_lsb(b))));
                            expect.push(format!("CRC 0x{:04X}", from_lsb(&p[n - 16..])));
                        }
                        0xD2 => expect.push("ACK".into()),
                        _ => expect.extend(["SOF".into(), format!("Frame 0x{:03X}", from_lsb(&p[8..19])), format!("CRC 0x{:02X}", from_lsb(&p[19..]))]),
                    }
                    got += (parts.get(i) == Some(&expect)) as usize;
                }
            }
            assert!(got == want, "jitter {jitter}: {got} of {want}");
        }
    }
    fn jittery(w: &mut Wave, us: f64, bits: &[bool], jitter: f64, f: &mut impl FnMut() -> f64) {
        let mut line = vec![];
        let (mut j, mut ones) = (true, 0);
        for &b in [false; 7].iter().chain(&[true]).chain(bits) {
            j ^= !b;
            line.push(j);
            ones = if b { ones + 1 } else { 0 };
            if ones == 6 {
                j = !j;
                line.push(j);
                ones = 0;
            }
        }
        // each edge moves by up to `jitter`, without adding up
        let (mut late, skew) = (0.0, 0.003);
        for j in line {
            let next = (f() - 0.5) * 2.0 * jitter;
            w.set(0, j).us(skew).set(1, !j).us(us + next - late - skew);
            late = next;
        }
        w.set(0, false).set(1, false).us(2.0 * us - late).set(0, true).set(1, false).us(us * (4.0 + f() * 8.0));
    }
}
