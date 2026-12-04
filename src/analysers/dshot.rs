//! DShot (motor controllers).

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Dshot {
    pub ch: usize,
    pub rate: u32,
    /// Bidirectional DShot: inverted signal and check.
    pub bidirectional: bool,
}

impl Default for Dshot {
    fn default() -> Self {
        Self { ch: 0, rate: 600, bidirectional: false }
    }
}

const COMMANDS: &[(u64, &str)] = &[
    (0, "Motor stop"),
    (1, "Beep 1"),
    (2, "Beep 2"),
    (3, "Beep 3"),
    (4, "Beep 4"),
    (5, "Beep 5"),
    (6, "ESC information"),
    (7, "Spin direction 1"),
    (8, "Spin direction 2"),
    (9, "3D mode off"),
    (10, "3D mode on"),
    (11, "Settings request"),
    (12, "Save settings"),
    (20, "Spin direction normal"),
    (21, "Spin direction reversed"),
];

impl Decoder for Dshot {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.choice("Speed", &mut self.rate, &[(150, "DShot150"), (300, "DShot300"), (600, "DShot600"), (1200, "DShot1200")]);
        f.choice("Direction", &mut self.bidirectional, &[(false, "One way"), (true, "Bidirectional (inverted)")]);
        if self.bidirectional {
            f.note("The motor controller's answers are not decoded.");
        }
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.ch])?;
        let bit = s.bit(self.rate * 1000, 6.0)?;
        let active = !self.bidirectional;
        let mut pos = s.start();
        loop {
            let first = pulse(s, self.ch, pos, active)?;
            let mut bits = vec![first];
            // bits follow each other closely
            while bits.len() < 17 {
                let p = bits[bits.len() - 1];
                match pulse_until(s, self.ch, p.end, active, p.start + (bit * 1.5) as u64) {
                    Ok(Some(p)) => bits.push(p),
                    Ok(None) | Err(Stop::End) => break,
                    Err(e) => return Err(e),
                }
            }
            let last = bits[bits.len() - 1];
            pos = last.end;
            let long = bits.iter().any(|p| p.len() > bit);
            if bits.len() != 16 || long {
                // the answers in between are something else
                if !self.bidirectional && !long {
                    s.put(frame(self.ch, first.start, last.end, "error").text(format!("{} of 16 bits", bits.len())).error())?;
                }
                continue;
            }
            // a 1 is active for 3/4 of the bit, a 0 for 3/8
            let v: Vec<bool> = bits.iter().map(|p| p.len() > bit * 0.5625).collect();
            let (value, crc) = (from_msb(&v[..12]), from_msb(&v[12..]));
            let sum = (value ^ value >> 4 ^ value >> 8) & 15;
            let ok = crc == if self.bidirectional { !sum & 15 } else { sum };
            let throttle = value >> 1;
            let end = (last.start as f64 + bit) as u64;
            let mut text = match throttle {
                0..=47 => name_of(throttle, COMMANDS).map(|n| n.to_string()).unwrap_or(format!("Command {throttle}")),
                t => format!("Throttle {}", t - 47),
            };
            if value & 1 != 0 {
                text += ", telemetry";
            }
            s.put(frame(self.ch, first.start, bits[12].start, "value").value(throttle).text(text))?;
            s.put(frame(self.ch, bits[12].start, end, "crc").num(crc, 4).number().before("CRC ").check(ok))?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn values() {
        for (both, rate, sample) in [(false, 600, 24e6), (true, 300, 12e6)] {
            let mut w = Wave::new(sample, if both { 1 } else { 0 });
            w.us(50.0);
            let bit = 1000.0 / rate as f64;
            for (v, flip) in [(1046u64 << 1, 0u64), (0, 0), (48 << 1 | 1, 0), (2047 << 1, 1)] {
                let mut c = (v ^ v >> 4 ^ v >> 8) & 15;
                c = if both { !c & 15 } else { c } ^ flip;
                for b in msb(v << 4 | c, 16) {
                    let on = bit * if b { 0.75 } else { 0.375 };
                    w.pulses(0, &[(!both, on), (both, bit - on)]);
                }
                w.us(50.0);
            }
            let t = texts(&Dshot { rate, bidirectional: both, ..Default::default() }, &w);
            // DShot's usual example: value 1046 without telemetry has CRC 6
            assert_eq!(t[..2], ["Throttle 999", if both { "CRC 0x9" } else { "CRC 0x6" }]);
            assert_eq!((&*t[2], &*t[4], &*t[6]), ("Motor stop", "Throttle 1, telemetry", "Throttle 2000"));
            assert!(t[7].ends_with("(wrong)") && t.len() == 8);
        }
    }
}
