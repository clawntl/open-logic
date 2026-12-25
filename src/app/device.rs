//! Device page: the analyser, and the firmware that is loaded into it.

use super::{App, Note, Opening};
use crate::devices::fx2;
use crate::ink;
use crate::look::{self, Tone};
use eframe::egui::{self, pos2, vec2, Align2, Rect, Stroke, StrokeKind, Ui};
use tidy_ui::theme::{regular, semibold};
use tidy_ui::{size, Button, Glyph, Theme};

impl Note {
    fn tone(self) -> Tone {
        match self {
            Note::Info => Tone::Dim,
            Note::Good => Tone::Good,
            Note::Warn => Tone::Warning,
            Note::Bad => Tone::Error,
        }
    }
}

impl App {
    pub(super) fn device_page(&mut self, ui: &mut Ui) {
        tidy_ui::heading(ui, "Device", "The analyser, and the firmware it gets when it is needed.");
        let area = ui.available_rect_before_wrap();
        let below = if self.log_open { 200.0 } else { 34.0 };
        let split = area.bottom() - below;
        let top = &mut ui.new_child(egui::UiBuilder::new().id_salt("device").max_rect(area.with_max_y(split - 10.0)));
        let (names, hidden, first, there) = (self.names.clone(), self.hidden.clone(), self.first_ch, self.selected.as_ref().is_some_and(|d| d.driver != "demo"));
        let title = self.selected.as_ref().map(|d| d.name.clone()).unwrap_or_else(|| "No analyser".into());
        tidy_ui::beside(top, 380.0, |ui, r| picture(ui, r, &title, &names, &hidden, first, there), |ui| self.device_card(ui));
        let bottom = &mut ui.new_child(egui::UiBuilder::new().id_salt("messages").max_rect(area.with_min_y(split)));
        self.messages(bottom);
        ui.advance_cursor_after_rect(area);
    }

    fn device_card(&mut self, ui: &mut Ui) {
        let free = self.opening.is_none() && !self.runner.is_running();
        let real = self.selected.as_ref().is_some_and(|d| d.driver == "fx2");
        let details = self.device.as_ref().map(|d| d.details()).unwrap_or_default();
        ui.add_enabled_ui(free, |ui| self.device_choice(ui));
        ui.add_space(6.0);
        if let Some(e) = &self.device_error {
            look::banner(ui, e, Tone::Error);
            ui.add_space(4.0);
        }
        let t = Theme::of(ui.ctx());
        tidy_ui::row(ui, "State", "", |ui| {
            let (word, colour) = if !real {
                ("Simulated", t.dim)
            } else if self.device.is_some() || self.runner.is_running() {
                ("Ready", t.good)
            } else if self.opening.is_some() {
                ("Opening", t.warning)
            } else {
                ("Not opened yet", t.dim)
            };
            look::state(ui, word, colour);
        });
        let bundled = format!("{}.{}", fx2::BUNDLED.0, fx2::BUNDLED.1);
        for (name, value) in &details {
            tidy_ui::rule(ui);
            let old = name == "Firmware" && *value != bundled;
            let hint = if old { format!("This version of Open Logic brings {bundled}") } else { String::new() };
            tidy_ui::row(ui, name, &hint, |ui| look::text(ui, value, if old { Tone::Warning } else { Tone::Plain }));
        }
        ui.add_space(8.0);
        tidy_ui::title(ui, "Firmware");
        tidy_ui::note(ui, &format!("Open Logic brings version {bundled} and loads it into the chip's memory by itself. Unplugging clears it. Nothing is written to the board's EEPROM."));
        ui.add_space(8.0);
        let mut open = None;
        ui.horizontal(|ui| {
            ui.add_enabled_ui(real && free, |ui| {
                if tidy_ui::icon_button(ui, Glyph::Download, "Load it again", Button::Normal).clicked() {
                    open = Some(true);
                }
                if tidy_ui::button(ui, "Check the analyser", Button::Primary).clicked() {
                    open = Some(false);
                }
            });
            if self.opening.is_some() {
                ui.spinner();
            }
        });
        if let (Some(reload), Some(d)) = (open, self.selected.clone()) {
            self.open_device(d, Opening::Firmware, reload);
        }
        ui.add_space(4.0);
        if tidy_ui::button(ui, "Source of the firmware", Button::Quiet).clicked() {
            self.browse(fx2::FIRMWARE_REPO);
        }
    }

    /// The latest message in a line, or all of them.
    fn messages(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let name = if self.log_open { "Hide the messages" } else { "Show all messages" };
                if tidy_ui::button(ui, name, Button::Quiet).clicked() {
                    self.log_open = !self.log_open;
                }
                if self.log_open && tidy_ui::button_enabled(ui, !self.log.is_empty(), "Clear", Button::Quiet).clicked() {
                    self.log.clear();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| match self.log.last() {
                    Some((note, text)) if !self.log_open => {
                        look::small_dot(ui, Some(note.tone().ink(&Theme::of(ui.ctx()))));
                        look::log_line(ui, text, Tone::Dim.ink(&Theme::of(ui.ctx())));
                    }
                    _ => {
                        look::text(ui, if self.log_open { "Messages" } else { "No messages" }, Tone::Dim);
                    }
                });
            });
        });
        if self.log_open {
            let t = Theme::of(ui.ctx());
            look::well(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("messages").auto_shrink(false).stick_to_bottom(true).show(ui, |ui| {
                    for (note, text) in &self.log {
                        ui.horizontal(|ui| {
                            look::small_dot(ui, Some(note.tone().ink(&t)));
                            look::text(ui, text, Tone::Plain);
                        });
                    }
                });
            });
        }
    }
}

/// The analyser with a lead for each channel, in its colour and with its name.
fn picture(ui: &mut Ui, area: Rect, title: &str, names: &[String], hidden: &[bool], first: usize, there: bool) {
    let t = Theme::of(ui.ctx());
    let wide = area.width().min(620.0);
    let high = (area.height() - 20.0).min(names.len() as f32 * 46.0);
    let all = Rect::from_center_size(area.center(), vec2(wide, high));
    let p = ui.painter_at(area);
    let step = high / names.len().max(1) as f32;
    let body = Rect::from_min_max(pos2(all.right() - wide * 0.40, all.center().y - 95.0), pos2(all.right() - wide * 0.06, all.center().y + 95.0));
    // to the computer
    let cable = Stroke::new(7.0, if there { t.control } else { t.rule });
    p.line_segment([body.right_center(), pos2(all.right() + 200.0, body.center().y)], cable);
    p.rect_filled(Rect::from_center_size(body.right_center() + vec2(9.0, 0.0), vec2(20.0, 26.0)), 4.0, t.control);
    let pin = |i: usize| pos2(body.left(), egui::lerp(body.top() + 26.0..=body.bottom() - 26.0, i as f32 / (names.len().max(2) - 1) as f32));
    let end = all.left() + wide * 0.34;
    for (i, name) in names.iter().enumerate() {
        let off = hidden.get(i).copied().unwrap_or(false);
        let pale = |c: egui::Color32| if off { c.gamma_multiply(0.35) } else { c };
        let y = all.top() + (i as f32 + 0.5) * step;
        let (a, b) = (pos2(end, y), pin(i));
        let bend = (b.x - a.x) * 0.5;
        let curve = egui::epaint::CubicBezierShape::from_points_stroke([a, a + vec2(bend, 0.0), b - vec2(bend, 0.0), b], false, egui::Color32::TRANSPARENT, Stroke::new(2.5, pale(ink::channel(&t, i))));
        p.add(curve);
        let tag = Rect::from_center_size(a, vec2(24.0, 24.0));
        p.rect_filled(tag, 6.0, pale(ink::tag(i)));
        p.text(tag.center(), Align2::CENTER_CENTER, (i + first).to_string(), semibold(size::BODY), ink::on_tag());
        p.text(tag.left_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, name, regular(size::BODY), pale(t.text));
    }
    p.add(t.plate_shadow().as_shape(body, size::CARD_RADIUS));
    p.rect_filled(body, size::CARD_RADIUS, t.card);
    p.rect_stroke(body, size::CARD_RADIUS, Stroke::new(1.0, t.border), StrokeKind::Inside);
    for i in 0..names.len() {
        p.circle_filled(pin(i), 4.0, t.handle);
    }
    let mut job = egui::text::LayoutJob::simple(title.into(), semibold(size::TITLE), t.text, body.width() - 44.0);
    job.halign = egui::Align::Center;
    let galley = p.layout_job(job);
    let y = body.center().y - galley.size().y / 2.0;
    p.galley(pos2(body.center().x + 6.0, y), galley, t.text);
    let light = pos2(body.right() - 16.0, body.top() + 16.0);
    p.circle_filled(light, 4.0, if there { t.good } else { t.groove });
}
