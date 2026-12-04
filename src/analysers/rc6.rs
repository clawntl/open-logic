//! RC-6 infrared remote controls.

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Rc6 {
    pub ch: usize,
    pub low: bool,
}

impl Default for Rc6 {
    fn default() -> Self {
        Self { ch: 0, low: true }
    }
}

impl Decoder for Rc6 {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.choice("Pulses are", &mut self.low, super::nec::ACTIVE);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.ch])?;
        s.resolve(444.4, 8.0)?;
        let half = s.us(444.4);
        let mut pos = s.start();
        loop {
            let lead = pulse(s, self.ch, pos, !self.low)?;
            pos = lead.end;
            if !near(lead.len(), 6.0 * half, 0.15) {
                continue;
            }
            let Some(start) = s.edge_until(self.ch, lead.end, lead.end + (half * 3.0) as u64)? else { continue };
            if !near((start - lead.end) as f64, 2.0 * half, 0.3) {
                continue;
            }
            let (mut h, end) = super::halves::read(s, self.ch, start, half, 3, !self.low)?;
            pos = end;
            if h.len() % 2 == 1 {
                h.push((false, end));
            }
            let bit = |i: usize| -> Option<bool> {
                let (a, b) = (h.get(i)?.0, h.get(i + 1)?.0);
                (a != b).then_some(a)
            };
            // start bit (1), mode, the toggle bit of twice the length, then address and command
            let mode = (0..3).try_fold(0u64, |v, i| Some(v << 1 | bit(2 + 2 * i)? as u64));
            let toggle = bit(9).filter(|_| h.len() > 12 && h[8].0 == h[9].0 && h[10].0 == h[11].0);
            let bits: Option<Vec<bool>> = (6..h.len() / 2).map(|i| bit(2 * i)).collect();
            let (Some(mode), Some(toggle), Some(bits), Some(true)) = (mode, toggle, bits, bit(0)) else {
                s.put(frame(self.ch, lead.start, end, "error").word("Not a code").error())?;
                continue;
            };
            let at = |a: usize, b: usize, kind| frame(self.ch, h[2 * a].1, h.get(2 * b).map(|x| x.1).unwrap_or((h[h.len() - 1].1 as f64 + half) as u64), kind);
            s.put(frame(self.ch, lead.start, start, "leader").word("Leader"))?;
            s.put(at(1, 4, "mode").num(mode, 3).number().before("Mode "))?;
            s.put(at(4, 6, "toggle").value(toggle as u64).word(if toggle { "Toggle 1" } else { "Toggle 0" }))?;
            let n = bits.len();
            if mode == 0 && n == 16 {
                s.put(at(6, 14, "address").num(from_msb(&bits[..8]), 8).number().before("Address "))?;
                s.put(at(14, 22, "command").num(from_msb(&bits[8..]), 8).number().before("Command "))?;
            } else if n > 0 && n <= 64 && mode != 0 {
                s.put(at(6, 6 + n, "data").num(from_msb(&bits), n as u32).number())?;
            } else {
                s.put(at(6, 6 + n, "error").text(format!("{n} bits: wrong length")).error())?;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn codes() {
        let mut w = Wave::new(1e6, 1);
        w.us(5000.0);
        let t = 444.4;
        for (mode, toggle, v, n) in [(0u64, true, 0x040Cu64, 16), (0, false, 0xFF00, 16), (6, true, 0x800F_0416, 32)] {
            w.pulses(0, &[(false, 6.0 * t), (true, 2.0 * t)]);
            for b in std::iter::once(true).chain(msb(mode, 3)) {
                w.pulses(0, &[(!b, t), (b, t)]);
            }
            w.pulses(0, &[(!toggle, 2.0 * t), (toggle, 2.0 * t)]);
            for b in msb(v, n) {
                w.pulses(0, &[(!b, t), (b, t)]);
            }
            w.set(0, true).us(80_000.0);
        }
        assert_eq!(
            said(&Rc6::default(), &w),
            "Leader, Mode 0x0, Toggle 1, Address 0x04, Command 0x0C, Leader, Mode 0x0, Toggle 0, Address 0xFF, Command 0x00, Leader, Mode 0x6, Toggle 1, 0x800F0416"
        );
    }
}
