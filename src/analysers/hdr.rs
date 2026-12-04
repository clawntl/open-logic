//! I3C's HDR modes: DDR (both clock edges) and the ternary ones, TSP and TSL.

use super::common::*;

/// The two lines, and the patterns that end a message in any HDR mode.
struct Lines {
    scl: usize,
    sda: usize,
    pos: u64,
    /// Times SDA fell since SCL last moved, while SCL is low.
    falls: u32,
}

#[derive(Clone, Copy, PartialEq)]
enum Change {
    Scl,
    Sda,
    Both,
    /// SDA fell twice and rose with SCL low, then SCL rose.
    Restart,
    /// SDA fell four times with SCL low.
    Exit,
}

impl Lines {
    /// Next change. Edges up to `together` samples apart are one.
    fn next(&mut self, s: &mut Signal, together: u64) -> R<(u64, Change)> {
        let t = s.next_any(&[self.scl, self.sda], self.pos)?;
        let moved = |s: &mut Signal, ch| -> R<bool> { Ok(s.level_before(ch, t)? != s.level(ch, t)?) };
        let (mut scl, mut sda) = (moved(s, self.scl)?, moved(s, self.sda)?);
        self.pos = t;
        if together > 0 && scl != sda {
            let other = if scl { self.sda } else { self.scl };
            let limit = t + together;
            // the edge at the end of the capture is one by itself
            let e = match s.edge_until(other, t, limit) {
                Err(Stop::End) => None,
                r => r?,
            };
            if let Some(e) = e {
                (self.pos, scl, sda) = (e, true, true);
            }
        }
        let (level, data) = (s.level(self.scl, self.pos)?, s.level(self.sda, self.pos)?);
        if scl {
            let falls = std::mem::take(&mut self.falls);
            if level && data && !sda && falls >= 2 {
                return Ok((t, Change::Restart));
            }
            return Ok((t, if sda { Change::Both } else { Change::Scl }));
        }
        if !level && !data {
            self.falls += 1;
            if self.falls == 4 {
                return Ok((t, Change::Exit));
            }
        }
        Ok((t, Change::Sda))
    }
    /// Reports a restart or exit: true when it was the exit.
    fn mark(&self, s: &mut Signal, t: u64, c: Change) -> R<bool> {
        let exit = c == Change::Exit;
        s.put(frame(self.sda, t, t, if exit { "stop" } else { "start" }).word(if exit { "HDR exit" } else { "HDR restart" }))?;
        Ok(exit)
    }
    fn command(&self, s: &mut Signal, v: u64, start: u64, end: u64, ok: bool) -> R<()> {
        let way = if v >> 15 & 1 == 1 { ("Read", "from") } else { ("Write", "to") };
        let text = format!("{} command 0x{:02X} {} 0x{:02X}{}", way.0, v >> 8 & 0x7F, way.1, v >> 1 & 0x7F, if ok { "" } else { " (parity wrong)" });
        s.put(frame(self.sda, start, end, "command").value(v).text(text).bad(!ok))
    }
    fn data(&self, s: &mut Signal, v: u64, start: u64, end: u64, ok: bool) -> R<()> {
        s.put(frame(self.sda, start, end, "data").num(v, 16).after(if ok { "" } else { " (parity wrong)" }).bad(!ok))
    }
    fn error(&self, s: &mut Signal, start: u64, end: u64, text: String) -> R<()> {
        s.put(frame(self.sda, start, end, "error").text(text).error())
    }

    /// Both clock edges: 2 bits of preamble, 16 of data, 2 of parity.
    fn ddr(&mut self, s: &mut Signal) -> R<()> {
        loop {
            // a message: it begins at a rising edge, ends with its CRC
            let mut bits: Vec<(u64, bool)> = Vec::new();
            let mut words: Vec<bool> = Vec::new();
            let (mut count, mut over) = (0, false);
            loop {
                let (t, c) = self.next(s, 0)?;
                if matches!(c, Change::Restart | Change::Exit) {
                    // the clock falls once on the way to the pattern
                    if !over && bits.len() > 1 {
                        self.error(s, bits[0].0, t, format!("{} of 20 bits", bits.len()))?;
                    }
                    if self.mark(s, t, c)? {
                        return Ok(());
                    }
                    break;
                }
                if c == Change::Sda || over || bits.is_empty() && !s.level(self.scl, t)? {
                    continue;
                }
                // SDA changes soon after the edge
                let v = s.level_before(self.sda, t)?;
                bits.push((t, v));
                let n = bits.len();
                let start = bits[0].0;
                let end = t + bits.get(n.wrapping_sub(2)).map_or(1, |b| t - b.0);
                let value = |a: usize, k: usize| bits[a..a + k].iter().fold(0u64, |v, b| v << 1 | b.1 as u64);
                let preamble = if n >= 2 { value(0, 2) } else { 4 };
                if n == 2 {
                    match (count, preamble) {
                        (0, 1) | (1, 2) => {}
                        (1, 3) => {
                            s.put(frame(self.sda, start, end, "ack").word("NACK"))?;
                            over = true;
                        }
                        (c, 1 | 3) if c > 0 => {}
                        (c, 2) if c > 1 => {
                            s.put(frame(self.sda, start, end, "abort").word("Ended by the controller"))?;
                            over = true;
                        }
                        _ => {
                            self.error(s, start, end, format!("Preamble {preamble:02b}"))?;
                            over = true;
                        }
                    }
                } else if n == 11 && count > 0 && preamble == 1 {
                    let (token, sum) = (value(2, 4), value(6, 5));
                    let f = frame(self.sda, start, end, "crc").num(sum, 5).number().before("CRC ");
                    s.put(if token == 0b1100 { f.check(sum == crc(&words, 5, 5, 0x1F) as u64) } else { f.after(" (token wrong)").error() })?;
                    over = true;
                } else if n == 20 {
                    let v = value(2, 16);
                    words.extend(bits[2..18].iter().map(|b| b.1));
                    let ok = value(18, 2) == parity(v) ^ 1;
                    if count == 0 {
                        self.command(s, v, start, end, ok)?;
                    } else {
                        self.data(s, v, start, end, ok)?;
                    }
                    count += 1;
                    bits.clear();
                }
            }
        }
    }

    /// Ternary: a change of both lines is 0, of SCL 1, of SDA 2. Two of them are three bits; twelve
    /// are 16 bits and 2 of parity. TSL puts in a 1 after SCL rose, when the next isn't a 0.
    fn ternary(&mut self, s: &mut Signal, legacy: bool) -> R<()> {
        // up to 12.8 ns apart, or what a sample makes of it
        let together = (s.us(0.0128).ceil() as u64).max(1);
        // up to where SCL is low after the acknowledge bit of the command
        let mut rose = false;
        loop {
            let (t, c) = self.next(s, together)?;
            match c {
                Change::Exit => return self.mark(s, t, c).map(|_| ()),
                Change::Scl | Change::Both => break,
                _ => {}
            }
        }
        loop {
            // SCL's level after each symbol tells a rise
            let mut all: Vec<(u64, u8, bool)> = Vec::new();
            // whether a rise of SCL was before the next word; not known for the first one
            let mut at: Option<bool> = None;
            let (mut count, mut over) = (0, false);
            let (t, c) = loop {
                let (t, c) = self.next(s, together)?;
                let trit = match c {
                    Change::Both => 0,
                    Change::Scl => 1,
                    Change::Sda => 2,
                    _ => break (t, c),
                };
                if over {
                    continue;
                }
                all.push((t, trit, s.level(self.scl, self.pos)?));
                loop {
                    let found = match at {
                        Some(rose) => Some((0, word(&all, rose, legacy))),
                        None => {
                            // ways to begin, the likeliest first: each has to be judged before the next
                            let ways = [(0, rose), (0, !rose), (1, false), (1, true)].into_iter().filter(|w| w.0 == 0 || all[0].1 == 2);
                            let ways: Vec<_> = ways.map(|(a, r)| (a, word(&all[a..], r, legacy))).collect();
                            match ways.iter().find(|w| matches!(w.1, Word::More | Word::Is { ok: true, .. })) {
                                Some(&(a, w)) => Some((a, w)),
                                None => Some(ways[0]),
                            }
                        }
                    };
                    match found {
                        Some((a, Word::Is { v, ok, used })) => {
                            let last = a + used - 1;
                            let end = all[last].0 + if last > 0 { all[last].0 - all[last - 1].0 } else { 1 };
                            // without what TSL put in
                            let start = all[a].0;
                            if count == 0 {
                                self.command(s, v, start, end, ok)?;
                            } else {
                                self.data(s, v, start, end, ok)?;
                            }
                            count += 1;
                            at = Some(is_rise(&all, last));
                            all.drain(..=last);
                        }
                        Some((_, Word::End)) => {
                            over = true;
                            break;
                        }
                        _ => break,
                    }
                }
            };
            // a symbol that takes SCL low may come before the pattern
            if !over && all.iter().filter(|x| x.1 != 2).count() > 2 {
                self.error(s, all[0].0, t, "Incomplete word".into())?;
            }
            if self.mark(s, t, c)? {
                return Ok(());
            }
            // the rise of SCL that completes the restart
            rose = true;
        }
    }
}

/// SCL rose with this symbol.
fn is_rise(all: &[(u64, u8, bool)], i: usize) -> bool {
    all[i].1 != 2 && all[i].2
}

/// Parity of the odd bits and of the even ones.
fn parity(v: u64) -> u64 {
    let p = |mask: u64| (v & mask).count_ones() as u64 % 2;
    p(0xAAAA) << 1 | p(0x5555)
}

#[derive(Clone, Copy)]
enum Word {
    /// Not all of it yet.
    More,
    Is { v: u64, ok: bool, used: usize },
    /// The pattern that ends a message begins.
    End,
}
/// A word of ternary symbols; `rose` when the one before them was a rise of SCL.
fn word(all: &[(u64, u8, bool)], mut rose: bool, legacy: bool) -> Word {
    let (mut v, mut n, mut first) = (0u64, 0, 0);
    for (i, x) in all.iter().enumerate() {
        let put_in = legacy && rose && x.1 == 1;
        rose = is_rise(all, i);
        if put_in {
            continue;
        }
        if n % 2 == 0 {
            first = x.1;
        } else {
            if (first, x.1) == (2, 2) {
                return Word::End;
            }
            v = v << 3 | (3 * first + x.1) as u64;
        }
        n += 1;
        if n == 12 {
            return Word::Is { v: v >> 2, ok: v & 3 == parity(v >> 2), used: i + 1 };
        }
    }
    Word::More
}

/// What comes after the command that entered an HDR mode, up to the exit pattern. Says where that
/// was.
pub fn decode(s: &mut Signal, scl: usize, sda: usize, pos: u64, mode: u64) -> R<u64> {
    let mut l = Lines { scl, sda, pos, falls: 0 };
    match mode {
        0 => l.ddr(s)?,
        1 | 2 => l.ternary(s, mode == 2)?,
        _ => loop {
            let (t, c) = l.next(s, 0)?;
            if c == Change::Exit {
                s.put(frame(sda, pos, t, "hdr").num(mode, 3).number().before("HDR mode ").after(" (not decoded)"))?;
                l.mark(s, t, c)?;
                break;
            }
        },
    }
    Ok(l.pos)
}
