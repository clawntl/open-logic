//! PPM (radio control): the channels one after the other, with a long gap between the frames.

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Ppm {
    pub ch: usize,
    pub high: bool,
}

impl Default for Ppm {
    fn default() -> Self {
        Self { ch: 0, high: true }
    }
}

impl Decoder for Ppm {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.choice("Pulses are", &mut self.high, &[(true, "High"), (false, "Low")]);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.ch])?;
        s.resolve(10.0, 2.0)?;
        let sync = s.us(2700.0);
        let mut a = s.edge_to(self.ch, s.start(), self.high)?;
        // known after the first gap
        let mut n: Option<usize> = None;
        loop {
            let b = s.edge_to(self.ch, a, self.high)?;
            let len = (b - a) as f64;
            if len >= sync {
                s.put(frame(self.ch, a, b, "sync").word("Sync"))?;
                n = Some(1);
            } else if let Some(i) = n {
                let us = len / s.us(1.0);
                let f = frame(self.ch, a, b, "channel").value(us.round() as u64).text(format!("Ch {i}: {us:.1} µs"));
                s.put(f.bad(us < 500.0))?;
                n = Some(i + 1);
            }
            a = b;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn channels() {
        let mut w = Wave::new(1e6, 0);
        w.us(100.0);
        for t in [8000.0, 1000.0, 1500.0, 2000.0, 9000.0, 1250.0] {
            w.pulses(0, &[(true, 300.0), (false, t - 300.0)]);
        }
        w.set(0, true).us(50.0);
        assert_eq!(said(&Ppm::default(), &w), "Sync, Ch 1: 1000.0 µs, Ch 2: 1500.0 µs, Ch 3: 2000.0 µs, Sync, Ch 1: 1250.0 µs");
    }
}
