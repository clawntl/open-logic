//! Quadrature encoders: position, counted from the start of the capture.

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Quadrature {
    pub a: usize,
    pub b: usize,
    pub index: Option<usize>,
    /// Edges per count.
    pub divide: u32,
}

impl Default for Quadrature {
    fn default() -> Self {
        Self { a: 0, b: 1, index: None, divide: 1 }
    }
}

impl Decoder for Quadrature {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("A", &mut self.a);
        f.channel("B", &mut self.b);
        f.optional("Index", &mut self.index);
        f.choice("Count", &mut self.divide, &[(1, "Every edge (×4)"), (2, "×2"), (4, "Full cycles (×1)")]);
        if self.index.is_some() {
            f.note("The position goes back to 0 at the index.");
        }
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open_some(&[Some(self.a), Some(self.b), self.index])?;
        distinct(&[self.a, self.b])?;
        let mut all = vec![self.a, self.b];
        all.extend(self.index);
        let mut pos = s.start();
        // 0, 1, 2, 3 in the order of a forward turn
        let at = |s: &mut Signal, t: u64| -> R<i64> {
            let (a, b) = (s.level(self.a, t)?, s.level(self.b, t)?);
            Ok(if a { 1 + b as i64 } else { 3 * b as i64 })
        };
        let mut state = at(s, pos)?;
        let mut count = 0i64;
        let shown = |count: i64| count.div_euclid(self.divide as i64);
        // the result that lasts until the next: start and text
        let mut held: Option<(u64, String, u64)> = None;
        loop {
            let e = match s.next_any(&all, pos) {
                Ok(e) => e,
                Err(stop) => {
                    if let Some((start, text, v)) = held {
                        s.put(frame(self.a, start, s.end(), "position").value(v).text(text))?;
                    }
                    return Err(stop);
                }
            };
            pos = e;
            let now = at(s, e)?;
            let before = count;
            let step = (now - state).rem_euclid(4);
            state = now;
            if let Some(ch) = self.index {
                if s.level(ch, e)? && !s.level_before(ch, e)? {
                    s.put(frame(ch, e, e, "index").word("Index"))?;
                    count = 0;
                }
            }
            match step {
                1 => count += 1,
                3 => count -= 1,
                2 => s.put(frame(self.a, e, e, "error").word("Both changed").error())?,
                _ => {}
            }
            if shown(count) != shown(before) {
                if let Some((start, text, v)) = held.take() {
                    s.put(frame(self.a, start, e, "position").value(v).text(text))?;
                }
                let v = shown(count);
                held = Some((e, v.to_string(), v as u64));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn turns() {
        let mut w = Wave::new(1e6, 0);
        w.us(10.0);
        // forward: A leads
        for (a, b) in [(true, false), (true, true), (false, true), (false, false), (true, false)] {
            w.set(0, a).set(1, b).us(10.0);
        }
        for (a, b) in [(false, false), (false, true), (true, false)] {
            w.set(0, a).set(1, b).us(10.0);
        }
        w.set(2, true).us(5.0);
        assert_eq!(said(&Quadrature::default(), &w), "1, 2, 3, 4, 5, 4, 3, !Both changed");
        assert_eq!(said(&Quadrature { divide: 4, ..Default::default() }, &w), "1, 0, !Both changed");
        let t = said(&Quadrature { index: Some(2), ..Default::default() }, &w);
        assert!(t.ends_with("Both changed, Index, 0"), "{t}");
    }
}
