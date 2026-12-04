//! RC-5 infrared remote controls (and RC-5X's extra commands).

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Rc5 {
    pub ch: usize,
    pub low: bool,
}

impl Default for Rc5 {
    fn default() -> Self {
        Self { ch: 0, low: true }
    }
}

impl Decoder for Rc5 {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.choice("Pulses are", &mut self.low, super::nec::ACTIVE);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.ch])?;
        s.resolve(889.0, 8.0)?;
        let half = s.us(889.0);
        let mut pos = s.start();
        loop {
            let start = s.edge_to(self.ch, pos, !self.low)?;
            let (read, end) = super::halves::read(s, self.ch, start, half, 2, !self.low)?;
            pos = end.max(start);
            // 1 is a space and a pulse: the first half of the first 1 can't be seen
            let first = (start as f64 - half).max(s.start() as f64) as u64;
            let mut h = vec![(false, first)];
            h.extend(read);
            if h.len() % 2 == 1 {
                h.push((false, end));
            }
            let good = h.chunks(2).all(|c| c[0].0 != c[1].0);
            if !good || h.len() != 28 {
                if h.len() > 6 {
                    s.put(frame(self.ch, start, end, "error").text(format!("Not a code ({} bits)", h.len() / 2)).error())?;
                }
                continue;
            }
            let bits: Vec<bool> = h.chunks(2).map(|c| c[1].0).collect();
            let at = |a: usize, b: usize, kind| frame(self.ch, h[2 * a].1, h.get(2 * b).map(|x| x.1).unwrap_or((h[27].1 as f64 + half) as u64), kind);
            s.put(at(0, 2, "start").word("Start"))?;
            s.put(at(2, 3, "toggle").value(bits[2] as u64).word(if bits[2] { "Toggle 1" } else { "Toggle 0" }))?;
            s.put(at(3, 8, "address").num(from_msb(&bits[3..8]), 5).number().before("Address "))?;
            // the second start bit is the inverse of the command's seventh bit
            let c = from_msb(&bits[8..14]) | (!bits[1] as u64) << 6;
            s.put(at(8, 14, "command").num(c, 7).number().before("Command "))?;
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
        for (toggle, a, c) in [(0u64, 5u64, 0x35u64), (1, 0x1F, 0x00), (1, 0, 0x41)] {
            let v = 1 << 13 | (!(c >> 6) & 1) << 12 | toggle << 11 | a << 6 | c & 63;
            for b in msb(v, 14) {
                w.pulses(0, &[(b, 889.0), (!b, 889.0)]);
            }
            w.set(0, true).us(80_000.0);
        }
        assert_eq!(
            said(&Rc5::default(), &w),
            "Start, Toggle 0, Address 0x05, Command 0x35, Start, Toggle 1, Address 0x1F, Command 0x00, Start, Toggle 1, Address 0x00, Command 0x41"
        );
    }
}
