//! S/PDIF (and AES3): audio samples and their flags.

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Spdif {
    pub ch: usize,
    pub rate: u32,
}

impl Default for Spdif {
    fn default() -> Self {
        Self { ch: 0, rate: 48_000 }
    }
}

impl Decoder for Spdif {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.choice("Sample rate", &mut self.rate, &[(48_000, "48 kHz"), (44_100, "44.1 kHz"), (32_000, "32 kHz"), (96_000, "96 kHz")]);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.ch])?;
        // half a bit: two per bit, 64 bits per frame
        let unit = s.bit(self.rate * 128, 2.5)?;
        let mut pos = s.next_edge(self.ch, s.start())?;
        // the interval just read: start, end, units
        let step = |s: &mut Signal, pos: &mut u64| -> R<(u64, u64, u32)> {
            let a = *pos;
            *pos = s.next_edge(self.ch, a)?;
            Ok((a, *pos, ((*pos - a) as f64 / unit).round() as u32))
        };
        loop {
            let (start, _, n) = step(s, &mut pos)?;
            if n != 3 {
                continue;
            }
            let mut p = [0; 3];
            for x in &mut p {
                *x = step(s, &mut pos)?.2;
            }
            let (name, right) = match p {
                [1, 1, 3] => ("B", false),
                [3, 1, 1] => ("M", false),
                [2, 1, 2] => ("W", true),
                _ => {
                    pos = s.next_edge(self.ch, start)?;
                    continue;
                }
            };
            s.put(frame(self.ch, start, pos, "preamble").word(name))?;
            let from = pos;
            let mut bits: Vec<(bool, u64)> = Vec::new();
            while bits.len() < 28 {
                let (a, _, n) = step(s, &mut pos)?;
                let one = match n {
                    2 => false,
                    1 => step(s, &mut pos)?.2 == 1,
                    _ => {
                        pos = a;
                        break;
                    }
                };
                bits.push((one, pos));
            }
            if bits.len() < 28 {
                s.put(frame(self.ch, from, pos.max(from + 1), "error").text(format!("{} of 28 bits", bits.len())).error())?;
                continue;
            }
            let v: Vec<bool> = bits.iter().map(|b| b.0).collect();
            let sample = frame(self.ch, from, bits[23].1, if right { "right" } else { "left" }).num(from_lsb(&v[..24]), 24).signed();
            s.put(sample.before(if right { "Right " } else { "Left " }))?;
            let parity_ok = v.iter().filter(|b| **b).count() % 2 == 0;
            let t = format!("{}{}{}{}", if v[24] { "Invalid " } else { "Valid " }, if v[25] { "U1 " } else { "U0 " }, if v[26] { "C1" } else { "C0" }, if parity_ok { "" } else { " (parity wrong)" });
            s.put(frame(self.ch, bits[23].1, bits[27].1, "flags").value(from_lsb(&v[24..28])).text(t).bad(!parity_ok))?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn frames() {
        for (rate, sample) in [(48_000, 24e6), (44_100, 24e6), (96_000, 48e6)] {
            let mut w = Wave::new(sample, 0);
            w.us(20.0);
            let us = 1e6 / (rate as f64 * 128.0);
            let mut level = false;
            let mut put = |w: &mut Wave, n: f64| {
                level = !level;
                w.set(0, level).us(n * us);
            };
            for (p, v) in [([3.0, 1.0, 1.0, 3.0], 0x12_3456u64), ([3.0, 2.0, 1.0, 2.0], 0xFF_FFFF), ([3.0, 3.0, 1.0, 1.0], 0)] {
                p.iter().for_each(|&n| put(&mut w, n));
                let v = v | 1 << 26;
                let v = v | ((v.count_ones() as u64 & 1) << 27);
                for b in lsb(v, 28) {
                    if b {
                        put(&mut w, 1.0);
                        put(&mut w, 1.0);
                    } else {
                        put(&mut w, 2.0);
                    }
                }
            }
            put(&mut w, 3.0);
            put(&mut w, 3.0);
            assert_eq!(said(&Spdif { rate, ..Default::default() }, &w), "B, Left 0x123456, Valid U0 C1, W, Right 0xFFFFFF, Valid U0 C1, M, Left 0x000000, Valid U0 C1");
        }
    }
}
