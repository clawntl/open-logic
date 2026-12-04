//! WS2812 and similar addressable LEDs.

use super::common::*;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Order {
    Grb,
    Rgb,
    Brg,
    Grbw,
    Rgbw,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Ws2812 {
    pub ch: usize,
    pub order: Order,
    pub slow: bool,
}

impl Default for Ws2812 {
    fn default() -> Self {
        Self { ch: 0, order: Order::Grb, slow: false }
    }
}

impl Decoder for Ws2812 {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.choice("Colour order", &mut self.order, &[(Order::Grb, "GRB"), (Order::Rgb, "RGB"), (Order::Brg, "BRG"), (Order::Grbw, "GRBW"), (Order::Rgbw, "RGBW")]);
        f.choice("Speed", &mut self.slow, &[(false, "800 kbit/s"), (true, "400 kbit/s")]);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.ch])?;
        let k = if self.slow { 2.0 } else { 1.0 };
        s.resolve(0.25 * k, 1.5)?;
        // a 0 is high for about 0.35 µs, a 1 for 0.75; low for long latches
        let (one, latch) = (s.us(0.55 * k), s.us(20.0) as u64);
        let n = if matches!(self.order, Order::Grbw | Order::Rgbw) { 32 } else { 24 };
        let (mut bits, mut start, mut led) = (Vec::new(), 0, 0);
        let mut pos = s.start();
        loop {
            let p = pulse(s, self.ch, pos, true)?;
            pos = p.end;
            if bits.is_empty() {
                start = p.start;
            }
            bits.push(p.len() > one);
            let next = match s.edge_until(self.ch, p.end, p.end + latch) {
                // the last bit of the capture
                Err(Stop::End) => None,
                n => n?,
            };
            if bits.len() == n {
                let v = from_msb(&bits);
                let b = |i: usize| v >> (n - 8 * (i + 1)) & 0xFF;
                let (r, g, bl, w) = match self.order {
                    Order::Grb => (b(1), b(0), b(2), 0),
                    Order::Rgb => (b(0), b(1), b(2), 0),
                    Order::Brg => (b(1), b(2), b(0), 0),
                    Order::Grbw => (b(1), b(0), b(2), b(3)),
                    Order::Rgbw => (b(0), b(1), b(2), b(3)),
                };
                let end = next.unwrap_or(p.end + (p.end - p.start));
                s.put(frame(self.ch, start, end, "led").num(w << 24 | r << 16 | g << 8 | bl, n as u32).colour().before("LED ").index(led))?;
                led += 1;
                bits.clear();
            }
            if next.is_none() {
                if !bits.is_empty() {
                    s.put(frame(self.ch, start, p.end, "error").text(format!("{} of {n} bits", bits.len())).error())?;
                    bits.clear();
                }
                if led > 0 {
                    s.put(frame(self.ch, p.end, p.end + latch, "latch").word("Latch"))?;
                }
                led = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn colours() {
        for rate in [8e6, 24e6] {
            let mut w = Wave::new(rate, 0);
            w.us(50.0);
            for group in [&[0x11_2233u64, 0xFF_0080][..], &[0x00_FF01]] {
                for &v in group {
                    for b in msb(v, 24) {
                        let high = if b { 0.75 } else { 0.375 };
                        w.pulses(0, &[(true, high), (false, 1.25 - high)]);
                    }
                }
                w.us(60.0);
            }
            assert_eq!(said(&Ws2812::default(), &w), "LED 0: #221133, LED 1: #00FF80, Latch, LED 0: #FF0001, Latch");
        }
    }
}
