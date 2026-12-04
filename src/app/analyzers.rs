//! Analyzers page.

use super::pages::{banner, card, chip};
use super::{App, Note};
use crate::analyzers::{Instance, KINDS};
use crate::{format, theme};
use egui::RichText;
use std::sync::Arc;

impl App {
    /// Decode again: the capture changed.
    pub(super) fn decode_all(&mut self) {
        for i in 0..self.analyzers.len() {
            self.decode(i..i + 1);
        }
    }

    fn decode(&mut self, which: std::ops::Range<usize>) {
        if which.is_empty() || self.runner.is_running() {
            return; // decoded when the capture ends
        }
        let cap = Arc::new(self.runner.shared.lock().unwrap().capture.clone());
        for a in &mut self.analyzers[which] {
            let ctx = self.ctx.clone();
            a.decode(cap.clone(), move || ctx.request_repaint());
        }
    }

    pub(super) fn poll_analyzers(&mut self) {
        for a in &mut self.analyzers {
            a.poll();
        }
    }

    pub(super) fn analyzers_page(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG10()).inner_margin(12)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Analyzers").strong().size(17.0).color(theme::ACCENT()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_enabled_ui(!KINDS.is_empty(), |ui| {
                                ui.menu_button("+  Add analyzer", |ui| {
                                    for k in KINDS {
                                        if ui.button(k.name).clicked() {
                                            ui.close();
                                            self.analyzers.push(Instance::new(k));
                                            let n = self.analyzers.len();
                                            self.decode(n - 1..n);
                                        }
                                    }
                                });
                            });
                        });
                    });
                    let text = if KINDS.is_empty() { "Protocol analyzers will appear here. None are included yet." } else { "Decode the protocols in a capture." };
                    ui.label(RichText::new(text).color(theme::TEXT20()));
                });
                let (mut remove, mut changed) = (None, None);
                let (rate, start) = {
                    let g = self.runner.shared.lock().unwrap();
                    (g.capture.sample_rate as f64, g.capture.start)
                };
                for (i, a) in self.analyzers.iter_mut().enumerate() {
                    ui.add_space(8.0);
                    ui.push_id(i, |ui| {
                        card(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&a.name).strong());
                                if a.busy() {
                                    ui.spinner();
                                } else {
                                    chip(ui, &format!("{} results", a.frames.len()), Note::Info);
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.button("Remove").clicked() {
                                        remove = Some(i);
                                    }
                                });
                            });
                            if a.analyzer.settings_ui(ui, &self.names) {
                                changed = Some(i);
                            }
                            if let Some(e) = &a.error {
                                banner(ui, e, Note::Bad);
                            }
                            let h = ui.text_style_height(&egui::TextStyle::Body);
                            egui::ScrollArea::vertical().max_height(300.0).show_rows(ui, h, a.frames.len(), |ui, rows| {
                                for f in &a.frames[rows] {
                                    ui.horizontal(|ui| {
                                        let t = f.start.saturating_sub(start) as f64 / rate;
                                        ui.label(RichText::new(format::time(t)).color(theme::TEXT20()));
                                        ui.label(RichText::new(format::time((f.end - f.start) as f64 / rate)).color(theme::TEXT30()));
                                        ui.label(RichText::new(&f.text).color(if f.error { theme::NEGATIVE() } else { theme::TEXT10() }));
                                    });
                                }
                            });
                        });
                    });
                }
                if let Some(i) = changed {
                    self.decode(i..i + 1);
                }
                if let Some(i) = remove {
                    self.analyzers.remove(i);
                }
            });
        });
    }
}
