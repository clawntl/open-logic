//! JTAG: the state machine, and what is shifted through the registers.

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Jtag {
    pub tck: usize,
    pub tms: usize,
    pub tdi: Option<usize>,
    pub tdo: Option<usize>,
    pub assume_idle: bool,
}

impl Default for Jtag {
    fn default() -> Self {
        Self { tck: 0, tms: 1, tdi: Some(2), tdo: Some(3), assume_idle: true }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Unknown,
    Reset,
    Idle,
    /// Paths of the data register (false) and the instruction register (true).
    Select(bool),
    Capture(bool),
    Shift(bool),
    Exit1(bool),
    Pause(bool),
    Exit2(bool),
    Update(bool),
}

fn next(s: State, tms: bool) -> State {
    use State::*;
    match (s, tms) {
        (Unknown, _) => Unknown,
        (Reset, true) => Reset,
        (Reset | Idle | Update(_), false) => Idle,
        (Idle | Update(_), true) => Select(false),
        (Select(false), true) => Select(true),
        (Select(true), true) => Reset,
        (Select(r), false) => Capture(r),
        (Capture(r) | Shift(r) | Exit2(r), false) => Shift(r),
        (Capture(r) | Shift(r), true) => Exit1(r),
        (Exit1(r) | Pause(r), false) => Pause(r),
        (Pause(r), true) => Exit2(r),
        (Exit1(r) | Exit2(r), true) => Update(r),
    }
}

/// The first bit shifted is the lowest.
fn hex(bits: &[bool]) -> String {
    let digits: String = bits.chunks(4).rev().map(|c| format!("{:X}", from_lsb(c))).collect();
    format!("0x{digits}")
}

impl Decoder for Jtag {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("TCK", &mut self.tck);
        f.channel("TMS", &mut self.tms);
        f.optional("TDI", &mut self.tdi);
        f.optional("TDO", &mut self.tdo);
        f.choice("At the start", &mut self.assume_idle, &[(true, "Idle"), (false, "Unknown until a reset")]);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open_some(&[Some(self.tck), Some(self.tms), self.tdi, self.tdo])?;
        distinct(&[self.tck, self.tms])?;
        let mut state = if self.assume_idle { State::Idle } else { State::Unknown };
        let mut pos = s.start();
        let mut high = 0;
        let mut shifted: [Vec<bool>; 2] = Default::default();
        let mut from = 0;
        loop {
            let e = s.edge_to(self.tck, pos, true)?;
            pos = e;
            let tms = s.level_before(self.tms, e)?;
            if let State::Shift(_) = state {
                if shifted[0].is_empty() {
                    from = e;
                }
                // what nobody can use is not kept
                if shifted[0].len() < 100_000 {
                    for (bits, ch) in shifted.iter_mut().zip([self.tdi, self.tdo]) {
                        bits.push(match ch {
                            Some(ch) => s.level_before(ch, e)?,
                            None => false,
                        });
                    }
                }
            }
            high = if tms { high + 1 } else { 0 };
            let was = state;
            state = next(state, tms);
            if high >= 5 && state != State::Reset {
                state = State::Reset;
            }
            if state == State::Reset && was != State::Reset {
                s.put(frame(self.tms, e, e, "state").word("Reset"))?;
            }
            // a pause continues the same shift
            if let State::Update(ir) = state {
                let n = shifted[0].len();
                let kind = if ir { "instruction" } else { "data" };
                for (bits, ch) in shifted.iter().zip([self.tdi, self.tdo]) {
                    if let Some(ch) = ch.filter(|_| n > 0) {
                        s.put(frame(ch, from, e, kind).value(from_lsb(bits)).text(format!("{} {} ({n} bits)", if ir { "IR" } else { "DR" }, hex(bits))))?;
                    }
                }
            }
            if matches!(state, State::Update(_) | State::Reset) {
                shifted.iter_mut().for_each(|b| b.clear());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn registers() {
        let mut w = Wave::new(4e6, 0);
        w.us(5.0);
        let clock = |w: &mut Wave, tms: bool, tdi: bool, tdo: bool| {
            w.set(1, tms).set(2, tdi).set(3, tdo).us(0.5).set(0, true).us(0.5).set(0, false);
        };
        let tms = |w: &mut Wave, t: &[u8]| t.iter().for_each(|&t| clock(w, t == 1, false, false));
        tms(&mut w, &[1, 1, 1, 1, 1, 0]);
        let shift = |w: &mut Wave, v: u64, o: u64, n: u32, ir: bool| {
            tms(w, if ir { &[1, 1, 0, 0] } else { &[1, 0, 0] });
            for (i, (a, b)) in lsb(v, n).zip(lsb(o, n)).enumerate() {
                clock(w, i as u32 == n - 1, a, b);
            }
            tms(w, &[1, 0]);
        };
        shift(&mut w, 0xE, 0x1, 4, true);
        shift(&mut w, 0, 0x4BA0_0477, 32, false);
        let t = said(&Jtag { assume_idle: false, ..Default::default() }, &w);
        assert_eq!(t, "Reset, IR 0xE (4 bits), IR 0x1 (4 bits), DR 0x00000000 (32 bits), DR 0x4BA00477 (32 bits)");
    }
}
