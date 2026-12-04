//! DALI lighting control.

use super::common::*;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Dali {
    pub ch: usize,
    pub inverted: bool,
}

const COMMANDS: &[(u64, &str)] = &[
    (0x00, "Off"),
    (0x01, "Up"),
    (0x02, "Down"),
    (0x03, "Step up"),
    (0x04, "Step down"),
    (0x05, "Recall max level"),
    (0x06, "Recall min level"),
    (0x07, "Step down and off"),
    (0x08, "On and step up"),
    (0x20, "Reset"),
    (0x21, "Store actual level in DTR0"),
    (0x2A, "Set max level"),
    (0x2B, "Set min level"),
    (0x2C, "Set system failure level"),
    (0x2D, "Set power on level"),
    (0x2E, "Set fade time"),
    (0x2F, "Set fade rate"),
    (0x80, "Set short address"),
    (0x90, "Query status"),
    (0x91, "Query control gear present"),
    (0x92, "Query lamp failure"),
    (0x93, "Query lamp power on"),
    (0x99, "Query device type"),
    (0xA0, "Query actual level"),
    (0xA1, "Query max level"),
    (0xA2, "Query min level"),
];
const SPECIAL: &[(u64, &str)] = &[
    (0xA1, "Terminate"),
    (0xA3, "DTR0 ="),
    (0xA5, "Initialise"),
    (0xA7, "Randomise"),
    (0xA9, "Compare"),
    (0xAB, "Withdraw"),
    (0xB1, "Search address high"),
    (0xB3, "Search address middle"),
    (0xB5, "Search address low"),
    (0xB7, "Program short address"),
    (0xB9, "Verify short address"),
    (0xBB, "Query short address"),
    (0xC1, "Enable device type"),
    (0xC3, "DTR1 ="),
    (0xC5, "DTR2 ="),
];

fn address(a: u64) -> String {
    match a {
        0x00..=0x7F => format!("Address {}", a >> 1 & 63),
        0x80..=0x9F => format!("Group {}", a >> 1 & 15),
        0xFE | 0xFF => "Broadcast".into(),
        0xFC | 0xFD => "Broadcast unaddressed".into(),
        _ => format!("Reserved 0x{a:02X}"),
    }
}
fn command(c: u64) -> String {
    match c {
        0x10..=0x1F => format!("Go to scene {}", c & 15),
        0x40..=0x4F => format!("Set scene {}", c & 15),
        0x50..=0x5F => format!("Remove from scene {}", c & 15),
        0x60..=0x6F => format!("Add to group {}", c & 15),
        0x70..=0x7F => format!("Remove from group {}", c & 15),
        _ => name_of(c, COMMANDS).map(|n| n.to_string()).unwrap_or(format!("Command 0x{c:02X}")),
    }
}

impl Decoder for Dali {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("Input", &mut self.ch);
        f.choice("Signal", &mut self.inverted, super::serial::IDLE);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.ch])?;
        // 1200 bit/s
        s.resolve(416.67, 8.0)?;
        let half = s.us(1e6 / 2400.0);
        let mut pos = s.start();
        loop {
            let start = s.edge_to(self.ch, pos, self.inverted)?;
            let (mut h, end) = super::halves::read(s, self.ch, start, half, 2, !self.inverted)?;
            pos = end.max(start);
            // the last bit may end in the idle level
            if h.len() % 2 == 1 {
                h.push((true, end));
            }
            // 1 rises in its middle
            let good = h.chunks(2).all(|c| c[0].0 != c[1].0) && h.first().is_some_and(|x| !x.0);
            let bits: Vec<bool> = h.chunks(2).map(|c| c[1].0).collect();
            let n = bits.len().saturating_sub(1);
            if !good || !matches!(n, 8 | 16 | 24) {
                if h.len() > 4 {
                    s.put(frame(self.ch, start, end, "error").text(format!("Not a frame ({n} bits)")).error())?;
                }
                continue;
            }
            let from = |i: usize| h.get(2 * i).map(|x| x.1).unwrap_or((h[2 * i - 2].1 as f64 + 2.0 * half) as u64);
            let v = |i: usize| from_msb(&bits[1 + 8 * i..9 + 8 * i]);
            let f = |a: usize, b: usize, kind| frame(self.ch, from(1 + 8 * a), from(1 + 8 * b), kind);
            match n {
                8 => s.put(f(0, 1, "answer").num(v(0), 8).number().before("Answer "))?,
                16 => {
                    let (a, c) = (v(0), v(1));
                    if let Some(name) = name_of(a, SPECIAL) {
                        s.put(f(0, 1, "special").value(a).word(name))?;
                        s.put(f(1, 2, "data").num(c, 8).number())?;
                    } else {
                        s.put(f(0, 1, "address").value(a).text(address(a)))?;
                        s.put(if a & 1 == 0 { f(1, 2, "level").num(c, 8).number().before("Level ") } else { f(1, 2, "command").value(c).text(command(c)) })?;
                    }
                }
                _ => {
                    for i in 0..3 {
                        s.put(f(i, i + 1, "data").num(v(i), 8).number())?;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn frames() {
        let mut w = Wave::new(1e6, 1);
        w.us(10_000.0);
        for (v, n) in [(0xFE80u64, 16), (0xFF05, 16), (0x03A0, 16), (0xFE, 8), (0xA312, 16), (0x81, 8)] {
            for b in std::iter::once(true).chain(msb(v, n)) {
                w.pulses(0, &[(!b, 416.67), (b, 416.67)]);
            }
            w.set(0, true).us(6000.0);
        }
        assert_eq!(said(&Dali::default(), &w), "Broadcast, Level 0x80, Broadcast, Recall max level, Address 1, Query actual level, Answer 0xFE, DTR0 =, 0x12, Answer 0x81");
    }
}
