//! SWD (Arm serial wire debug).

use super::common::*;
use std::collections::VecDeque;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Swd {
    pub clk: usize,
    pub io: usize,
    /// Clocks for the line to change direction.
    pub turn: u32,
}

impl Default for Swd {
    fn default() -> Self {
        Self { clk: 0, io: 1, turn: 1 }
    }
}

/// Bits, with a look ahead.
struct Bits {
    clk: usize,
    io: usize,
    pos: u64,
    queue: VecDeque<(u64, bool)>,
}

impl Bits {
    /// The bit `i` places ahead.
    fn peek(&mut self, s: &mut Signal, i: usize) -> R<(u64, bool)> {
        while self.queue.len() <= i {
            self.pos = s.edge_to(self.clk, self.pos, true)?;
            let b = s.level_before(self.io, self.pos)?;
            self.queue.push_back((self.pos, b));
        }
        Ok(self.queue[i])
    }
    fn next(&mut self, s: &mut Signal) -> R<(u64, bool)> {
        self.peek(s, 0)?;
        Ok(self.queue.pop_front().unwrap_or_default())
    }
    /// `n` bits, the lowest first: start, end, value. The end is about where the next bit is.
    fn take(&mut self, s: &mut Signal, n: u32) -> R<(u64, u64, u64)> {
        let (mut start, mut last, mut before, mut v) = (0, 0, 0, 0);
        for i in 0..n {
            let (t, b) = self.next(s)?;
            if i == 0 {
                start = t;
            }
            (before, last) = (last, t);
            v |= (b as u64) << i;
        }
        Ok((start, last + if n > 1 { last - before } else { 1 }, v))
    }
}

fn register(ap: bool, read: bool, a: u64) -> String {
    let dp = match (a, read) {
        (0, true) => "DPIDR",
        (0, false) => "ABORT",
        (4, _) => "CTRL/STAT",
        (8, true) => "RESEND",
        (8, false) => "SELECT",
        (_, true) => "RDBUFF",
        _ => "TARGETSEL",
    };
    let r = if read { "Read" } else { "Write" };
    if ap { format!("{r} AP 0x{a:X}") } else { format!("{r} DP {dp}") }
}

impl Decoder for Swd {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("SWCLK", &mut self.clk);
        f.channel("SWDIO", &mut self.io);
        f.number("Turnaround", &mut self.turn, 1..=4, " clocks");
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.clk, self.io])?;
        distinct(&[self.clk, self.io])?;
        let mut b = Bits { clk: self.clk, io: self.io, pos: s.start(), queue: VecDeque::new() };
        let f = |(a, b): (u64, u64), kind| frame(self.io, a, b, kind);
        // nothing made sense since
        let mut lost = false;
        loop {
            let (start, first) = b.peek(s, 0)?;
            if !first {
                b.next(s)?;
                continue;
            }
            // start, APnDP, RnW, A2, A3, parity, stop, park
            let mut v = 0;
            for i in 0..8 {
                v |= (b.peek(s, i)?.1 as u64) << i;
            }
            let parity = (v >> 1 & 15).count_ones() as u64 & 1;
            if v & 0xC0 != 0x80 || v >> 5 & 1 != parity {
                let mut n = 0;
                let mut end = start;
                while let (t, true) = b.peek(s, 0)? {
                    b.next(s)?;
                    n += 1;
                    end = t;
                }
                if n >= 50 {
                    s.put(f((start, end), "reset").word("Line reset"))?;
                    lost = false;
                    // JTAG to SWD
                    let mut v = 0;
                    let mut last = end;
                    for i in 0..16 {
                        let (t, x) = b.peek(s, i)?;
                        v |= (x as u64) << i;
                        last = t;
                    }
                    if v == 0xE79E {
                        let (a, _, _) = b.take(s, 16)?;
                        s.put(f((a, last), "switch").word("JTAG to SWD"))?;
                    }
                } else if !lost {
                    s.put(f((start, end.max(start + 1)), "error").word("Not a request").error())?;
                    lost = true;
                }
                continue;
            }
            lost = false;
            let (a, e, _) = b.take(s, 8)?;
            let (ap, read) = (v & 2 != 0, v & 4 != 0);
            s.put(f((a, e), "request").value(v).text(register(ap, read, (v >> 3 & 3) << 2)))?;
            for _ in 0..self.turn {
                b.next(s)?;
            }
            let (a, e, ack) = b.take(s, 3)?;
            let (name, bad) = match ack {
                1 => ("OK", false),
                2 => ("WAIT", true),
                4 => ("FAULT", true),
                7 => ("No answer", true),
                _ => ("Invalid acknowledge", true),
            };
            s.put(f((a, e), "ack").value(ack).word(name).bad(bad))?;
            let turn = |b: &mut Bits, s: &mut Signal| -> R<()> {
                for _ in 0..self.turn {
                    b.next(s)?;
                }
                Ok(())
            };
            if ack != 1 {
                turn(&mut b, s)?;
                continue;
            }
            if !read {
                turn(&mut b, s)?;
            }
            let (a, e, v) = b.take(s, 32)?;
            let (pa, pe, p) = b.take(s, 1)?;
            let ok = v.count_ones() as u64 & 1 == p;
            s.put(f((a, e), "data").num(v, 32).number().after(if ok { "" } else { " (parity wrong)" }).bad(!ok))?;
            let _ = (pa, pe);
            if read {
                turn(&mut b, s)?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn transfers() {
        let mut w = Wave::new(8e6, 2);
        w.us(5.0);
        let mut send = |b: &mut dyn Iterator<Item = bool>| {
            for b in b {
                w.set(1, b).us(0.25).set(0, true).us(0.25).set(0, false);
            }
        };
        send(&mut std::iter::repeat_n(true, 56));
        send(&mut lsb(0xE79E, 16));
        send(&mut std::iter::repeat_n(true, 56));
        send(&mut lsb(0, 8));
        // read DPIDR (request 0xA5)
        let word = 0x2BA0_1477u64;
        send(&mut lsb(0xA5, 8).chain([true]).chain(lsb(1, 3)).chain(lsb(word, 32)).chain([word.count_ones() % 2 == 1]).chain([true]));
        // write SELECT 0xF0 (request 0xB1), wrong parity
        send(&mut lsb(0xB1, 8).chain([true]).chain(lsb(1, 3)).chain([true]).chain(lsb(0xF0, 32)).chain([true]));
        // read AP 0xC: wait
        send(&mut lsb(0x9F, 8).chain([true]).chain(lsb(2, 3)).chain([true]));
        send(&mut lsb(0, 80));
        assert_eq!(
            said(&Swd::default(), &w),
            "Line reset, JTAG to SWD, Line reset, Read DP DPIDR, OK, 0x2BA01477, Write DP SELECT, OK, !0x000000F0 (parity wrong), Read AP 0xC, !WAIT"
        );
    }
}
