//! I2S and related audio formats, and PCM/TDM with a frame pulse.

use super::common::*;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Format {
    I2s,
    Left,
    Right,
    /// Frame pulse, data from the next clock on.
    PcmShort,
    /// Frame pulse, data with it.
    PcmLong,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct I2s {
    pub clk: usize,
    pub ws: usize,
    pub data: usize,
    pub format: Format,
    pub bits: u32,
    pub slots: u32,
    pub rising: bool,
    pub msb_first: bool,
}

impl Default for I2s {
    fn default() -> Self {
        Self { clk: 0, ws: 1, data: 2, format: Format::I2s, bits: 16, slots: 2, rising: true, msb_first: true }
    }
}

impl I2s {
    fn pcm(&self) -> bool {
        matches!(self.format, Format::PcmShort | Format::PcmLong)
    }
    /// A word between two changes of the word select.
    fn word(&self, s: &mut Signal, bits: &[(u64, bool)], end: u64, ws: bool) -> R<()> {
        let (n, want) = (bits.len(), self.bits as usize);
        let Some(first) = bits.first() else { return Ok(()) };
        // I2S: the left one is low
        let left = ws != (self.format == Format::I2s);
        let name = if left { "Left " } else { "Right " };
        let kind = if left { "left" } else { "right" };
        if n < want {
            return s.put(frame(self.data, first.0, end, kind).text(format!("{name}{n} of {want} bits")).error());
        }
        let from = if self.format == Format::Right { n - want } else { 0 };
        let word: Vec<bool> = bits[from..from + want].iter().map(|b| b.1).collect();
        let end = bits.get(from + want).map(|b| b.0).unwrap_or(end);
        s.put(frame(self.data, bits[from].0, end, kind).num(bits_of(&word, self.msb_first), self.bits).signed().before(name))
    }
}

impl Decoder for I2s {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Clock (BCK)", &mut self.clk);
        f.channel("Word select / frame", &mut self.ws);
        f.channel("Data", &mut self.data);
        f.choice(
            "Format",
            &mut self.format,
            &[(Format::I2s, "I2S"), (Format::Left, "Left justified"), (Format::Right, "Right justified"), (Format::PcmShort, "PCM/TDM, short frame pulse"), (Format::PcmLong, "PCM/TDM, long frame pulse")],
        );
        f.number("Bits per sample", &mut self.bits, 8..=32, "");
        if self.pcm() || matches!(f, Fields::Tidy) {
            f.number("Slots per frame", &mut self.slots, 1..=32, "");
        }
        f.choice("Data is valid on", &mut self.rising, &[(true, "Rising edge"), (false, "Falling edge")]);
        f.choice("Bit order", &mut self.msb_first, &[(true, "MSB first"), (false, "LSB first")]);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.clk, self.ws, self.data])?;
        distinct(&[self.clk, self.ws, self.data])?;
        let mut pos = s.start();
        let mut before: Option<bool> = None;
        // None until the first word starts
        let mut bits: Option<Vec<(u64, bool)>> = None;
        let mut slot = 0;
        let mut start_next = false;
        loop {
            let e = s.edge_to(self.clk, pos, self.rising)?;
            let period = e - pos;
            pos = e;
            let ws = s.level_before(self.ws, e)?;
            let d = s.level_before(self.data, e)?;
            let was = before.replace(ws).unwrap_or(ws);
            if self.pcm() {
                let mut start = std::mem::take(&mut start_next);
                if ws && !was {
                    if self.format == Format::PcmShort {
                        start_next = true;
                    } else {
                        start = true;
                    }
                }
                if start {
                    if let Some(b) = bits.take().filter(|b| !b.is_empty()) {
                        s.put(frame(self.data, b[0].0, e, "slot").text(format!("{} of {} bits", b.len(), self.bits)).error())?;
                    }
                    (bits, slot) = (Some(Vec::new()), 0);
                }
                let Some(b) = &mut bits else { continue };
                b.push((e, d));
                if b.len() == self.bits as usize {
                    let word: Vec<bool> = b.iter().map(|b| b.1).collect();
                    s.put(frame(self.data, b[0].0, e + period.min(e - b[0].0), "slot").num(bits_of(&word, self.msb_first), self.bits).signed().before("Slot ").index(slot))?;
                    b.clear();
                    slot += 1;
                    if slot >= self.slots as usize {
                        bits = None;
                    }
                }
                continue;
            }
            if ws != was {
                // I2S: this clock still belongs to the word before
                let own = self.format == Format::I2s;
                if let Some(mut b) = bits.take() {
                    if own {
                        b.push((e, d));
                    }
                    let end = if own { e + period / 2 } else { e };
                    self.word(s, &b, end, was)?;
                }
                bits = Some(if own { Vec::new() } else { vec![(e, d)] });
            } else if let Some(b) = &mut bits {
                // a word select that stopped
                if b.len() < 4096 {
                    b.push((e, d));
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
    fn formats() {
        let samples = [0x1234u64, 0x8001, 0x7FFF, 0x0000];
        for (format, delay, extra) in [(Format::I2s, 1, 0), (Format::I2s, 1, 8), (Format::Left, 0, 8), (Format::Right, 0, 8)] {
            let mut w = Wave::new(12e6, 0);
            let left = format != Format::I2s;
            // word select and data per clock
            let mut ws = vec![!left; 5];
            let mut d = vec![false; 5 + delay];
            for (i, v) in samples.iter().enumerate() {
                let n = 16 + extra;
                ws.extend(std::iter::repeat_n(left == (i % 2 == 0), n));
                let pad = std::iter::repeat_n(false, extra);
                if format == Format::Right {
                    d.extend(pad.chain(msb(*v, 16)));
                } else {
                    d.extend(msb(*v, 16).chain(pad));
                }
            }
            ws.extend([left; 4]);
            d.extend([false; 4]);
            for (a, b) in ws.iter().zip(&d) {
                w.set(1, *a).set(2, *b).us(0.5).set(0, true).us(0.5).set(0, false);
            }
            let t = texts(&I2s { format, ..Default::default() }, &w);
            assert_eq!(t[..4], ["Left 0x1234", "Right 0x8001", "Left 0x7FFF", "Right 0x0000"]);
            let r = results(&I2s { format, ..Default::default() }, &w.capture());
            assert_eq!(r.frames[1].text(super::super::Display::Dec), "Right -32767");
        }
    }
    #[test]
    fn pcm() {
        for format in [Format::PcmShort, Format::PcmLong] {
            let mut w = Wave::new(12e6, 0);
            w.us(1.0).set(0, true).us(0.5).set(0, false).us(0.5);
            for v in [0x1234_5678u64, 0x9ABC_DEF0] {
                let lead = if format == Format::PcmShort { 1 } else { 0 };
                for (i, b) in std::iter::repeat_n(false, lead).chain(msb(v, 32)).enumerate() {
                    w.set(1, i == 0).set(2, b).us(0.5).set(0, true).us(0.5).set(0, false);
                }
            }
            w.us(5.0);
            assert_eq!(said(&I2s { format, ..Default::default() }, &w), "Slot 0: 0x1234, Slot 1: 0x5678, Slot 0: 0x9ABC, Slot 1: 0xDEF0");
        }
    }
}
