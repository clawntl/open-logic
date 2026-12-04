//! SENT (SAE J2716).

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Sent {
    pub ch: usize,
    /// Tenths of a microsecond.
    pub tick: u32,
    pub nibbles: u32,
    pub legacy: bool,
}

impl Default for Sent {
    fn default() -> Self {
        Self { ch: 0, tick: 30, nibbles: 6, legacy: false }
    }
}

/// CRC-4, polynomial x4 + x3 + x2 + 1, first value 5. The recommended way adds a zero nibble.
pub fn crc4(nibbles: &[u64], legacy: bool) -> u64 {
    const TABLE: [u64; 16] = [0, 13, 7, 10, 14, 3, 9, 4, 1, 12, 6, 11, 15, 2, 8, 5];
    let c = nibbles.iter().fold(5, |c, n| TABLE[c as usize] ^ n);
    if legacy { c } else { TABLE[c as usize] }
}

impl Decoder for Sent {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.number("Tick", &mut self.tick, 5..=1000, " × 0.1 µs");
        f.number("Data nibbles", &mut self.nibbles, 1..=6, "");
        f.choice("CRC", &mut self.legacy, &[(false, "Recommended"), (true, "Legacy")]);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.ch])?;
        s.resolve(self.tick as f64 / 10.0, 2.0)?;
        let tick = s.us(self.tick as f64 / 10.0);
        let f = |a, b, kind| frame(self.ch, a, b, kind);
        // everything is measured from falling edge to falling edge
        let mut a = s.edge_to(self.ch, s.start(), false)?;
        loop {
            let mut b = s.edge_to(self.ch, a, false)?;
            let sync = (b - a) as f64;
            // 56 ticks, of a sender's clock that may be 20 % off
            if !near(sync, 56.0 * tick, 0.22) {
                a = b;
                continue;
            }
            let t = sync / 56.0;
            let mut n: Vec<(u64, u64, f64)> = Vec::new();
            while n.len() < self.nibbles as usize + 2 {
                let c = s.edge_to(self.ch, b, false)?;
                let v = (c - b) as f64 / t - 12.0;
                if !(-0.5..15.5).contains(&v) {
                    break;
                }
                n.push((b, c, v.round().clamp(0.0, 15.0)));
                b = c;
            }
            if n.len() < self.nibbles as usize + 2 {
                // a pause looks like this too, unless some nibbles came
                if !n.is_empty() {
                    s.put(f(a, b, "error").text(format!("{} of {} nibbles", n.len(), self.nibbles + 2)).error())?;
                }
                a = b;
                continue;
            }
            s.put(f(a, n[0].0, "sync").word("Sync"))?;
            s.put(f(n[0].0, n[0].1, "status").num(n[0].2 as u64, 4).number().before("Status "))?;
            let data: Vec<u64> = n[1..n.len() - 1].iter().map(|x| x.2 as u64).collect();
            for x in &n[1..n.len() - 1] {
                s.put(f(x.0, x.1, "data").num(x.2 as u64, 4).number())?;
            }
            let c = n[n.len() - 1];
            s.put(f(c.0, c.1, "crc").num(c.2 as u64, 4).number().before("CRC ").check(c.2 as u64 == crc4(&data, self.legacy)))?;
            a = b;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn crc_table() {
        // the table is one nibble through the polynomial
        for i in 0..16u64 {
            let bits: Vec<bool> = msb(i, 4).collect();
            assert_eq!(crc(&bits, 0xD, 4, 0) as u64, crc4(&[i ^ 3], false), "{i}"); // 5 gives 3
        }
    }
    #[test]
    fn messages() {
        let mut w = Wave::new(8e6, 1);
        w.us(500.0);
        let tick = 3.0 * 1.15;
        let put = |w: &mut Wave, ticks: f64| {
            w.pulses(0, &[(false, 5.0 * tick), (true, (ticks - 5.0) * tick)]);
        };
        for (data, bad, pause) in [([1u64, 2, 3, 4, 5, 6], 0, 0.0), ([0, 15, 8, 7, 0, 0], 0, 200.0), ([9; 6], 1, 30.0)] {
            put(&mut w, 56.0);
            put(&mut w, 12.0);
            for d in data {
                put(&mut w, 12.0 + d as f64);
            }
            put(&mut w, 12.0 + (crc4(&data, false) ^ bad) as f64);
            if pause > 0.0 {
                put(&mut w, pause);
            }
        }
        w.set(0, false).us(20.0);
        let c = |d: [u64; 6]| crc4(&d, false);
        assert_eq!(
            said(&Sent::default(), &w),
            format!(
                "Sync, Status 0x0, 0x1, 0x2, 0x3, 0x4, 0x5, 0x6, CRC 0x{:X}, Sync, Status 0x0, 0x0, 0xF, 0x8, 0x7, 0x0, 0x0, CRC 0x{:X}, Sync, Status 0x0, 0x9, 0x9, 0x9, 0x9, 0x9, 0x9, !CRC 0x{:X} (wrong)",
                c([1, 2, 3, 4, 5, 6]),
                c([0, 15, 8, 7, 0, 0]),
                c([9; 6]) ^ 1
            )
        );
    }
}
