//! Helpers shared by several analysers.

pub use super::signal::{Signal, Stop, R};
pub use super::{frame, Decoder};
pub use serde::{Deserialize, Serialize};

use crate::theme;
use std::ops::RangeInclusive;

/// An analyser's settings, listed once: for the editor, and to bring saved ones into range.
pub enum Fields<'a> {
    Ui { ui: &'a mut egui::Ui, names: &'a [String], changed: bool },
    Tidy,
}

impl Fields<'_> {
    pub fn channel(&mut self, label: &str, v: &mut usize) {
        let mut o = Some(*v);
        self.pick(label, &mut o, false);
        *v = o.unwrap_or(*v);
    }
    /// Channel that may be "None".
    pub fn optional(&mut self, label: &str, v: &mut Option<usize>) {
        self.pick(label, v, true);
    }
    fn pick(&mut self, label: &str, v: &mut Option<usize>, optional: bool) {
        let Self::Ui { ui, names, changed } = self else { return };
        let before = *v;
        ui.label(label);
        let text = v.map(|v| names.get(v).map(|s| s.as_str()).unwrap_or("?")).unwrap_or("None");
        egui::ComboBox::from_id_salt(label).selected_text(text).show_ui(ui, |ui| {
            if optional {
                ui.selectable_value(v, None, "None");
            }
            for (i, n) in names.iter().enumerate() {
                // two channels may have the same name
                ui.push_id(i, |ui| ui.selectable_value(v, Some(i), n));
            }
        });
        ui.end_row();
        *changed |= *v != before;
    }
    /// Bit rate, with buttons for common ones.
    pub fn rate(&mut self, label: &str, v: &mut u32, range: RangeInclusive<u32>, presets: &[u32]) {
        let Self::Ui { ui, changed, .. } = self else {
            *v = (*v).clamp(*range.start(), *range.end());
            return;
        };
        let before = *v;
        ui.label(label);
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(v).range(range).speed(100).suffix(" bit/s"));
            for &p in presets {
                let t = match p {
                    p if p >= 1_000_000 && p % 1_000_000 == 0 => format!("{}M", p / 1_000_000),
                    p if p >= 1000 && p % 1000 == 0 => format!("{}k", p / 1000),
                    p => p.to_string(),
                };
                if ui.small_button(t).clicked() {
                    *v = p;
                }
            }
        });
        ui.end_row();
        *changed |= *v != before;
    }
    pub fn number(&mut self, label: &str, v: &mut u32, range: RangeInclusive<u32>, suffix: &str) {
        let Self::Ui { ui, changed, .. } = self else {
            *v = (*v).clamp(*range.start(), *range.end());
            return;
        };
        ui.label(label);
        *changed |= ui.add(egui::DragValue::new(v).range(range).suffix(suffix)).changed();
        ui.end_row();
    }
    /// One of a few choices.
    pub fn choice<T: PartialEq + Copy>(&mut self, label: &str, v: &mut T, options: &[(T, &str)]) {
        let Self::Ui { ui, changed, .. } = self else {
            if !options.iter().any(|o| o.0 == *v) {
                *v = options[0].0;
            }
            return;
        };
        let before = *v;
        ui.label(label);
        if options.len() > 5 {
            let now = options.iter().find(|o| o.0 == *v).map(|o| o.1).unwrap_or("");
            egui::ComboBox::from_id_salt(label).selected_text(now).show_ui(ui, |ui| {
                for &(o, name) in options {
                    ui.selectable_value(v, o, name);
                }
            });
        } else {
            ui.horizontal(|ui| {
                for &(o, name) in options {
                    ui.selectable_value(v, o, name);
                }
            });
        }
        ui.end_row();
        *changed |= *v != before;
    }
    pub fn msb_first(&mut self, v: &mut bool) {
        self.choice("Bit order", v, &[(false, "LSB first"), (true, "MSB first")]);
    }
    pub fn note(&mut self, text: &str) {
        if let Self::Ui { ui, .. } = self {
            ui.label("");
            ui.colored_label(theme::TEXT20(), text);
            ui.end_row();
        }
    }
    pub fn warn(&mut self, text: &str) {
        if let Self::Ui { ui, .. } = self {
            ui.label("");
            ui.colored_label(theme::NEGATIVE(), text);
            ui.end_row();
        }
    }
}

pub fn config<T>(text: &str) -> R<T> {
    Err(Stop::Config(text.into()))
}

/// Two channels that must not be the same one.
pub fn distinct(channels: &[usize]) -> R<()> {
    for (i, c) in channels.iter().enumerate() {
        if channels[..i].contains(c) {
            return config("The same channel is chosen twice.");
        }
    }
    Ok(())
}

/// CRC with an MSB-first shift register, one bit at a time.
pub fn crc(bits: &[bool], poly: u32, width: u32, init: u32) -> u32 {
    let mask = if width == 32 { u32::MAX } else { (1u32 << width) - 1 };
    let mut crc = init & mask;
    for &b in bits {
        let top = (crc >> (width - 1)) & 1 == 1;
        crc = (crc << 1) & mask;
        if top ^ b {
            crc ^= poly;
        }
    }
    crc & mask
}

/// The bits of a number, the lowest first.
pub fn lsb(v: u64, n: u32) -> impl Iterator<Item = bool> {
    (0..n).map(move |i| v >> i & 1 == 1)
}
/// The bits of a number, the highest first.
pub fn msb(v: u64, n: u32) -> impl Iterator<Item = bool> {
    (0..n).rev().map(move |i| v >> i & 1 == 1)
}
pub fn from_lsb(bits: &[bool]) -> u64 {
    bits.iter().take(64).enumerate().fold(0, |v, (i, &b)| v | (b as u64) << i)
}
pub fn from_msb(bits: &[bool]) -> u64 {
    bits.iter().fold(0, |v, &b| v << 1 | b as u64)
}
pub fn bits_of(bits: &[bool], msb_first: bool) -> u64 {
    if msb_first { from_msb(bits) } else { from_lsb(bits) }
}

/// Names of numbers that have one.
pub fn name_of(v: u64, names: &'static [(u64, &'static str)]) -> Option<&'static str> {
    names.iter().find(|n| n.0 == v).map(|n| n.1)
}

/// A pulse: the line at its active level.
#[derive(Clone, Copy)]
pub struct Pulse {
    pub start: u64,
    pub end: u64,
}
impl Pulse {
    pub fn len(&self) -> f64 {
        (self.end - self.start) as f64
    }
}

/// Next pulse that starts after `s`.
pub fn pulse(sig: &mut Signal, ch: usize, s: u64, active: bool) -> R<Pulse> {
    let start = sig.edge_to(ch, s, active)?;
    let end = sig.next_edge(ch, start)?;
    Ok(Pulse { start, end })
}
/// Next pulse, if it starts within `limit`.
pub fn pulse_until(sig: &mut Signal, ch: usize, s: u64, active: bool, limit: u64) -> R<Option<Pulse>> {
    let mut e = match sig.edge_until(ch, s, limit)? {
        Some(e) => e,
        None => return Ok(None),
    };
    if sig.level(ch, e)? != active {
        e = match sig.edge_until(ch, e, limit)? {
            Some(e) => e,
            None => return Ok(None),
        };
    }
    let end = sig.next_edge(ch, e)?;
    Ok(Some(Pulse { start: e, end }))
}

/// Within a fraction of the length expected.
pub fn near(v: f64, want: f64, tolerance: f64) -> bool {
    (v - want).abs() <= want * tolerance
}
