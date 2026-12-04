//! HDMI CEC.

use super::common::*;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Cec {
    pub ch: usize,
}

const DEVICES: [&str; 16] = [
    "TV", "Recorder 1", "Recorder 2", "Tuner 1", "Playback 1", "Audio system", "Tuner 2", "Tuner 3", "Playback 2", "Recorder 3", "Tuner 4", "Playback 3", "Reserved 12", "Reserved 13", "Specific use", "Unregistered",
];
const CODES: &[(u64, &str)] = &[
    (0x00, "Feature abort"),
    (0x04, "Image view on"),
    (0x0D, "Text view on"),
    (0x1A, "Give deck status"),
    (0x1B, "Deck status"),
    (0x32, "Set menu language"),
    (0x36, "Standby"),
    (0x41, "Play"),
    (0x42, "Deck control"),
    (0x44, "User control pressed"),
    (0x45, "User control released"),
    (0x46, "Give OSD name"),
    (0x47, "Set OSD name"),
    (0x64, "Set OSD string"),
    (0x70, "System audio mode request"),
    (0x71, "Give audio status"),
    (0x72, "Set system audio mode"),
    (0x7A, "Report audio status"),
    (0x7D, "Give system audio mode status"),
    (0x7E, "System audio mode status"),
    (0x80, "Routing change"),
    (0x81, "Routing information"),
    (0x82, "Active source"),
    (0x83, "Give physical address"),
    (0x84, "Report physical address"),
    (0x85, "Request active source"),
    (0x86, "Set stream path"),
    (0x87, "Device vendor ID"),
    (0x89, "Vendor command"),
    (0x8C, "Give device vendor ID"),
    (0x8D, "Menu request"),
    (0x8E, "Menu status"),
    (0x8F, "Give device power status"),
    (0x90, "Report power status"),
    (0x91, "Get menu language"),
    (0x9D, "Inactive source"),
    (0x9E, "CEC version"),
    (0x9F, "Get CEC version"),
    (0xA0, "Vendor command with ID"),
    (0xC0, "Initiate ARC"),
    (0xC1, "Report ARC initiated"),
    (0xC2, "Report ARC terminated"),
    (0xC3, "Request ARC initiation"),
    (0xC4, "Request ARC termination"),
    (0xC5, "Terminate ARC"),
    (0xFF, "Abort"),
];

impl Decoder for Cec {
    fn fields(&mut self, f: &mut Fields) {
        f.channel("CEC", &mut self.ch);
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        s.open(&[self.ch])?;
        s.resolve(100.0, 2.0)?;
        let ms = s.us(1000.0);
        let mut pos = s.start();
        let f = |a, b, kind| frame(self.ch, a, b, kind);
        loop {
            let mut p = pulse(s, self.ch, pos, false)?;
            pos = p.end;
            // start bit: low for 3.7 ms of 4.5
            while (3.4 * ms..4.0 * ms).contains(&p.len()) {
                s.put(f(p.start, p.end, "start").word("Start"))?;
                let mut block = 0;
                let mut restart = None;
                let mut broadcast = false;
                'blocks: loop {
                    let mut bits = Vec::new();
                    let mut from = 0;
                    while bits.len() < 10 {
                        let Some(q) = pulse_until(s, self.ch, pos, false, pos + (2.6 * ms) as u64)? else { break 'blocks };
                        if q.len() > 3.0 * ms {
                            restart = Some(q);
                            break 'blocks;
                        }
                        if bits.is_empty() {
                            from = q.start;
                        }
                        pos = q.end;
                        // 1 is low for 0.6 ms, 0 for 1.5
                        bits.push((q.len() < 1.05 * ms, q.start));
                    }
                    let v = bits[..8].iter().fold(0u64, |v, b| v << 1 | b.0 as u64);
                    let end = (bits[9].1 as f64 + 2.4 * ms) as u64;
                    let end = s.end_by(self.ch, pos, end.max(pos))?;
                    if block == 0 {
                        broadcast = v & 15 == 15;
                    }
                    // a broadcast is refused with a 0
                    let nak = bits[9].0 != broadcast;
                    let a = if nak { " NAK" } else { " ACK" };
                    s.put(match block {
                        0 => f(from, end, "header").value(v).text(format!("{} to {}{a}", DEVICES[v as usize >> 4], if broadcast { "all" } else { DEVICES[v as usize & 15] })),
                        1 => match name_of(v, CODES) {
                            Some(n) => f(from, end, "opcode").value(v).text(format!("{n}{a}")),
                            None => f(from, end, "opcode").num(v, 8).number().before("Opcode ").after(a),
                        },
                        _ => f(from, end, "operand").num(v, 8).after(a),
                    })?;
                    block += 1;
                    if bits[8].0 {
                        break; // end of message
                    }
                }
                match restart {
                    Some(q) => {
                        p = q;
                        pos = q.end;
                    }
                    None => break,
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
    fn messages() {
        let mut w = Wave::new(1e6, 1);
        w.us(10_000.0);
        for (m, ack) in [(&[0x04u8, 0x36][..], false), (&[0x4F, 0x82, 0x10, 0x00], true), (&[0x4F], true), (&[0x40], true)] {
            w.pulses(0, &[(false, 3700.0), (true, 800.0)]);
            for (i, b) in m.iter().enumerate() {
                for x in msb(*b as u64, 8).chain([i + 1 == m.len(), ack]) {
                    let low = if x { 600.0 } else { 1500.0 };
                    w.pulses(0, &[(false, low), (true, 2400.0 - low)]);
                }
            }
            w.us(15_000.0);
        }
        assert_eq!(said(&Cec::default(), &w), "Start, TV to Playback 1 ACK, Standby ACK, Start, Playback 1 to all ACK, Active source ACK, 0x10 ACK, 0x00 ACK, Start, Playback 1 to all ACK, Start, Playback 1 to TV NAK");
    }
}
