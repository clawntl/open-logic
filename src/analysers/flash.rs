//! SPI flash and EEPROM memories (25xx): one, two and four data lines, both clock edges (DTR),
//! continuous reads and QPI.

use super::common::*;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Make {
    /// Winbond and the many that are like it.
    Common,
    Macronix,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Flash {
    pub clk: usize,
    /// IO0.
    pub mosi: usize,
    /// IO1.
    pub miso: Option<usize>,
    pub io2: Option<usize>,
    pub io3: Option<usize>,
    pub cs: usize,
    /// Address bytes of commands that don't say.
    pub address_bytes: u32,
    pub make: Make,
    /// The memory is in QPI mode at the start of the capture.
    pub qpi: bool,
    /// Dummy clocks of fast reads, 0 when they are the usual ones.
    pub dummy: u32,
}

impl Default for Flash {
    fn default() -> Self {
        Self { clk: 3, mosi: 4, miso: Some(5), io2: None, io3: None, cs: 6, address_bytes: 3, make: Make::Common, qpi: false, dummy: 0 }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Then {
    Nothing,
    Read,
    Write,
}
use Then::*;

/// What follows a command.
#[derive(Clone, Copy)]
struct Command {
    code: u64,
    name: &'static str,
    /// 9: as set.
    address: u32,
    /// Lines of the address (and mode), and of the data.
    lines: (u32, u32),
    /// Mode bits, which say whether the next command is the same one, follow the address.
    mode: bool,
    /// Clocks.
    dummy: u32,
    dtr: bool,
    then: Then,
}

const fn c(code: u64, name: &'static str, address: u32, dummy: u32, then: Then) -> Command {
    Command { code, name, address, lines: (1, 1), mode: false, dummy, dtr: false, then }
}
/// On more lines.
const fn m(code: u64, name: &'static str, address: u32, lines: (u32, u32), mode: bool, dummy: u32, then: Then) -> Command {
    Command { code, name, address, lines, mode, dummy, dtr: false, then }
}
/// On both clock edges.
const fn d(code: u64, name: &'static str, address: u32, lines: u32, mode: bool, dummy: u32) -> Command {
    Command { code, name, address, lines: (lines, lines), mode, dummy, dtr: true, then: Read }
}

const COMMANDS: &[Command] = &[
    c(0x01, "Write status", 0, 0, Write),
    c(0x02, "Page program", 9, 0, Write),
    c(0x03, "Read", 9, 0, Read),
    c(0x04, "Write disable", 0, 0, Nothing),
    c(0x05, "Read status", 0, 0, Read),
    c(0x06, "Write enable", 0, 0, Nothing),
    c(0x0B, "Fast read", 9, 8, Read),
    c(0x0C, "Fast read (4-byte address)", 4, 8, Read),
    d(0x0D, "Fast read DTR", 9, 1, false, 6),
    c(0x11, "Write status 3", 0, 0, Write),
    c(0x12, "Page program (4-byte address)", 4, 0, Write),
    c(0x13, "Read (4-byte address)", 4, 0, Read),
    c(0x15, "Read status 3", 0, 0, Read),
    c(0x20, "Sector erase 4K", 9, 0, Nothing),
    c(0x21, "Sector erase 4K (4-byte address)", 4, 0, Nothing),
    c(0x31, "Write status 2", 0, 0, Write),
    m(0x32, "Quad page program", 9, (1, 4), false, 0, Write),
    m(0x34, "Quad page program (4-byte address)", 4, (1, 4), false, 0, Write),
    c(0x35, "Read status 2", 0, 0, Read),
    m(0x3B, "Dual output read", 9, (1, 2), false, 8, Read),
    m(0x3C, "Dual output read (4-byte address)", 4, (1, 2), false, 8, Read),
    c(0x42, "Program security register", 9, 0, Write),
    c(0x44, "Erase security register", 9, 0, Nothing),
    c(0x48, "Read security register", 9, 8, Read),
    c(0x4B, "Read unique ID", 0, 32, Read),
    c(0x50, "Write enable for status", 0, 0, Nothing),
    c(0x52, "Block erase 32K", 9, 0, Nothing),
    c(0x5A, "Read SFDP", 3, 8, Read),
    c(0x60, "Chip erase", 0, 0, Nothing),
    c(0x66, "Enable reset", 0, 0, Nothing),
    m(0x6B, "Quad output read", 9, (1, 4), false, 8, Read),
    m(0x6C, "Quad output read (4-byte address)", 4, (1, 4), false, 8, Read),
    c(0x75, "Suspend", 0, 0, Nothing),
    m(0x77, "Set burst with wrap", 0, (4, 4), false, 6, Write),
    c(0x7A, "Resume", 0, 0, Nothing),
    c(0x90, "Read manufacturer and device", 3, 0, Read),
    m(0x92, "Read manufacturer and device, dual", 3, (2, 2), true, 0, Read),
    m(0x94, "Read manufacturer and device, quad", 3, (4, 4), true, 4, Read),
    c(0x99, "Reset", 0, 0, Nothing),
    c(0x9F, "Read JEDEC ID", 0, 0, Read),
    c(0xAB, "Release power-down", 0, 24, Read),
    c(0xB7, "Enter 4-byte addresses", 0, 0, Nothing),
    c(0xB9, "Power down", 0, 0, Nothing),
    m(0xBB, "Dual I/O read", 9, (2, 2), true, 0, Read),
    m(0xBC, "Dual I/O read (4-byte address)", 4, (2, 2), true, 0, Read),
    d(0xBD, "Dual I/O read DTR", 9, 2, true, 4),
    c(0xC0, "Set read parameters", 0, 0, Write),
    c(0xC7, "Chip erase", 0, 0, Nothing),
    c(0xD8, "Block erase 64K", 9, 0, Nothing),
    c(0xDC, "Block erase 64K (4-byte address)", 4, 0, Nothing),
    m(0xE3, "Octal word quad I/O read", 9, (4, 4), true, 0, Read),
    m(0xE7, "Word quad I/O read", 9, (4, 4), true, 2, Read),
    c(0xE9, "Leave 4-byte addresses", 0, 0, Nothing),
    m(0xEB, "Quad I/O read", 9, (4, 4), true, 4, Read),
    m(0xEC, "Quad I/O read (4-byte address)", 4, (4, 4), true, 4, Read),
    d(0xED, "Quad I/O read DTR", 9, 4, true, 7),
];
/// Where Winbond and Macronix differ.
const COMMON: &[Command] = &[c(0x38, "Enter QPI", 0, 0, Nothing), c(0xFF, "Leave QPI", 0, 0, Nothing)];
const MACRONIX: &[Command] = &[c(0x35, "Enter QPI", 0, 0, Nothing), m(0x38, "Quad I/O page program", 9, (4, 4), false, 0, Write), c(0xF5, "Leave QPI", 0, 0, Nothing)];

/// Bits read from the lines.
struct Word {
    start: u64,
    end: u64,
    /// On IO0 to IO3 together; with one line, on MOSI and on MISO.
    v: u64,
    miso: u64,
    bits: u32,
}

/// The memory's signals, read clock by clock while it is selected.
struct Bus {
    clk: usize,
    cs: usize,
    io: [Option<usize>; 4],
    pos: u64,
    /// The next one must rise.
    rise: bool,
    /// Deselected at `pos`.
    over: bool,
    /// Last sample, and the time before it.
    last: u64,
    gap: u64,
}

impl Bus {
    /// Until selected.
    fn select(&mut self, s: &mut Signal) -> R<()> {
        if s.level(self.cs, self.pos)? {
            self.pos = s.next_edge(self.cs, self.pos)?;
        }
        (self.rise, self.over, self.gap) = (true, false, 0);
        Ok(())
    }
    /// Next clock edge that counts; none when deselected first.
    fn clock(&mut self, s: &mut Signal, both: bool) -> R<Option<u64>> {
        while !self.over {
            let t = s.next_any(&[self.clk, self.cs], self.pos)?;
            // when enable moves at the clock edge itself, the level just before it counts
            let (was, now) = (s.level_before(self.clk, t)?, s.level(self.clk, t)?);
            if was != now && (now || both && !self.rise) {
                (self.pos, self.over) = (t, s.level(self.cs, t)?);
                self.rise = !both;
                self.gap = if self.gap == 0 { 2 } else { t - self.last };
                self.last = t;
                return Ok(Some(t));
            }
            (self.pos, self.over) = (t, s.level(self.cs, t)?);
        }
        Ok(None)
    }
    /// Up to `bits` bits; fewer when deselected first.
    fn word(&mut self, s: &mut Signal, bits: u32, lines: u32, both: bool) -> R<Word> {
        let mut w = Word { start: self.pos, end: self.pos, v: 0, miso: 0, bits: 0 };
        while w.bits < bits {
            let Some(t) = self.clock(s, both)? else { break };
            if w.bits == 0 {
                w.start = t;
                self.gap = 2;
            }
            // with both edges the next bit comes soon after this one
            let at = if both { t.saturating_sub(1).max(s.start()) } else { t };
            let mut read = |ch: Option<usize>| -> R<u64> {
                match ch {
                    Some(ch) => Ok(s.level(ch, at)? as u64),
                    None => Ok(0),
                }
            };
            if lines == 1 {
                w.miso = w.miso << 1 | read(self.io[1])?;
                w.v = w.v << 1 | read(self.io[0])?;
            } else {
                for i in (0..lines as usize).rev() {
                    w.v = w.v << 1 | read(self.io[i])?;
                }
            }
            w.bits += lines;
            w.end = t;
        }
        if w.bits > 0 && w.bits >= bits {
            // the word ends with the clock pulse
            let limit = w.end + self.gap.max(2);
            w.end = match s.any_until(&[self.clk, self.cs], w.end, limit) {
                Ok(e) => e.unwrap_or(limit),
                Err(Stop::End) => s.end().min(limit),
                Err(e) => return Err(e),
            };
        }
        Ok(w)
    }
    /// Until deselected.
    fn rest(&mut self, s: &mut Signal) -> R<u64> {
        while !s.level(self.cs, self.pos)? {
            self.pos = s.next_edge(self.cs, self.pos)?;
        }
        Ok(self.pos)
    }
}

/// What the memory remembers between commands.
struct Memory {
    qpi: bool,
    four: bool,
    /// QPI dummy clocks, with the mode bits.
    parameters: u32,
    /// The command that goes on without being sent again.
    again: Option<Command>,
    reset: bool,
}

impl Flash {
    fn command(&self, code: u64) -> Option<Command> {
        let own = if self.make == Make::Macronix { MACRONIX } else { COMMON };
        own.iter().chain(COMMANDS).find(|c| c.code == code).copied()
    }
    /// A word cut short by the end of the selection.
    fn cut(&self, s: &mut Signal, w: &Word, of: u32, ch: usize) -> R<()> {
        if w.bits > 0 {
            let f = frame(ch, w.start, w.end.max(w.start + 1), "error").text(format!("{} of {of} bits", w.bits));
            s.put(f.error())?;
        }
        Ok(())
    }
    /// One selection, from its first clock to its end.
    fn transaction(&self, s: &mut Signal, bus: &mut Bus, mem: &mut Memory) -> R<()> {
        let wide = if mem.qpi { 4 } else { 1 };
        let has = |lines: u32| bus_has(&self.io(), lines);
        let cmd = match mem.again {
            Some(c) => c,
            None => {
                if !has(wide) {
                    return self.missing(s, bus, wide);
                }
                let w = bus.word(s, 8, wide, false)?;
                if w.bits < 8 {
                    return self.cut(s, &w, 8, self.mosi);
                }
                let f = frame(self.mosi, w.start, w.end, "command");
                let reset = std::mem::take(&mut mem.reset);
                match self.command(w.v) {
                    Some(mut c) => {
                        match c.code {
                            0xB7 => mem.four = true,
                            0xE9 => mem.four = false,
                            0x66 => mem.reset = true,
                            0x99 if reset => {
                                (mem.qpi, mem.four) = (false, false);
                            }
                            _ if c.name == "Enter QPI" => mem.qpi = true,
                            _ if c.name == "Leave QPI" => mem.qpi = false,
                            _ => {}
                        }
                        if wide == 4 {
                            c.lines = (4, 4);
                            if self.make == Make::Common && c.code == 0x0C {
                                (c.name, c.address) = ("Burst read with wrap", 9);
                            }
                            if c.then == Read && c.dummy > 0 && !c.dtr && matches!(c.code, 0x0B | 0x0C | 0xEB | 0xEC) {
                                let of_mode = if c.mode { 2 } else { 0 };
                                c.dummy = match self.make {
                                    Make::Common => mem.parameters.saturating_sub(of_mode),
                                    Make::Macronix => 4,
                                };
                            }
                        }
                        s.put(f.value(c.code).word(c.name))?;
                        c
                    }
                    None => {
                        s.put(f.num(w.v, 8).number().before("Command "))?;
                        let mut c = c(w.v, "", 0, 0, Nothing);
                        c.lines = (wide, wide);
                        c
                    }
                }
            }
        };
        let (a, data) = cmd.lines;
        let wanted = if cmd.address > 0 || cmd.mode { a } else { data };
        if !has(wanted) && (cmd.then != Nothing || cmd.address > 0) {
            mem.again = None;
            return self.missing(s, bus, wanted);
        }
        let bytes = if cmd.address != 9 {
            cmd.address
        } else if mem.four {
            4
        } else {
            self.address_bytes
        };
        if bytes > 0 {
            let w = bus.word(s, 8 * bytes, a, cmd.dtr)?;
            if w.bits < 8 * bytes {
                mem.again = None;
                return self.cut(s, &w, 8 * bytes, self.mosi);
            }
            let f = frame(self.mosi, w.start, w.end, "address").num(w.v, 8 * bytes).number().before("Address ");
            s.put(f)?;
        }
        if cmd.mode {
            let w = bus.word(s, 8, a, cmd.dtr)?;
            if w.bits < 8 {
                return self.cut(s, &w, 8, self.mosi);
            }
            let goes_on = cmd.then == Read
                && match self.make {
                    Make::Common => w.v >> 4 & 3 == 2,
                    Make::Macronix => w.v >> 4 == !w.v & 15,
                }
                && !matches!(cmd.code, 0x92 | 0x94);
            mem.again = goes_on.then_some(cmd);
            s.put(frame(self.mosi, w.start, w.end, "mode").num(w.v, 8).number().before("Mode ").after(if goes_on { " (same command next)" } else { "" }))?;
        }
        let fast = cmd.address > 0 && cmd.then == Read && cmd.dummy > 0 && !matches!(cmd.code, 0x5A | 0x48 | 0x92 | 0x94);
        let dummy = if fast && self.dummy > 0 { self.dummy } else { cmd.dummy };
        if dummy > 0 {
            let w = bus.word(s, dummy, 1, false)?;
            if w.bits > 0 {
                s.put(frame(self.mosi, w.start, w.end, "dummy").word("Dummy"))?;
            }
            if w.bits < dummy {
                return Ok(());
            }
        }
        if !has(data) {
            return self.missing(s, bus, data);
        }
        // read data may have turned the clock's edges round
        bus.rise = true;
        let mut first = true;
        loop {
            let w = bus.word(s, 8, data, cmd.dtr)?;
            let on_read = self.miso.unwrap_or(self.mosi);
            if w.bits < 8 {
                if !cmd.dtr {
                    let ch = if cmd.then == Read { on_read } else { self.mosi };
                    self.cut(s, &w, 8, ch)?;
                }
                return Ok(());
            }
            if std::mem::take(&mut first) && cmd.code == 0xC0 {
                mem.parameters = 2 + 2 * (w.v >> 4 & 3) as u32;
            }
            let f = |ch, v| frame(ch, w.start, w.end, "data").num(v, 8);
            if data == 1 {
                if cmd.then != Read {
                    s.put(f(self.mosi, w.v))?;
                }
                if let Some(ch) = self.miso.filter(|_| cmd.then != Write) {
                    s.put(f(ch, w.miso))?;
                }
            } else {
                s.put(f(if cmd.then == Read { on_read } else { self.mosi }, w.v))?;
            }
        }
    }
    fn io(&self) -> [Option<usize>; 4] {
        [Some(self.mosi), self.miso, self.io2, self.io3]
    }
    /// The rest of the selection needs lines that aren't connected.
    fn missing(&self, s: &mut Signal, bus: &mut Bus, lines: u32) -> R<()> {
        let start = bus.pos;
        let end = bus.rest(s)?;
        s.put(frame(self.mosi, start, end, "error").word(if lines == 4 { "Quad data: choose MISO, IO2 and IO3" } else { "Dual data: choose MISO" }).error())
    }
}

fn bus_has(io: &[Option<usize>; 4], lines: u32) -> bool {
    lines == 1 || io[..lines as usize].iter().all(|c| c.is_some())
}

impl Decoder for Flash {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Clock", &mut self.clk);
        f.channel("MOSI (IO0)", &mut self.mosi);
        f.optional("MISO (IO1)", &mut self.miso);
        f.optional("IO2 (WP)", &mut self.io2);
        f.optional("IO3 (HOLD)", &mut self.io3);
        f.channel("Enable (CS)", &mut self.cs);
        f.choice("Address", &mut self.address_bytes, &[(3, "3 bytes"), (1, "1 byte"), (2, "2 bytes"), (4, "4 bytes")]);
        f.choice("Make", &mut self.make, &[(Make::Common, "Winbond and similar"), (Make::Macronix, "Macronix")]);
        f.choice("At the start", &mut self.qpi, &[(false, "SPI"), (true, "QPI")]);
        f.number("Dummy clocks of fast reads", &mut self.dummy, 0..=32, "");
        f.note("0 dummy clocks: the usual number of each command. Quad transfers need IO2 and IO3.");
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open_some(&[Some(self.clk), Some(self.mosi), self.miso, self.io2, self.io3, Some(self.cs)])?;
        let mut bus = Bus { clk: self.clk, cs: self.cs, io: self.io(), pos: s.start(), rise: true, over: false, last: 0, gap: 0 };
        let mut mem = Memory { qpi: self.qpi, four: false, parameters: 2, again: None, reset: false };
        loop {
            bus.select(s)?;
            self.transaction(s, &mut bus, &mut mem)?;
            bus.rest(s)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn commands() {
        let mut w = Wave::new(8e6, 0b100_0000);
        w.us(5.0);
        for t in [&[(0x9Fu8, 0u8), (0, 0xEF), (0, 0x40)][..], &[(3, 0), (0x12, 0), (0x34, 0), (0x56, 0), (0, 0xAA)], &[(6, 0)], &[(2, 0), (0, 0), (1, 0), (0, 0), (0x77, 0)]] {
            w.set(6, false).us(1.0);
            for &(a, b) in t {
                for i in (0..8).rev() {
                    w.set(4, a >> i & 1 == 1).set(5, b >> i & 1 == 1).us(0.5).set(3, true).us(0.5).set(3, false);
                }
            }
            w.us(1.0).set(6, true).us(3.0);
        }
        assert_eq!(said(&Flash::default(), &w), "Read JEDEC ID, 0xEF, 0x40, Read, Address 0x123456, 0xAA, Write enable, Page program, Address 0x000100, 0x77");
    }

    /// The lines of a bus with everything connected.
    const IO: [usize; 4] = [4, 5, 0, 1];
    fn quad(make: Make) -> Flash {
        Flash { io2: Some(0), io3: Some(1), make, ..Default::default() }
    }
    struct Send(Wave);
    impl Send {
        fn new() -> Self {
            let mut w = Wave::new(8e6, 0b100_0000);
            w.us(5.0);
            Self(w)
        }
        fn begin(&mut self) -> &mut Self {
            self.0.set(6, false).us(1.0);
            self
        }
        fn end(&mut self) -> &mut Self {
            self.0.us(1.0).set(6, true).us(3.0);
            self
        }
        fn put(&mut self, lines: u32, bytes: &[u8]) -> &mut Self {
            for &b in bytes {
                for k in (0..8 / lines).rev() {
                    for l in 0..lines {
                        self.0.set(IO[l as usize], b >> (k * lines + l) & 1 == 1);
                    }
                    self.0.us(0.5).set(3, true).us(0.5).set(3, false);
                }
            }
            self
        }
        /// On both edges.
        fn both(&mut self, lines: u32, bytes: &[u8], ch: usize) -> &mut Self {
            let mut high = false;
            for &b in bytes {
                for k in (0..8 / lines).rev() {
                    for l in 0..lines {
                        let c = if lines == 1 { ch } else { IO[l as usize] };
                        self.0.set(c, b >> (k * lines + l) & 1 == 1);
                    }
                    high = !high;
                    self.0.us(0.5).set(3, high);
                }
            }
            self.0.us(0.125);
            self
        }
        fn dummy(&mut self, n: u32) -> &mut Self {
            for _ in 0..n {
                self.0.us(0.5).set(3, true).us(0.5).set(3, false);
            }
            self
        }
    }

    #[test]
    fn dual_and_quad() {
        let mut t = Send::new();
        t.begin().put(1, &[0x3B, 0x12, 0x34, 0x56]).dummy(8).put(2, &[0xA5, 0x3C]).end();
        t.begin().put(1, &[0xBB]).put(2, &[0x12, 0x34, 0x56, 0x00, 0x5A, 0xC3]).end();
        t.begin().put(1, &[0x6B, 0x12, 0x34, 0x56]).dummy(8).put(4, &[0x9E, 0x17]).end();
        t.begin().put(1, &[0x32, 0, 1, 0]).put(4, &[0xDE, 0xAD]).end();
        // continuous read: the second and third have no command
        t.begin().put(1, &[0xEB]).put(4, &[0x00, 0x10, 0x00, 0x20]).dummy(4).put(4, &[0x81]).end();
        t.begin().put(4, &[0x00, 0x20, 0x00, 0x20]).dummy(4).put(4, &[0x82]).end();
        t.begin().put(4, &[0x00, 0x30, 0x00, 0xFF]).dummy(4).put(4, &[0x83]).end();
        t.begin().put(1, &[0xB7]).end();
        t.begin().put(1, &[0xE7]).put(4, &[0x01, 0x02, 0x03, 0x04, 0x00]).dummy(2).put(4, &[0x99]).end();
        assert_eq!(
            said(&quad(Make::Common), &t.0),
            "Dual output read, Address 0x123456, Dummy, 0xA5, 0x3C, Dual I/O read, Address 0x123456, Mode 0x00, 0x5A, 0xC3, \
             Quad output read, Address 0x123456, Dummy, 0x9E, 0x17, Quad page program, Address 0x000100, 0xDE, 0xAD, \
             Quad I/O read, Address 0x001000, Mode 0x20 (same command next), Dummy, 0x81, \
             Address 0x002000, Mode 0x20 (same command next), Dummy, 0x82, Address 0x003000, Mode 0xFF, Dummy, 0x83, \
             Enter 4-byte addresses, Word quad I/O read, Address 0x01020304, Mode 0x00, Dummy, 0x99"
        );
        let alone = said(&Flash::default(), &t.0);
        assert!(alone.contains("Quad output read, Address 0x123456, Dummy, !Quad data: choose MISO, IO2 and IO3, Quad page program, Address 0x000100, !Quad"), "{alone}");
    }

    #[test]
    fn qpi() {
        let mut t = Send::new();
        t.begin().put(1, &[0x38]).end();
        t.begin().put(4, &[0x9F, 0xEF, 0x60]).end();
        t.begin().put(4, &[0x0B, 0, 1, 2]).dummy(2).put(4, &[0x55]).end();
        t.begin().put(4, &[0xC0, 0x20]).end();
        t.begin().put(4, &[0xEB, 0, 1, 2, 0]).dummy(4).put(4, &[0x56]).end();
        t.begin().put(4, &[0xFF]).end();
        t.begin().put(1, &[0x06]).end();
        assert_eq!(
            said(&quad(Make::Common), &t.0),
            "Enter QPI, Read JEDEC ID, 0xEF, 0x60, Fast read, Address 0x000102, Dummy, 0x55, Set read parameters, 0x20, \
             Quad I/O read, Address 0x000102, Mode 0x00, Dummy, 0x56, Leave QPI, Write enable"
        );
        let mut t = Send::new();
        t.begin().put(1, &[0x38]).put(4, &[0, 0, 1, 0x77]).end();
        t.begin().put(1, &[0x35]).end();
        t.begin().put(4, &[0xEB, 0, 1, 2, 0xA5]).dummy(4).put(4, &[0x56]).end();
        t.begin().put(4, &[0, 1, 3, 0x00]).dummy(4).put(4, &[0x57]).end();
        t.begin().put(4, &[0xF5]).end();
        assert_eq!(
            said(&quad(Make::Macronix), &t.0),
            "Quad I/O page program, Address 0x000001, 0x77, Enter QPI, Quad I/O read, Address 0x000102, Mode 0xA5 (same command next), Dummy, 0x56, \
             Address 0x000103, Mode 0x00, Dummy, 0x57, Leave QPI"
        );
    }

    #[test]
    fn both_edges() {
        let mut t = Send::new();
        t.begin().put(1, &[0x0D]).both(1, &[0x12, 0x34, 0x56], 4).dummy(6).both(1, &[0xA7, 0x31], 5).end();
        t.begin().put(1, &[0xBD]).both(2, &[0x12, 0x34, 0x56, 0], 4).dummy(4).both(2, &[0xA7, 0x31], 4).end();
        t.begin().put(1, &[0xED]).both(4, &[0x12, 0x34, 0x56, 0], 4).dummy(7).both(4, &[0xA7, 0x31], 4).end();
        assert_eq!(
            said(&quad(Make::Common), &t.0),
            "Fast read DTR, Address 0x123456, Dummy, 0xA7, 0x31, Dual I/O read DTR, Address 0x123456, Mode 0x00, Dummy, 0xA7, 0x31, \
             Quad I/O read DTR, Address 0x123456, Mode 0x00, Dummy, 0xA7, 0x31"
        );
    }
}
