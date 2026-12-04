//! Frequency and duty cycle.

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Pwm {
    pub ch: usize,
    pub high: bool,
    pub changes: bool,
}

impl Default for Pwm {
    fn default() -> Self {
        Self { ch: 0, high: true, changes: false }
    }
}

fn frequency(f: f64) -> String {
    match f {
        f if f >= 1e6 => format!("{:.3} MHz", f / 1e6),
        f if f >= 1e3 => format!("{:.3} kHz", f / 1e3),
        f => format!("{f:.3} Hz"),
    }
}

impl Decoder for Pwm {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.choice("Active", &mut self.high, &[(true, "High"), (false, "Low")]);
        f.choice("Show", &mut self.changes, &[(false, "Every period"), (true, "Changes")]);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.ch])?;
        let mut a = s.edge_to(self.ch, s.start(), self.high)?;
        // what lasts: start, end, periods, active time
        let mut now: Option<(u64, u64, u64, u64)> = None;
        let rate = s.rate;
        let show = |s: &mut Signal, (a, b, n, on): (u64, u64, u64, u64)| {
            let total = (b - a) as f64;
            let text = format!("{} {:.2} %{}", frequency(rate * n as f64 / total), 100.0 * on as f64 / total, if n > 1 { format!(" × {n}") } else { String::new() });
            s.put(frame(self.ch, a, b, "period").value(on / n).text(text))
        };
        loop {
            // a long one is shown before it ends
            let next = s.next_edge(self.ch, a).and_then(|m| Ok((m, s.next_edge(self.ch, m)?)));
            let (m, b) = match next {
                Ok(x) => x,
                Err(stop) => {
                    if let Some(x) = now {
                        show(s, x)?;
                    }
                    return Err(stop);
                }
            };
            now = match now {
                // the same, within the two samples an edge can be off
                Some((from, _, n, on)) if self.changes && {
                    let (period, high) = ((a - from) as f64 / n as f64, on as f64 / n as f64);
                    let slack = (period * 0.005).max(2.0);
                    ((b - a) as f64 - period).abs() <= slack && ((m - a) as f64 - high).abs() <= slack && ((a - from) as f64) < rate
                } =>
                {
                    Some((from, b, n + 1, on + m - a))
                }
                old => {
                    if let Some(x) = old {
                        show(s, x)?;
                    }
                    Some((a, b, 1, m - a))
                }
            };
            if !self.changes {
                if let Some(x) = now.take() {
                    show(s, x)?;
                }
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
    fn duty() {
        let mut w = Wave::new(1e6, 0);
        w.us(50.0);
        for (on, off, n) in [(250.0, 750.0, 4), (500.0, 500.0, 2), (100.0, 400.0, 1)] {
            for _ in 0..n {
                w.pulses(0, &[(true, on), (false, off)]);
            }
        }
        w.set(0, true).us(10.0);
        assert_eq!(said(&Pwm { changes: true, ..Default::default() }, &w), "1.000 kHz 25.00 % × 4, 1.000 kHz 50.00 % × 2, 2.000 kHz 20.00 %");
        assert_eq!(texts(&Pwm::default(), &w).len(), 7);
    }
}
