//! Helpers shared by several analysers.

pub use super::signal::{Signal, Stop, R};
pub use super::{frame, Decoder};
pub use serde::{Deserialize, Serialize};

use crate::look::{self, Tone};
use eframe::egui;
use std::ops::RangeInclusive;
use tidy_ui::Choice;

/// Of the controls, so that they line up.
const WIDTH: f32 = 150.0;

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
        let mut all: Vec<Choice<Option<usize>>> = names.iter().enumerate().map(|(i, n)| Choice::new(Some(i), n)).collect();
        if optional {
            all.insert(0, Choice::new(None, "None"));
        }
        tidy_ui::row(ui, label, "", |ui| *changed |= look::long_choice(ui, label, v, &all, WIDTH));
    }
    /// Bit rate, with buttons for common ones.
    pub fn rate(&mut self, label: &str, v: &mut u32, range: RangeInclusive<u32>, presets: &[u32]) {
        let Self::Ui { ui, changed, .. } = self else {
            *v = (*v).clamp(*range.start(), *range.end());
            return;
        };
        let before = *v;
        tidy_ui::row(ui, label, "", |ui| look::number(ui, egui::DragValue::new(v).range(range).speed(100).suffix(" bit/s"), WIDTH));
        if !presets.is_empty() {
            let names: Vec<String> = presets
                .iter()
                .map(|p| match *p {
                    p if p >= 1_000_000 && p % 1_000_000 == 0 => format!("{}M", p / 1_000_000),
                    p if p >= 1000 && p % 1000 == 0 => format!("{}k", p / 1000),
                    p => p.to_string(),
                })
                .collect();
            let all: Vec<(u32, &str)> = presets.iter().copied().zip(names.iter().map(String::as_str)).collect();
            tidy_ui::segments(ui, v, &all);
            ui.add_space(4.0);
        }
        *changed |= *v != before;
    }
    pub fn number(&mut self, label: &str, v: &mut u32, range: RangeInclusive<u32>, suffix: &str) {
        let Self::Ui { ui, changed, .. } = self else {
            *v = (*v).clamp(*range.start(), *range.end());
            return;
        };
        tidy_ui::row(ui, label, "", |ui| *changed |= look::number(ui, egui::DragValue::new(v).range(range).suffix(suffix), 100.0).changed());
    }
    /// One of a few choices.
    pub fn choice<T: PartialEq + Copy>(&mut self, label: &str, v: &mut T, options: &[(T, &str)]) {
        let Self::Ui { ui, changed, .. } = self else {
            if !options.iter().any(|o| o.0 == *v) {
                *v = options[0].0;
            }
            return;
        };
        // side by side if they are short, otherwise a list
        let letters: usize = options.iter().map(|o| o.1.chars().count()).sum();
        let short = options.len() <= 3 && letters <= 12;
        tidy_ui::row(ui, label, "", |ui| {
            *changed |= if short {
                tidy_ui::segments(ui, v, options)
            } else {
                let all: Vec<Choice<T>> = options.iter().map(|o| Choice::new(o.0, o.1)).collect();
                look::long_choice(ui, label, v, &all, WIDTH)
            };
        });
    }
    pub fn msb_first(&mut self, v: &mut bool) {
        self.choice("Bit order", v, &[(false, "LSB first"), (true, "MSB first")]);
    }
    pub fn note(&mut self, text: &str) {
        if let Self::Ui { ui, .. } = self {
            look::small(ui, text, Tone::Dim);
        }
    }
    pub fn warn(&mut self, text: &str) {
        if let Self::Ui { ui, .. } = self {
            look::small(ui, text, Tone::Error);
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
    (0..n).map(move |i| v >> (i & 63) & 1 == 1)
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
