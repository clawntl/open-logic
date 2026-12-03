//! CAN 2.0 (standard and extended frames) and CAN FD decoder.
//! Input is the logic-level CAN RX line (dominant = low). Bit stuffing, CRC-15 check,
//! ACK slot and, for CAN FD, the bit-rate switch and fixed-stuffed CRC field are handled.

use super::common::{bits_to_u32, crc_bits, BitClock};
use super::{channel_combo, Analyzer, Display, Frame};
use crate::capture::Capture;

pub struct Can {
    pub ch: usize,
    pub bitrate: u32,
    pub data_bitrate: u32,
    pub fd: bool,
    pub sample_point: f64,
    pub inverted: bool,
}

impl Can {
    pub fn new(fd: bool) -> Self {
        Self { ch: 0, bitrate: 500_000, data_bitrate: 2_000_000, fd, sample_point: 0.75, inverted: false }
    }
}

const FD_LEN: [usize; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 12, 16, 20, 24, 32, 48, 64];

struct Reader<'a> {
    clk: BitClock<'a>,
    inverted: bool,
    stuffing: bool,
    run_val: bool,
    run_len: u32,
    /// Destuffed bits since SOF (for the classic CRC).
    bits: Vec<bool>,
    error: Option<(&'static str, u64)>,
}

impl<'a> Reader<'a> {
    fn raw(&mut self) -> Option<(bool, u64, u64)> {
        let (lvl, s, e) = self.clk.next()?;
        Some((lvl ^ self.inverted, s, e))
    }
    fn bit(&mut self) -> Option<(bool, u64, u64)> {
        loop {
            let (b, s, e) = self.raw()?;
            if self.stuffing && self.run_len == 5 {
                if b == self.run_val {
                    self.error = Some(("Stuff error", s));
                    return None;
                }
                self.run_val = b;
                self.run_len = 1;
                continue;
            }
            if b == self.run_val {
                self.run_len += 1;
            } else {
                self.run_val = b;
                self.run_len = 1;
            }
            self.bits.push(b);
            return Some((b, s, e));
        }
    }
    fn field(&mut self, n: usize) -> Option<(u32, u64, u64)> {
        let mut v = 0u32;
        let (mut s0, mut e0) = (0, 0);
        for i in 0..n {
            let (b, s, e) = self.bit()?;
            if i == 0 {
                s0 = s;
            }
            e0 = e;
            v = (v << 1) | b as u32;
        }
        Some((v, s0, e0))
    }
}

impl Analyzer for Can {
    fn kind(&self) -> &'static str {
        if self.fd {
            "CAN FD"
        } else {
            "CAN"
        }
    }
    fn channels(&self) -> Vec<usize> {
        vec![self.ch]
    }
    fn settings_ui(&mut self, ui: &mut egui::Ui, names: &[String]) -> bool {
        let mut c = channel_combo(ui, "CAN RX", &mut self.ch, names, false);
        ui.horizontal(|ui| {
            ui.label("Bit Rate (Bits/s)");
            c |= ui.add(egui::DragValue::new(&mut self.bitrate).range(1000..=1_000_000)).changed();
        });
        ui.horizontal(|ui| {
            for b in [125_000, 250_000, 500_000, 1_000_000] {
                if ui.small_button(format!("{}k", b / 1000)).clicked() {
                    self.bitrate = b;
                    c = true;
                }
            }
        });
        c |= ui.checkbox(&mut self.fd, "CAN FD frames").changed();
        if self.fd {
            ui.horizontal(|ui| {
                ui.label("Data phase bit rate");
                c |= ui.add(egui::DragValue::new(&mut self.data_bitrate).range(100_000..=12_000_000)).changed();
            });
        }
        ui.horizontal(|ui| {
            ui.label("Sample point (%)");
            let mut pct = self.sample_point * 100.0;
            if ui.add(egui::DragValue::new(&mut pct).range(50.0..=95.0)).changed() {
                self.sample_point = pct / 100.0;
                c = true;
            }
        });
        c |= ui.checkbox(&mut self.inverted, "Inverted (dominant is high)").changed();
        c
    }
    fn decode(&self, cap: &Capture, display: Display) -> Vec<Frame> {
        let mut out = Vec::new();
        if self.ch >= cap.num_channels() || cap.is_empty() || self.bitrate == 0 {
            return out;
        }
        let nominal = cap.sample_rate as f64 / self.bitrate as f64;
        let dbit = cap.sample_rate as f64 / self.data_bitrate.max(1) as f64;
        if nominal < 2.0 {
            return out;
        }
        let dominant_level = self.inverted; // level on the wire meaning logical 0
        let mut pos = cap.start;
        let mut f = |start: u64, end: u64, kind: &'static str, value: Option<u32>, text: String, error: bool| {
            out.push(Frame { start, end, channel: self.ch, kind, value, text, error });
        };
        while let Some(e) = cap.next_edge(self.ch, pos) {
            pos = e;
            if cap.level_at(self.ch, e) != dominant_level {
                continue;
            }
            // SOF needs an idle (recessive) bus before it.
            let idle_ok = match cap.prev_edge(self.ch, e.saturating_sub(1)) {
                None => true,
                Some(p) => (e - p) as f64 >= 9.5 * nominal || p < cap.start,
            };
            if !idle_ok {
                continue;
            }
            let mut r = Reader {
                clk: BitClock::new(cap, self.ch, e as f64, nominal, self.sample_point),
                inverted: self.inverted,
                stuffing: true,
                run_val: true,
                run_len: 0,
                bits: Vec::new(),
                error: None,
            };
            let res = (|| -> Option<u64> {
                let (_sof, sof_s, _) = r.bit()?;
                let (id_a, _, mut id_end) = r.field(11)?;
                let (b1, _, _) = r.bit()?; // RTR (base) or SRR (extended)
                let (ide, _, _) = r.bit()?;
                let mut id = id_a;
                let mut rtr = b1;
                let mut ext = false;
                let fdf;
                if ide {
                    ext = true;
                    let (idb, _, e2) = r.field(18)?;
                    id = (id_a << 18) | idb;
                    id_end = e2;
                    let (x, _, _) = r.bit()?; // RTR or RRS
                    rtr = x;
                    let (y, _, _) = r.bit()?; // r1 or FDF
                    fdf = self.fd && y;
                    if !fdf {
                        r.bit()?; // r0
                    }
                } else {
                    let (y, _, _) = r.bit()?; // r0 or FDF
                    fdf = self.fd && y;
                }
                let mut brs = false;
                if fdf {
                    rtr = false;
                    r.bit()?; // res
                    let (b, bs, _) = r.bit()?;
                    brs = b;
                    r.bit()?; // ESI
                    if brs {
                        // The rate switches at the BRS sample point.
                        let sp = bs as f64 + self.sample_point * nominal;
                        // BRS was read before ESI; ESI already used the nominal rate, so restart
                        // timing from the ESI end using the data rate for what follows.
                        let _ = sp;
                        r.clk.bit = dbit;
                    }
                }
                let id_text = if ext { format!("ID 0x{id:08X} (ext)") } else { format!("ID 0x{id:03X}") };
                f(sof_s, id_end, "identifier", Some(id), if rtr { format!("{id_text} RTR") } else { id_text }, false);
                let (dlc, ds, de) = r.field(4)?;
                let len = if fdf { FD_LEN[dlc as usize] } else if rtr { 0 } else { (dlc as usize).min(8) };
                let mut ctl = format!("DLC {dlc}");
                if fdf {
                    ctl += if brs { " FD BRS" } else { " FD" };
                }
                f(ds, de, "control", Some(dlc), ctl, false);
                for _ in 0..len {
                    let (v, s, e) = r.field(8)?;
                    f(s, e, "data", Some(v), display.fmt(v, 8), false);
                }
                let (crc_val, cs, ce);
                let mut crc_ok = None;
                if fdf {
                    // Fixed-stuffed: a stuff bit before every group of 4 (stuff count + CRC).
                    r.stuffing = false;
                    let n = 4 + if len <= 16 { 17 } else { 21 };
                    let mut bits = Vec::with_capacity(n);
                    let mut s0 = 0;
                    let mut e0 = 0;
                    for i in 0..n {
                        if i % 4 == 0 {
                            r.raw()?;
                        }
                        let (b, s, e) = r.raw()?;
                        if i == 4 {
                            s0 = s;
                        }
                        e0 = e;
                        bits.push(b);
                    }
                    crc_val = bits_to_u32(&bits[4..]);
                    cs = s0;
                    ce = e0;
                } else {
                    let calc = crc_bits(&r.bits, 0x4599, 15, 0);
                    let (v, s, e) = r.field(15)?;
                    crc_val = v;
                    cs = s;
                    ce = e;
                    crc_ok = Some(calc == v);
                    r.stuffing = false;
                }
                // CRC delimiter (back to the nominal rate from its sample point).
                let (_, dls, _) = r.raw()?;
                if r.clk.bit != nominal {
                    let spt = dls as f64 + self.sample_point * dbit;
                    r.clk.t = spt + (1.0 - self.sample_point) * nominal;
                    r.clk.bit = nominal;
                }
                let crc_text = match crc_ok {
                    Some(true) => format!("CRC 0x{crc_val:X}"),
                    Some(false) => format!("CRC 0x{crc_val:X} (mismatch)"),
                    None => format!("CRC 0x{crc_val:X}"),
                };
                f(cs, ce, "crc", Some(crc_val), crc_text, crc_ok == Some(false));
                let (ack, as_, ae) = r.raw()?;
                f(as_, ae, "ack", None, if ack { "NAK".into() } else { "ACK".into() }, ack);
                r.raw()?; // ACK delimiter
                let mut end = ae;
                for _ in 0..7 {
                    let (_, _, e) = r.raw()?;
                    end = e;
                }
                Some(end)
            })();
            match res {
                Some(end) => pos = end,
                None => {
                    if let Some((msg, at)) = r.error {
                        f(at, at + nominal as u64, "error", None, msg.into(), true);
                        pos = at;
                    } else {
                        break;
                    }
                }
            }
            if out.len() > 2_000_000 {
                break;
            }
        }
        out
    }
}
