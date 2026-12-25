//! What is next to the graph: how to capture, and what was measured.

use super::App;
use crate::capture::{Capture, TriggerKind};
use crate::devices::DeviceInfo;
use crate::look::{self, Mark, Tone};
use crate::{format, ink};
use eframe::egui::{self, Ui};
use tidy_ui::{Button, Choice, Glyph, Theme};

impl App {
    /// The list of analysers, and a button to look again.
    pub(super) fn device_choice(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let list = self.device_list.clone();
            let choices: Vec<Choice<Option<DeviceInfo>>> = list.iter().map(|d| Choice::new(Some(d.clone()), &d.name)).collect();
            let mut chosen = self.selected.clone();
            if look::long_choice(ui, "Analyser", &mut chosen, &choices, ui.available_width() - 36.0) {
                self.selected = chosen;
                self.device = None;
                self.device_error = None;
            }
            if look::tool(ui, Glyph::Reset, "Look for analysers again").clicked() {
                self.rescan();
            }
        });
        if let Some(d) = &self.selected {
            look::small(ui, &d.detail, Tone::Dim);
        }
    }

    pub(super) fn setup_panel(&mut self, ui: &mut Ui) {
        if let Some(e) = &self.device_error {
            look::banner(ui, e, Tone::Error);
            ui.add_space(4.0);
        }
        let free = !self.runner.is_running() && self.opening.is_none();
        ui.add_enabled_ui(free, |ui| {
            tidy_ui::card(ui, None, |ui| {
                ui.add_space(4.0);
                self.device_choice(ui);
                tidy_ui::row(ui, "Sample rate", "", |ui| {
                    let names: Vec<String> = self.rates.iter().map(|r| format::rate(*r)).collect();
                    let choices: Vec<Choice<u64>> = self.rates.iter().zip(&names).map(|(r, n)| Choice::new(*r, n)).collect();
                    look::long_choice(ui, "Sample rate", &mut self.rate, &choices, 120.0);
                });
            });
            tidy_ui::card(ui, Some("What to record"), |ui| {
                ui.add_space(4.0);
                tidy_ui::segments(ui, &mut self.mode_idx, &[(0, "Looping"), (1, "Timer"), (2, "Trigger")]);
                let seconds = |ui: &mut Ui, name: &str, hint: &str, v: &mut f64, range: std::ops::RangeInclusive<f64>, speed: f64| {
                    tidy_ui::row(ui, name, hint, |ui| look::number(ui, egui::DragValue::new(v).range(range).speed(speed).max_decimals(4).suffix(" s"), 84.0));
                };
                match self.mode_idx {
                    0 => seconds(ui, "Keep the last", "It records until you stop it", &mut self.buffer_s, 0.01..=60.0, 0.05),
                    1 => seconds(ui, "Record for", "Then it stops by itself", &mut self.duration_s, 0.001..=600.0, 0.05),
                    _ => {
                        tidy_ui::row(ui, "Wait for", "", |ui| {
                            let choices: Vec<Choice<usize>> = self.names.iter().enumerate().map(|(i, n)| Choice::new(i, n)).collect();
                            look::long_choice(ui, "Channel to wait for", &mut self.trig_ch, &choices, 150.0);
                        });
                        let kinds = TriggerKind::ALL.map(|k| (k, k.label()));
                        tidy_ui::segments(ui, &mut self.trig_kind, &kinds);
                        seconds(ui, "Record after it", "", &mut self.after_s, 0.0001..=600.0, 0.01);
                        tidy_ui::rule(ui);
                        seconds(ui, "Keep before it", "", &mut self.pre_s, 0.0..=10.0, 0.01);
                    }
                }
            });
        });
        tidy_ui::card(ui, Some("Channels"), |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.add_space(2.0);
            for i in 0..self.names.len() {
                ui.horizontal(|ui| {
                    look::badge(ui, &(i + self.first_ch).to_string(), ink::tag(i), ink::on_tag());
                    let room = ui.available_width() - 48.0 - 16.0;
                    tidy_ui::text_field(ui, &mut self.names[i], "Name", room);
                    let mut shown = !self.hidden[i];
                    let name = format!("Show {}", self.names[i]);
                    if tidy_ui::switch(ui, &name, &mut shown).on_hover_text(&name).changed() {
                        self.hidden[i] = !shown;
                    }
                });
            }
            ui.add_space(2.0);
        });
    }

    pub(super) fn measure_panel(&mut self, ui: &mut Ui) {
        let reference = self.reference_time();
        let mut clear = false;
        tidy_ui::card(ui, Some("Markers"), |ui| {
            for (i, name) in ["A1", "A2"].into_iter().enumerate() {
                tidy_ui::row(ui, name, "", |ui| {
                    let placing = self.placing_marker == Some(i);
                    let text = if placing { "Click in the graph" } else { "Place" };
                    if tidy_ui::button(ui, text, Button::Normal).clicked() {
                        self.placing_marker = (!placing).then_some(i);
                    }
                    ui.add_space(6.0);
                    Self::moment(ui, self.markers[i].map(|t| t - reference));
                });
                tidy_ui::rule(ui);
            }
            let between = if let [Some(a), Some(b)] = self.markers { Some((b - a).abs()) } else { None };
            let hint = between.filter(|d| *d > 0.0).map(|d| format!("{} if it is a period", format::freq(1.0 / d))).unwrap_or_default();
            tidy_ui::row(ui, "Between them", &hint, |ui| {
                if self.markers.iter().any(Option::is_some) {
                    clear = look::mark(ui, Mark::Close, "Remove the markers").clicked();
                }
                Self::moment(ui, between);
            });
        });
        if clear {
            self.markers = [None, None];
        }
        tidy_ui::title(ui, "Ranges");
        if self.ranges.is_empty() {
            tidy_ui::note(ui, "Hold Shift and drag across the graph to measure a range.");
        }
        let t = Theme::of(ui.ctx());
        let shared = self.runner.shared.clone();
        let g = shared.lock().unwrap();
        let cap = &g.capture;
        let rate = cap.sample_rate as f64;
        let mut remove = None;
        for (ri, m) in self.ranges.iter().enumerate() {
            let (a, b) = (m.a.min(m.b), m.a.max(m.b));
            tidy_ui::card(ui, None, |ui| {
                ui.horizontal(|ui| {
                    look::dot(ui, ink::range(m.colour));
                    look::strong(ui, &format::time(b - a));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if look::mark(ui, Mark::Close, "Remove this range").clicked() {
                            remove = Some(ri);
                        }
                    });
                });
                let (from, to) = ((a * rate).max(0.0) as u64, (b * rate).max(0.0) as u64);
                for ch in (0..cap.num_channels()).filter(|c| !self.hidden.get(*c).copied().unwrap_or(false)) {
                    let st = range_stats(cap, ch, from, to);
                    let mut what = vec![format!("{} edges", st.edges)];
                    what.extend(st.freq.map(format::freq));
                    what.extend(st.duty.map(|d| format!("{:.1} % high", d * 100.0)));
                    if let (Some(low), Some(high)) = (st.min_pulse, st.max_pulse) {
                        what.push(format!("pulses {} to {}", format::time(low / rate), format::time(high / rate)));
                    }
                    ui.horizontal_top(|ui| {
                        look::small_dot(ui, Some(ink::channel(&t, ch)));
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            look::small(ui, &self.names[ch], Tone::Plain);
                            look::small(ui, &what.join(", "), Tone::Dim);
                        });
                    });
                }
                ui.add_space(4.0);
            });
        }
        if let Some(i) = remove {
            self.ranges.remove(i);
        }
    }
}

struct RangeStats {
    edges: usize,
    freq: Option<f64>,
    duty: Option<f64>,
    min_pulse: Option<f64>,
    max_pulse: Option<f64>,
}

fn range_stats(cap: &Capture, ch: usize, a: u64, b: u64) -> RangeStats {
    let e = cap.edges_in(ch, a, b);
    let rate = cap.sample_rate as f64;
    let mut st = RangeStats { edges: e.len(), freq: None, duty: None, min_pulse: None, max_pulse: None };
    if e.len() >= 3 {
        let n_periods = (e.len() - 1) / 2;
        let span = (e[n_periods * 2] - e[0]) as f64;
        if span > 0.0 {
            st.freq = Some(n_periods as f64 * rate / span);
        }
        let (mut high, mut total, mut mn, mut mx) = (0u64, 0u64, u64::MAX, 0u64);
        for w in e.windows(2) {
            let d = w[1] - w[0];
            mn = mn.min(d);
            mx = mx.max(d);
            total += d;
            if cap.level_at(ch, w[0]) {
                high += d;
            }
        }
        if total > 0 {
            st.duty = Some(high as f64 / total as f64);
        }
        st.min_pulse = Some(mn as f64);
        st.max_pulse = Some(mx as f64);
    }
    st
}

