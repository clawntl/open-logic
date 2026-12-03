//! Protocol analyzers. To add one, implement [`Analyzer`] and add it to [`KINDS`].

use crate::capture::Capture;

#[derive(Clone, Debug)]
pub struct Frame {
    pub start: u64,
    pub end: u64,
    /// Channel row the bubble is drawn on.
    pub channel: usize,
    /// Kind of frame: "data", "address", "start", "stop", "error"...
    pub kind: &'static str,
    pub value: Option<u32>,
    pub text: String,
    pub error: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Display {
    Hex,
    Dec,
    Ascii,
    Bin,
}

impl Display {
    pub const ALL: [Display; 4] = [Self::Hex, Self::Dec, Self::Ascii, Self::Bin];
    pub fn label(self) -> &'static str {
        match self {
            Self::Hex => "Hexadecimal",
            Self::Dec => "Decimal",
            Self::Ascii => "ASCII",
            Self::Bin => "Binary",
        }
    }
    pub fn fmt(self, v: u32, bits: u32) -> String {
        match self {
            Self::Hex => format!("0x{:0w$X}", v, w = ((bits + 3) / 4) as usize),
            Self::Dec => v.to_string(),
            Self::Bin => format!("{:0w$b}", v, w = bits as usize),
            Self::Ascii => match v {
                0x0A => "\\n".into(),
                0x0D => "\\r".into(),
                0x09 => "\\t".into(),
                0x20 => "' '".into(),
                0x21..=0x7E => (v as u8 as char).to_string(),
                _ => format!("0x{v:02X}"),
            },
        }
    }
}

pub trait Analyzer: Send {
    fn kind(&self) -> &'static str;
    /// Channels it reads (for display next to its name).
    fn channels(&self) -> Vec<usize>;
    /// Settings editor; returns true when something changed.
    fn settings_ui(&mut self, ui: &mut egui::Ui, channel_names: &[String]) -> bool;
    fn decode(&self, cap: &Capture, display: Display) -> Vec<Frame>;
    /// Column titles of an exported table.
    fn csv_header(&self) -> &'static str {
        "name,type,start_time,duration,value"
    }
}

pub mod can;
pub mod common;
pub mod i2s;
pub mod i3c;
pub mod manchester;
pub mod onewire;
pub mod parallel;
pub mod ps2;
pub mod uartish;
pub mod usb;
#[cfg(test)]
mod tests;

/// Every analyzer the app offers, in menu order. Add new ones here and in [`create`].
pub const KINDS: &[&str] = &[
    "Async Serial",
    "I2C",
    "SPI",
    "CAN",
    "CAN FD",
    "LIN",
    "I2S / PCM",
    "USB LS/FS",
    "I3C (SDR)",
    "1-Wire",
    "DMX-512",
    "MIDI",
    "Manchester",
    "Simple Parallel",
    "PS/2 Keyboard/Mouse",
    "SMBus",
];

pub fn create(kind: &str, nch: usize) -> Box<dyn Analyzer> {
    match kind {
        "I2C" => Box::new(I2c { sda: 2.min(nch - 1), scl: 1.min(nch - 1) }),
        "SMBus" => Box::new(I2c { sda: 2.min(nch - 1), scl: 1.min(nch - 1) }),
        "SPI" => Box::new(Spi::new(nch)),
        "CAN" => Box::new(can::Can::new(false)),
        "CAN FD" => Box::new(can::Can::new(true)),
        "LIN" => Box::new(uartish::Lin::new()),
        "I2S / PCM" => Box::new(i2s::I2s::new(nch)),
        "USB LS/FS" => Box::new(usb::Usb::new(nch)),
        "I3C (SDR)" => Box::new(i3c::I3c::new(nch)),
        "1-Wire" => Box::new(onewire::OneWire { ch: 0 }),
        "DMX-512" => Box::new(uartish::Dmx { ch: 0 }),
        "MIDI" => Box::new(uartish::Midi { ch: 0 }),
        "Manchester" => Box::new(manchester::Manchester::new()),
        "Simple Parallel" => Box::new(parallel::Parallel::new(nch)),
        "PS/2 Keyboard/Mouse" => Box::new(ps2::Ps2::new(nch)),
        _ => Box::new(Serial::new()),
    }
}

pub(crate) fn channel_combo(ui: &mut egui::Ui, label: &str, v: &mut usize, names: &[String], optional: bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        let text = if optional && *v == usize::MAX { "None".to_string() } else { names.get(*v).cloned().unwrap_or_default() };
        egui::ComboBox::from_id_salt(label).selected_text(text).show_ui(ui, |ui| {
            if optional {
                changed |= ui.selectable_value(v, usize::MAX, "None").changed();
            }
            for (i, n) in names.iter().enumerate() {
                changed |= ui.selectable_value(v, i, n).changed();
            }
        });
    });
    changed
}

// ---------------------------------------------------------------- Async serial

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Parity {
    None,
    Even,
    Odd,
}

pub struct Serial {
    pub ch: usize,
    pub baud: u32,
    pub bits: u32,
    pub stop_bits: f32,
    pub parity: Parity,
    pub msb_first: bool,
    pub inverted: bool,
}

impl Serial {
    pub fn new() -> Self {
        // Defaults: 9600 bit/s is estimated; 8 bits, 1 stop, no parity are the "(Standard)" labels.
        Self { ch: 0, baud: 9600, bits: 8, stop_bits: 1.0, parity: Parity::None, msb_first: false, inverted: false }
    }
}

impl Analyzer for Serial {
    fn kind(&self) -> &'static str {
        "Async Serial"
    }
    fn channels(&self) -> Vec<usize> {
        vec![self.ch]
    }
    fn settings_ui(&mut self, ui: &mut egui::Ui, names: &[String]) -> bool {
        let mut c = channel_combo(ui, "Input Channel", &mut self.ch, names, false);
        ui.horizontal(|ui| {
            ui.label("Bit Rate (Bits/s)");
            c |= ui.add(egui::DragValue::new(&mut self.baud).range(1..=100_000_000)).changed();
        });
        ui.horizontal(|ui| {
            for b in [300, 9600, 19200, 115200, 1_000_000] {
                if ui.small_button(b.to_string()).clicked() {
                    self.baud = b;
                    c = true;
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Bits per Frame");
            c |= ui.add(egui::DragValue::new(&mut self.bits).range(5..=9)).changed();
        });
        egui::ComboBox::from_label("Stop Bits")
            .selected_text(format!("{}", self.stop_bits))
            .show_ui(ui, |ui| {
                for s in [1.0, 1.5, 2.0] {
                    c |= ui.selectable_value(&mut self.stop_bits, s, format!("{s} Stop Bit(s)")).changed();
                }
            });
        egui::ComboBox::from_label("Parity Bit")
            .selected_text(match self.parity {
                Parity::None => "No Parity Bit (Standard)",
                Parity::Even => "Even Parity Bit",
                Parity::Odd => "Odd Parity Bit",
            })
            .show_ui(ui, |ui| {
                c |= ui.selectable_value(&mut self.parity, Parity::None, "No Parity Bit (Standard)").changed();
                c |= ui.selectable_value(&mut self.parity, Parity::Even, "Even Parity Bit").changed();
                c |= ui.selectable_value(&mut self.parity, Parity::Odd, "Odd Parity Bit").changed();
            });
        c |= ui.checkbox(&mut self.msb_first, "Most Significant Bit first").changed();
        c |= ui.checkbox(&mut self.inverted, "Inverted signal").changed();
        c
    }
    fn decode(&self, cap: &Capture, display: Display) -> Vec<Frame> {
        let mut out = Vec::new();
        if self.ch >= cap.num_channels() || cap.is_empty() {
            return out;
        }
        let bit = cap.sample_rate as f64 / self.baud as f64;
        if bit < 1.0 {
            return out;
        }
        let idle = !self.inverted;
        let level = |s: f64| cap.level_at(self.ch, s as u64) != self.inverted;
        let mut pos = cap.start;
        while let Some(e) = cap.next_edge(self.ch, pos) {
            if out.len() > 2_000_000 {
                break;
            }
            // Start bit = transition away from idle.
            if cap.level_at(self.ch, e) == idle {
                pos = e;
                continue;
            }
            let s0 = e as f64;
            let total_bits = 1 + self.bits + (self.parity != Parity::None) as u32;
            let frame_end = s0 + bit * (total_bits as f64 + self.stop_bits as f64);
            if frame_end as u64 >= cap.end {
                break;
            }
            let mut v = 0u32;
            for i in 0..self.bits {
                let b = level(s0 + bit * (1.5 + i as f64)) as u32;
                if self.msb_first {
                    v = (v << 1) | b;
                } else {
                    v |= b << i;
                }
            }
            let mut error = None;
            if self.parity != Parity::None {
                let p = level(s0 + bit * (1.5 + self.bits as f64)) as u32;
                let ones = v.count_ones() + p;
                let ok = if self.parity == Parity::Even { ones % 2 == 0 } else { ones % 2 == 1 };
                if !ok {
                    error = Some("parity error");
                }
            }
            let stop_at = s0 + bit * (total_bits as f64 + 0.5);
            if !level(stop_at) {
                error = Some(if error.is_some() { "framing error & parity error" } else { "framing error" });
            }
            let mut text = display.fmt(v, self.bits);
            if let Some(err) = error {
                text = format!("{text} ({err})");
            }
            out.push(Frame {
                start: e,
                end: (s0 + bit * total_bits as f64) as u64,
                channel: self.ch,
                kind: "data",
                value: Some(v),
                text,
                error: error.is_some(),
            });
            pos = stop_at as u64;
        }
        out
    }
}

// ---------------------------------------------------------------- I2C

pub struct I2c {
    pub sda: usize,
    pub scl: usize,
}

impl Analyzer for I2c {
    fn kind(&self) -> &'static str {
        "I2C"
    }
    fn channels(&self) -> Vec<usize> {
        vec![self.sda, self.scl]
    }
    fn settings_ui(&mut self, ui: &mut egui::Ui, names: &[String]) -> bool {
        let mut c = channel_combo(ui, "SDA", &mut self.sda, names, false);
        c |= channel_combo(ui, "SCL", &mut self.scl, names, false);
        if self.sda == self.scl {
            ui.colored_label(crate::theme::NEGATIVE, "SDA and SCL can't be assigned to the same input.");
        }
        c
    }
    fn csv_header(&self) -> &'static str {
        "Time [s],Packet ID,Address,Data,Read/Write,ACK/NAK"
    }
    fn decode(&self, cap: &Capture, display: Display) -> Vec<Frame> {
        let mut out = Vec::new();
        let n = cap.num_channels();
        if self.sda >= n || self.scl >= n || self.sda == self.scl || cap.is_empty() {
            return out;
        }
        // Merge SDA and SCL edges in time order.
        let (a, b) = (&cap.channels[self.sda].edges, &cap.channels[self.scl].edges);
        let (mut i, mut j) = (0, 0);
        let mut in_frame = false;
        let mut bits: Vec<(u64, bool)> = Vec::new();
        let mut first_byte = false;
        let mut read = false;
        while i < a.len() || j < b.len() {
            let take_sda = j >= b.len() || (i < a.len() && a[i] < b[j]);
            if take_sda {
                let e = a[i];
                i += 1;
                if cap.level_at(self.scl, e) {
                    let sda = cap.level_at(self.sda, e);
                    let kind = if sda { "stop" } else { "start" };
                    if !sda {
                        in_frame = true;
                        first_byte = true;
                        bits.clear();
                    } else {
                        in_frame = false;
                    }
                    out.push(Frame {
                        start: e,
                        end: e,
                        channel: self.sda,
                        kind,
                        value: None,
                        text: if sda { "Stop".into() } else { "Start".into() },
                        error: false,
                    });
                }
            } else {
                let e = b[j];
                j += 1;
                if in_frame && cap.level_at(self.scl, e) {
                    bits.push((e, cap.level_at(self.sda, e)));
                    if bits.len() == 9 {
                        let mut v = 0u32;
                        for (_, bit) in &bits[..8] {
                            v = (v << 1) | *bit as u32;
                        }
                        let ack = !bits[8].1;
                        let start = bits[0].0;
                        let end = cap.next_edge(self.scl, bits[8].0).unwrap_or(bits[8].0);
                        let ackt = if ack { "ACK" } else { "NAK" };
                        let (kind, text) = if first_byte {
                            read = v & 1 == 1;
                            let addr = v >> 1;
                            ("address", format!("{} {} + {}", if read { "Read" } else { "Write" }, display.fmt(addr, 7), ackt))
                        } else {
                            ("data", format!("{} + {}", display.fmt(v, 8), ackt))
                        };
                        let _ = read;
                        first_byte = false;
                        out.push(Frame { start, end, channel: self.sda, kind, value: Some(v), text, error: false });
                        bits.clear();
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

// ---------------------------------------------------------------- SPI

pub struct Spi {
    pub mosi: usize,
    pub miso: usize,
    pub clk: usize,
    pub enable: usize,
    pub cpol: bool,
    pub cpha: bool,
    pub enable_high: bool,
    pub msb_first: bool,
    pub bits: u32,
}

impl Spi {
    fn new(nch: usize) -> Self {
        let c = |x: usize| x.min(nch - 1);
        Self { mosi: c(4), miso: c(5), clk: c(3), enable: c(6), cpol: false, cpha: false, enable_high: false, msb_first: true, bits: 8 }
    }
}

impl Analyzer for Spi {
    fn kind(&self) -> &'static str {
        "SPI"
    }
    fn channels(&self) -> Vec<usize> {
        [self.mosi, self.miso, self.clk, self.enable].into_iter().filter(|&c| c != usize::MAX).collect()
    }
    fn settings_ui(&mut self, ui: &mut egui::Ui, names: &[String]) -> bool {
        let mut c = channel_combo(ui, "MOSI", &mut self.mosi, names, true);
        c |= channel_combo(ui, "MISO", &mut self.miso, names, true);
        c |= channel_combo(ui, "Clock", &mut self.clk, names, false);
        c |= channel_combo(ui, "Enable", &mut self.enable, names, true);
        c |= ui.checkbox(&mut self.msb_first, "Most Significant Bit first (Standard)").changed();
        ui.horizontal(|ui| {
            ui.label("Bits per Transfer");
            c |= ui.add(egui::DragValue::new(&mut self.bits).range(1..=32)).changed();
        });
        c |= ui.checkbox(&mut self.cpol, "Clock is High when inactive (CPOL = 1)").changed();
        c |= ui.checkbox(&mut self.cpha, "Data is Valid on Clock Trailing Edge (CPHA = 1)").changed();
        c |= ui.checkbox(&mut self.enable_high, "Enable line is Active High").changed();
        c
    }
    fn decode(&self, cap: &Capture, display: Display) -> Vec<Frame> {
        let mut out = Vec::new();
        let n = cap.num_channels();
        if self.clk >= n || cap.is_empty() {
            return out;
        }
        let active = |s: u64| self.enable == usize::MAX || self.enable >= n || cap.level_at(self.enable, s) == self.enable_high;
        // Leading edge: CPOL 0 → rising. Sample on leading edge when CPHA = 0, trailing otherwise.
        let sample_rising = self.cpol == self.cpha;
        let mut bits: Vec<(u64, bool, bool)> = Vec::new();
        let mut last_edge_enable_state = false;
        for &e in &cap.channels[self.clk].edges {
            let en = active(e);
            if !en {
                if last_edge_enable_state {
                    bits.clear();
                }
                last_edge_enable_state = false;
                continue;
            }
            if !last_edge_enable_state {
                bits.clear();
            }
            last_edge_enable_state = true;
            if cap.level_at(self.clk, e) != sample_rising {
                continue;
            }
            let mo = self.mosi < n && cap.level_at(self.mosi, e);
            let mi = self.miso < n && cap.level_at(self.miso, e);
            bits.push((e, mo, mi));
            if bits.len() as u32 == self.bits {
                let pack = |sel: fn(&(u64, bool, bool)) -> bool| {
                    let mut v = 0u32;
                    for (k, b) in bits.iter().enumerate() {
                        if self.msb_first {
                            v = (v << 1) | sel(b) as u32;
                        } else {
                            v |= (sel(b) as u32) << k;
                        }
                    }
                    v
                };
                // Frame spans half a bit before the first sample to half a bit after the last.
                let first = bits[0].0;
                let last = bits[bits.len() - 1].0;
                let half = if bits.len() > 1 { (last - first) / (bits.len() as u64 - 1) / 2 } else { 1 };
                let start = first.saturating_sub(half);
                let end = last + half;
                for (ch, v) in [(self.mosi, pack(|b| b.1)), (self.miso, pack(|b| b.2))] {
                    if ch < n {
                        out.push(Frame { start, end, channel: ch, kind: "data", value: Some(v), text: display.fmt(v, self.bits), error: false });
                    }
                }
                bits.clear();
            }
            if out.len() > 2_000_000 {
                break;
            }
        }
        out
    }
}
