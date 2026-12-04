//! DMX512 (lighting).

use super::common::*;
use super::serial::Uart;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Dmx {
    pub ch: usize,
    pub inverted: bool,
}

impl Decoder for Dmx {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.choice("Signal", &mut self.inverted, super::serial::IDLE);
        f.note("250 kbit/s, 2 stop bits");
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        let mut u = Uart::new(s, self.ch, 250_000)?;
        (u.inverted, u.stop) = (self.inverted, 4);
        // the next slot; unknown before the first break
        let mut slot: Option<usize> = None;
        loop {
            let c = u.next(s)?;
            if c.is_break {
                // 88 µs at least
                let ok = (c.end - c.start) as f64 >= s.us(80.0);
                s.put(frame(self.ch, c.start, c.end, "break").word(if ok { "Break" } else { "Short break" }).bad(!ok))?;
                slot = Some(0);
                continue;
            }
            let f = frame(self.ch, c.start, c.end, if slot == Some(0) { "start code" } else { "slot" }).num(c.value, 8).number();
            let f = match slot {
                None => f,
                Some(0) => f.before("Start code "),
                Some(n) => f.before("Slot ").index(n),
            };
            s.put(f.after(c.note()).bad(c.bad() || slot.is_some_and(|n| n > 512)))?;
            slot = slot.map(|n| n + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn packet() {
        let mut w = Wave::new(4e6, 1);
        w.us(100.0).pulses(0, &[(false, 92.0), (true, 12.0)]);
        for b in [0, 0xFF, 0x12, 0x80] {
            w.uart(0, 250e3, &bytes(b), false).us(4.0);
        }
        w.us(100.0);
        assert_eq!(said(&Dmx::default(), &w), "Break, Start code 0x00, Slot 1: 0xFF, Slot 2: 0x12, Slot 3: 0x80");
    }
}
