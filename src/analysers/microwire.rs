//! Microwire EEPROMs (93xx).

use super::common::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Microwire {
    pub cs: usize,
    pub clk: usize,
    pub di: usize,
    pub dout: Option<usize>,
    pub address_bits: u32,
    pub data_bits: u32,
}

impl Default for Microwire {
    fn default() -> Self {
        Self { cs: 0, clk: 1, di: 2, dout: Some(3), address_bits: 6, data_bits: 16 }
    }
}

impl Decoder for Microwire {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("CS (active high)", &mut self.cs);
        f.channel("Clock", &mut self.clk);
        f.channel("DI", &mut self.di);
        f.optional("DO", &mut self.dout);
        f.number("Address bits", &mut self.address_bits, 2..=16, "");
        f.choice("Data bits", &mut self.data_bits, &[(16, "16"), (8, "8")]);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open_some(&[Some(self.cs), Some(self.clk), Some(self.di), self.dout])?;
        distinct(&[self.cs, self.clk, self.di])?;
        let mut pos = s.start();
        if !s.level(self.cs, pos)? {
            pos = s.edge_to(self.cs, pos, true)?;
        }
        // one selection of the chip at a time: the clocks in it
        loop {
            let mut bits: Vec<(u64, bool)> = Vec::new();
            // Until the command is known, bits come from DI; DO answers a read after it.
            let head = 2 + self.address_bits as usize;
            let mut shown = 0;
            loop {
                let e = s.next_any(&[self.clk, self.cs], pos)?;
                pos = e;
                if !s.level(self.cs, e)? {
                    break;
                }
                if !s.level(self.clk, e)? || s.level_before(self.clk, e)? {
                    continue;
                }
                let di = s.level(self.di, e)?;
                if bits.is_empty() && !di {
                    continue; // before the start bit
                }
                // DO changes after the rising edge and is stable before the falling one
                let reading = bits.len() > head && bits[1].1 && !bits[2].1;
                let b = match self.dout.filter(|_| reading) {
                    Some(ch) => {
                        let fall = s.next_edge(self.clk, e)?;
                        s.level_before(ch, fall)?
                    }
                    None => di,
                };
                bits.push((e, b));
                let period = e - bits[bits.len().saturating_sub(2)].0;
                if bits.len() == head + 1 {
                    let v = bits[1..].iter().fold(0u64, |v, b| v << 1 | b.1 as u64);
                    let (op, a) = (v >> self.address_bits, v & ((1 << self.address_bits) - 1));
                    let name = match (op, a >> (self.address_bits - 2)) {
                        (2, _) => "Read",
                        (1, _) => "Write",
                        (3, _) => "Erase",
                        (_, 0) => "Write disable",
                        (_, 1) => "Write all",
                        (_, 2) => "Erase all",
                        _ => "Write enable",
                    };
                    s.put(frame(self.di, bits[0].0, bits[2].0 + period, "command").value(op).word(name))?;
                    if op != 0 {
                        s.put(frame(self.di, bits[3].0, e + period, "address").num(a, self.address_bits).number().before("Address "))?;
                    }
                    shown = bits.len();
                } else if bits.len() > head + 1 && bits.len() - shown == self.data_bits as usize {
                    let v = bits[shown..].iter().fold(0u64, |v, b| v << 1 | b.1 as u64);
                    let ch = self.dout.filter(|_| reading).unwrap_or(self.di);
                    s.put(frame(ch, bits[shown].0, e + period, "data").num(v, self.data_bits))?;
                    shown = bits.len();
                    // a sequential read can go on for long
                    let n = bits.len();
                    if n > 4096 {
                        bits.drain(head + 1..n);
                        shown = bits.len();
                    }
                }
            }
            if bits.len() > 1 && bits.len() <= head {
                s.put(frame(self.di, bits[0].0, pos, "error").text(format!("{} of {head} bits", bits.len() - 1)).error())?;
            }
            pos = s.edge_to(self.cs, pos, true)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn commands() {
        let mut w = Wave::new(4e6, 0);
        w.us(10.0);
        let bit = |w: &mut Wave, di: bool, dout: Option<bool>| {
            w.set(2, di).us(1.0).set(1, true);
            if let Some(d) = dout {
                w.us(0.25).set(3, d);
            }
            w.us(1.0).set(1, false).us(1.0);
        };
        // write enable; write 0x1234 to 5; read it
        for (head, data, dout) in [(0b1_0011_0000u64, 0u64, false), (0b1_0100_0101, 0x1234, false), (0b1_1000_0101, 0x1234, true)] {
            w.set(0, true).us(1.0);
            msb(head, 9).for_each(|b| bit(&mut w, b, None));
            if data > 0 {
                msb(data, 16).for_each(|b| bit(&mut w, b && !dout, dout.then_some(b)));
            }
            w.set(0, false).us(5.0);
        }
        assert_eq!(said(&Microwire::default(), &w), "Write enable, Write, Address 0x05, 0x1234, Read, Address 0x05, 0x1234");
    }
}
