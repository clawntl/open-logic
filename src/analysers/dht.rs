//! DHT11, DHT22 (AM2302) and similar humidity sensors.

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Dht {
    pub ch: usize,
    pub dht11: bool,
}

impl Default for Dht {
    fn default() -> Self {
        Self { ch: 0, dht11: false }
    }
}

impl Decoder for Dht {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Data", &mut self.ch);
        f.choice("Sensor", &mut self.dht11, &[(false, "DHT22, AM2302, DHT21"), (true, "DHT11")]);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.ch])?;
        s.resolve(26.0, 4.0)?;
        let us = s.us(1.0);
        let f = |a, b, kind| frame(self.ch, a, b, kind);
        let mut pos = s.start();
        loop {
            let ask = pulse(s, self.ch, pos, false)?;
            pos = ask.end;
            // the host asks with 1 ms or more
            if ask.len() < 400.0 * us || ask.len() > 50_000.0 * us {
                continue;
            }
            s.put(f(ask.start, ask.end, "request").word("Request"))?;
            // the sensor answers with 80 µs low, 80 µs high
            let Some(answer) = pulse_until(s, self.ch, ask.end, false, ask.end + (250.0 * us) as u64)?.filter(|p| (50.0 * us..120.0 * us).contains(&p.len())) else {
                s.put(f(ask.end, ask.end, "answer").word("No answer").error())?;
                continue;
            };
            s.put(f(answer.start, answer.end, "answer").word("Answer"))?;
            pos = answer.end;
            // each bit is 50 µs low, then high: 26 µs for a 0, 70 µs for a 1
            let mut bits: Vec<(bool, u64)> = Vec::new();
            let mut low = pulse_until(s, self.ch, pos, false, pos + (150.0 * us) as u64)?;
            while let Some(p) = low.filter(|p| bits.len() < 40 && p.len() < 120.0 * us) {
                pos = p.end;
                low = pulse_until(s, self.ch, pos, false, pos + (150.0 * us) as u64)?;
                let Some(q) = low else { break };
                bits.push(((q.start - p.end) as f64 > 48.0 * us, p.start));
            }
            if bits.len() < 40 {
                s.put(f(answer.end, pos, "error").text(format!("{} of 40 bits", bits.len())).error())?;
                continue;
            }
            let end = low.map(|p| p.start).unwrap_or(pos);
            pos = low.map(|p| p.end).unwrap_or(pos);
            let v = |i: usize| (0..8).fold(0u64, |v, k| v << 1 | bits[8 * i + k].0 as u64);
            let at = |a: usize, b: usize, kind| f(bits[8 * a].1, bits.get(8 * b).map(|x| x.1).unwrap_or(end), kind);
            let (h, t) = if self.dht11 {
                (v(0) as f64 + v(1) as f64 / 10.0, (v(2) as f64 + (v(3) & 0x7F) as f64 / 10.0) * if v(3) & 0x80 != 0 { -1.0 } else { 1.0 })
            } else {
                ((v(0) << 8 | v(1)) as f64 / 10.0, ((v(2) & 0x7F) << 8 | v(3)) as f64 / 10.0 * if v(2) & 0x80 != 0 { -1.0 } else { 1.0 })
            };
            s.put(at(0, 2, "humidity").value(v(0) << 8 | v(1)).text(format!("{h:.1} %")))?;
            s.put(at(2, 4, "temperature").value(v(2) << 8 | v(3)).text(format!("{t:.1} °C")))?;
            let sum = (v(0) + v(1) + v(2) + v(3)) & 0xFF;
            s.put(at(4, 5, "checksum").num(v(4), 8).number().before("Checksum ").check(v(4) == sum))?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn readings() {
        let mut w = Wave::new(1e6, 1);
        w.us(5000.0);
        // the DHT22 data sheet's example (65.2 %, 35.1 °C), a negative temperature, a wrong sum
        for b in [[0x02u8, 0x8C, 0x01, 0x5F, 0xEE], [0x02, 0x8C, 0x80, 0x65, 0x73], [1, 2, 3, 4, 5]] {
            w.pulses(0, &[(false, 1100.0), (true, 30.0), (false, 80.0), (true, 80.0)]);
            for x in b.iter().flat_map(|&b| msb(b as u64, 8)) {
                w.pulses(0, &[(false, 50.0), (true, if x { 70.0 } else { 26.0 })]);
            }
            w.pulses(0, &[(false, 50.0), (true, 20_000.0)]);
        }
        assert_eq!(
            said(&Dht::default(), &w),
            "Request, Answer, 65.2 %, 35.1 °C, Checksum 0xEE, Request, Answer, 65.2 %, -10.1 °C, Checksum 0x73, Request, Answer, 25.8 %, 77.2 °C, !Checksum 0x05 (wrong)"
        );
    }
}
