//! Step and direction signals of stepper motor drivers: position, counted from the start.

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StepDir {
    pub step: usize,
    pub dir: usize,
    pub rising: bool,
}

impl Default for StepDir {
    fn default() -> Self {
        Self { step: 0, dir: 1, rising: true }
    }
}

impl Decoder for StepDir {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Step", &mut self.step);
        f.channel("Direction", &mut self.dir);
        f.choice("Steps on", &mut self.rising, &[(true, "Rising edge"), (false, "Falling edge")]);
        f.note("High direction counts up.");
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.step, self.dir])?;
        distinct(&[self.step, self.dir])?;
        let mut pos = s.start();
        let mut count = 0i64;
        loop {
            let e = s.edge_to(self.step, pos, self.rising)?;
            pos = e;
            count += if s.level_before(self.dir, e)? { 1 } else { -1 };
            let end = s.end_by(self.step, e, e + s.us(1000.0).max(2.0) as u64)?;
            s.put(frame(self.step, e, end, "position").value(count as u64).text(count.to_string()))?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn steps() {
        let mut w = Wave::new(1e6, 0b10);
        for d in [true, true, false, false, false] {
            w.us(5.0).set(1, d).us(5.0).set(0, true).us(5.0).set(0, false);
        }
        w.us(5.0);
        assert_eq!(said(&StepDir::default(), &w), "1, 2, 1, 0, -1");
    }
}
