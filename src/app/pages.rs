//! Header and Firmware page. Their look is carried over from CAN Bench
//! (https://github.com/clawntl/can-bench, AGPL-3.0-or-later).

use super::{App, Note, Opening, Page};
use crate::devices::fx2;
use crate::session::State;
use crate::theme;
use egui::{vec2, Color32, Margin, RichText, Stroke, Ui};

pub(super) fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(theme::CARD())
        .stroke(Stroke::new(1.0, theme::CARD_STROKE()))
        .corner_radius(8)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// Numbered heading of a card.
fn step(ui: &mut Ui, n: &str, title: &str) {
    ui.horizontal(|ui| {
        let (r, p) = ui.allocate_painter(egui::vec2(24.0, 24.0), egui::Sense::hover());
        p.circle_filled(r.rect.center(), 12.0, theme::ACCENT());
        p.text(r.rect.center(), egui::Align2::CENTER_CENTER, n, egui::FontId::proportional(14.0), Color32::WHITE);
        ui.label(RichText::new(title).strong().size(17.0).color(theme::ACCENT()));
    });
    ui.add_space(4.0);
}

impl Note {
    fn colours(self) -> (Color32, Color32) {
        match self {
            Note::Good => (theme::th(0x14692D, 0x8CE1A0), theme::th(0xDFF4E4, 0x1E3E28)),
            Note::Warn => (theme::th(0x965000, 0xFAC378), theme::th(0xFFF1DC, 0x463419)),
            Note::Bad => (theme::th(0xA01020, 0xFF9C9C), theme::th(0xFCE3E5, 0x4A2226)),
            Note::Info => (theme::th(0x28468C, 0x96B9F5), theme::th(0xE4ECFC, 0x23304B)),
        }
    }
}

/// A small coloured pill.
pub(super) fn chip(ui: &mut Ui, text: &str, note: Note) {
    let (fg, bg) = note.colours();
    egui::Frame::new().fill(bg).corner_radius(10).inner_margin(Margin::symmetric(8, 2)).show(ui, |ui| ui.label(RichText::new(text).color(fg)));
}

/// A full-width coloured note.
pub(super) fn banner(ui: &mut Ui, text: &str, note: Note) {
    let (fg, bg) = note.colours();
    egui::Frame::new().fill(bg).corner_radius(6).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(text).color(fg));
    });
}

impl App {
    pub(super) fn header(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        egui::Panel::top("header").frame(egui::Frame::new().fill(theme::HEADER).inner_margin(Margin::symmetric(12, 8))).show(ui, |ui| {
            ui.horizontal(|ui| {
                let logo = self.logo_texture();
                egui::Frame::new().fill(theme::HEADER_ICON).corner_radius(8).inner_margin(Margin::same(2)).show(ui, |ui| {
                    ui.image((logo.id(), vec2(28.0, 28.0)));
                });
                ui.label(RichText::new("Open Logic").size(20.0).strong().color(Color32::WHITE));
                ui.add_space(24.0);
                for (p, name) in [(Page::Capture, "Logic Analyser"), (Page::Analysers, "Analysers"), (Page::Firmware, "⬆  Device & Firmware")] {
                    let on = self.page == p;
                    let b = egui::Button::new(RichText::new(name).color(if on { theme::HEADER_ON_TEXT } else { Color32::WHITE }))
                        .fill(if on { theme::HEADER_ON } else { theme::HEADER_BUTTON });
                    if ui.add(b).clicked() {
                        self.page = p;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.update_button(ui);
                    ui.add_space(8.0);
                    let dark = theme::is_dark();
                    let b = egui::Button::new(RichText::new(if dark { "☀  Light mode" } else { "🌙  Dark mode" }).color(Color32::WHITE))
                        .fill(theme::HEADER_BUTTON)
                        .stroke(Stroke::new(1.0, theme::HEADER_STROKE));
                    if ui.add(b).on_hover_text("Switch between light and dark colours").clicked() {
                        theme::apply(&ctx, !dark);
                        theme::save_dark(!dark);
                    }
                    ui.add_space(12.0);
                    let (green, amber, grey, red) = (
                        Color32::from_rgb(110, 230, 120),
                        Color32::from_rgb(250, 200, 80),
                        Color32::from_rgb(190, 190, 200),
                        Color32::from_rgb(255, 130, 130),
                    );
                    let failed = matches!(self.runner.shared.lock().unwrap().state, State::Failed(_)) || self.device_error.is_some();
                    let (txt, col) = if self.runner.is_running() {
                        ("Capturing", green)
                    } else if self.opening.is_some() {
                        ("Opening", amber)
                    } else if failed {
                        ("Problem", red)
                    } else if self.device.is_some() {
                        ("Ready", green)
                    } else if self.selected.as_ref().is_some_and(|d| d.driver != "demo") {
                        ("Found", amber)
                    } else {
                        ("No analyser", grey)
                    };
                    ui.label(RichText::new(txt).color(col).strong());
                    let (dot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot.center(), 4.5, col);
                });
            });
        });
    }

    pub(super) fn firmware_page(&mut self, ui: &mut Ui) {
        let busy = self.opening.is_some() || self.runner.is_running();
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG10()).inner_margin(12)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let real = self.selected.as_ref().is_some_and(|d| d.driver == "fx2");
                let details = self.device.as_ref().map(|d| d.details()).unwrap_or_default();
                ui.columns(2, |c| {
                    card(&mut c[0], |ui| {
                        step(ui, "1", "Analyser");
                        ui.horizontal(|ui| {
                            ui.add_enabled_ui(!busy, |ui| self.device_combo(ui));
                            if ui.add_enabled(!busy, egui::Button::new("⟳  Rescan")).clicked() {
                                self.rescan();
                            }
                        });
                        if let Some(d) = &self.selected {
                            ui.label(RichText::new(&d.detail).color(theme::TEXT20()));
                        }
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if !real {
                                chip(ui, "No hardware selected", Note::Info);
                            } else if self.device.is_some() {
                                chip(ui, "Ready", Note::Good);
                            } else if self.opening.is_some() {
                                chip(ui, "Opening…", Note::Warn);
                            } else {
                                chip(ui, "Not opened yet", Note::Info);
                            }
                        });
                        if !details.is_empty() {
                            ui.add_space(6.0);
                            egui::Grid::new("details").num_columns(2).spacing([24.0, 4.0]).show(ui, |ui| {
                                for (k, v) in &details {
                                    ui.label(RichText::new(k).color(theme::TEXT20()));
                                    ui.label(RichText::new(v).monospace());
                                    ui.end_row();
                                }
                            });
                        }
                    });
                    card(&mut c[1], |ui| {
                        step(ui, "2", "Firmware");
                        ui.horizontal(|ui| {
                            ui.label(format!("Bundled version {}.{}", fx2::BUNDLED.0, fx2::BUNDLED.1));
                            let bundled = format!("{}.{}", fx2::BUNDLED.0, fx2::BUNDLED.1);
                            match details.iter().find(|d| d.0 == "Firmware") {
                                Some((_, v)) if *v == bundled => chip(ui, "Running", Note::Good),
                                Some((_, v)) => chip(ui, &format!("Analyser has {v}"), Note::Warn),
                                None => chip(ui, "Not checked", Note::Info),
                            }
                        });
                        ui.label(RichText::new("Loaded into the chip's memory when it's needed. Unplugging clears it; nothing is written to the board's EEPROM.").color(theme::TEXT20()));
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            let b = egui::Button::new(RichText::new("⬆  Load firmware").strong().size(15.0).color(Color32::WHITE)).fill(theme::GO()).min_size(egui::vec2(160.0, 34.0));
                            if ui.add_enabled(real && !busy, b).clicked() {
                                if let Some(d) = self.selected.clone() {
                                    self.open_device(d, Opening::Firmware, true);
                                }
                            }
                            if ui.add_enabled(real && !busy, egui::Button::new("Check analyser").min_size(egui::vec2(120.0, 34.0))).clicked() {
                                if let Some(d) = self.selected.clone() {
                                    self.open_device(d, Opening::Firmware, false);
                                }
                            }
                            if self.opening.is_some() {
                                ui.spinner();
                            }
                        });
                        ui.hyperlink_to("Firmware source (AGPL-3.0)", fx2::FIRMWARE_REPO);
                    });
                });
                ui.add_space(8.0);
                if let Some(e) = &self.device_error {
                    banner(ui, e, Note::Bad);
                    ui.add_space(8.0);
                }
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Messages").strong().color(theme::ACCENT()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Clear").clicked() {
                                self.log.clear();
                            }
                        });
                    });
                    if self.log.is_empty() {
                        ui.label(RichText::new("Device and firmware messages appear here.").color(theme::TEXT30()));
                    }
                    for (n, t) in self.log.iter().rev().take(100) {
                        ui.label(RichText::new(t).color(n.colours().0));
                    }
                });
            });
        });
    }
}
