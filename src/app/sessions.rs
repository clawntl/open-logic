//! Session tabs. Each session has its own capture, names, markers and notes; the device and its
//! settings are shared.

use super::{App, RangeMeas};
use crate::analysers::Instance;
use crate::capture::Capture;
use crate::session::Runner;
use crate::theme;
use egui::{vec2, Align2, FontId, RichText, Sense, Stroke, Ui};
use std::mem::swap;
use std::path::PathBuf;

pub(super) struct Session {
    title: String,
    runner: Runner,
    pub(super) names: Vec<String>,
    hidden: Vec<bool>,
    view_start: f64,
    view_span: f64,
    markers: [Option<f64>; 2],
    ranges: Vec<RangeMeas>,
    notes: String,
    file_path: Option<PathBuf>,
    saved: bool,
    analysers: Vec<Instance>,
}

impl Session {
    pub(super) fn empty(title: String, names: Vec<String>) -> Self {
        let n = names.len();
        Self {
            title,
            runner: Runner::new(Capture::new(24_000_000, n)),
            names,
            hidden: vec![false; n],
            view_start: 0.0,
            view_span: 400e-6,
            markers: [None, None],
            ranges: Vec::new(),
            notes: String::new(),
            file_path: None,
            saved: true,
            analysers: Vec::new(),
        }
    }
    fn label(title: &str, file: &Option<PathBuf>) -> String {
        file.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or(title.into())
    }
}

impl App {
    /// Exchange what is on screen with entry `i`.
    fn swap_session(&mut self, i: usize) {
        let s = &mut self.sessions[i];
        swap(&mut s.title, &mut self.title);
        swap(&mut s.runner, &mut self.runner);
        swap(&mut s.names, &mut self.names);
        swap(&mut s.hidden, &mut self.hidden);
        swap(&mut s.view_start, &mut self.view_start);
        swap(&mut s.view_span, &mut self.view_span);
        swap(&mut s.markers, &mut self.markers);
        swap(&mut s.ranges, &mut self.ranges);
        swap(&mut s.notes, &mut self.notes);
        swap(&mut s.file_path, &mut self.file_path);
        swap(&mut s.saved, &mut self.saved);
        swap(&mut s.analysers, &mut self.analysers);
    }

    /// A capture belongs to the session on screen, so that one stays while it runs or starts.
    fn sessions_locked(&self) -> bool {
        self.runner.is_running() || self.opening.is_some()
    }

    fn show_session(&mut self, i: usize) {
        if i == self.active || self.sessions_locked() {
            return;
        }
        self.swap_session(self.active);
        self.active = i;
        self.swap_session(i);
        self.session_changed();
    }

    fn session_changed(&mut self) {
        self.placing_marker = None;
        self.drag_range = None;
        self.follow_live = false;
        self.trig_ch = self.trig_ch.min(self.names.len().saturating_sub(1));
    }

    pub(super) fn new_session(&mut self) {
        if self.sessions_locked() {
            return;
        }
        // the same wiring, most likely: keep the channel names and analysers
        let mut s = Session::empty(format!("Session {}", self.next_session), self.names.clone());
        s.analysers = self.analysers.iter().map(|a| a.copy()).collect();
        self.next_session += 1;
        self.sessions.push(s);
        self.show_session(self.sessions.len() - 1);
    }

    fn close_session(&mut self, i: usize) {
        if self.sessions.len() < 2 || self.sessions_locked() {
            return;
        }
        self.swap_session(self.active);
        self.sessions.remove(i);
        if self.active > i || self.active == self.sessions.len() {
            self.active -= 1;
        }
        self.swap_session(self.active);
        self.session_changed();
    }

    pub(super) fn session_tabs(&mut self, ui: &mut Ui) {
        let locked = self.sessions_locked();
        let many = self.sessions.len() > 1;
        let (mut show, mut close, mut add) = (None, None, false);
        let max = (ui.available_width() - 320.0).max(150.0);
        egui::ScrollArea::horizontal().max_width(max).auto_shrink([true, false]).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                for i in 0..self.sessions.len() {
                    let on = i == self.active;
                    let s = &self.sessions[i];
                    let name = if on { Session::label(&self.title, &self.file_path) } else { Session::label(&s.title, &s.file_path) };
                    let (rect, resp) = ui.allocate_exact_size(vec2(150.0, theme::BOTTOM_BAR_H), Sense::click());
                    if on {
                        ui.painter().rect_filled(rect, 0, theme::BG10());
                        ui.painter().line_segment([rect.left_top(), rect.right_top()], Stroke::new(2.0, theme::PRIMARY()));
                    } else if resp.hovered() {
                        ui.painter().rect_filled(rect, 0, theme::BG30());
                    }
                    let room = egui::Rect::from_min_max(rect.min, rect.max - vec2(if many { 30.0 } else { 8.0 }, 0.0));
                    let colour = if on { theme::TEXT0() } else { theme::TEXT20() };
                    ui.painter().with_clip_rect(room.intersect(ui.clip_rect())).text(rect.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, &name, FontId::proportional(13.0), colour);
                    if resp.clicked() {
                        show = Some(i);
                    }
                    if !on && locked {
                        resp.on_hover_text("Stop the capture first");
                    } else {
                        resp.on_hover_text(name);
                    }
                    if many {
                        let x = egui::Rect::from_center_size(rect.right_center() - vec2(16.0, 0.0), vec2(18.0, 18.0));
                        let r = ui.interact(x, ui.scope_id().with(("close", i)), Sense::click());
                        let c = if r.hovered() { theme::TEXT0() } else { theme::TEXT30() };
                        let (o, s) = (x.center(), Stroke::new(1.5, c));
                        ui.painter().line_segment([o - vec2(4.0, 4.0), o + vec2(4.0, 4.0)], s);
                        ui.painter().line_segment([o + vec2(-4.0, 4.0), o + vec2(4.0, -4.0)], s);
                        if r.on_hover_text(if locked { "Stop the capture first" } else { "Close session" }).clicked() {
                            close = Some(i);
                        }
                    }
                }
            });
        });
        let b = ui.add_enabled(!locked, egui::Button::new(RichText::new("+").size(16.0)).frame(false).min_size(vec2(32.0, 32.0)));
        if b.on_hover_text("New session").on_disabled_hover_text("Stop the capture first").clicked() {
            add = true;
        }
        if add {
            self.new_session();
        } else if let Some(i) = close.filter(|_| !locked) {
            let saved = if i == self.active { self.saved } else { self.sessions[i].saved };
            if saved {
                self.close_session(i);
            } else {
                self.closing = Some(i);
            }
        } else if let Some(i) = show {
            self.show_session(i);
        }
    }

    /// Asks before an unsaved session is closed.
    pub(super) fn close_question(&mut self, ctx: &egui::Context) {
        let Some(i) = self.closing else { return };
        let m = egui::Modal::new(egui::Id::unique("close-session")).show(ctx, |ui| {
            ui.set_width(300.0);
            ui.label(RichText::new("Close this session?").strong().size(16.0));
            ui.label("Its capture and notes are not saved.");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Close without saving").clicked() {
                    self.close_session(i);
                    self.closing = None;
                }
                if ui.button("Cancel").clicked() {
                    self.closing = None;
                }
            });
        });
        if m.should_close() {
            self.closing = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        // a screenshot path: no update check
        App::new(&cc, Some(PathBuf::from("unused.png")))
    }
    fn click(app: &mut App, pos: egui::Pos2) {
        let ctx = app.ctx.clone();
        for down in [None, Some(true), Some(false)] {
            let mut input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, theme::BOTTOM_BAR_H))), ..Default::default() };
            input.events.push(egui::Event::PointerMoved(pos));
            if let Some(pressed) = down {
                input.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
            }
            let _ = ctx.run_ui(input, |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| app.bottom_bar(ui));
            });
        }
    }

    #[test]
    fn defaults() {
        let a = app();
        assert!(a.runner.shared.lock().unwrap().capture.is_empty());
        assert!(matches!(a.mode(), crate::session::Mode::Looping { .. }));
        assert_eq!(a.names[0], format!("Channel {}", a.first_ch));
    }

    #[test]
    fn tabs() {
        let mut a = app();
        a.notes = "first".into();
        a.analysers.push(Instance::new(crate::analysers::KINDS.iter().find(|k| k.name == "I2C").unwrap()));
        let len = 4;
        a.runner.shared.lock().unwrap().capture.push_raw(&[0, 1, 1, 0], 1);
        // the + after one 150 wide tab
        click(&mut a, egui::pos2(172.0, 20.0));
        assert_eq!((a.sessions.len(), a.active, a.title.as_str()), (2, 1, "Session 1"));
        assert_eq!(a.analysers[0].name, "I2C");
        assert!(a.notes.is_empty() && a.runner.shared.lock().unwrap().capture.is_empty());
        a.notes = "second".into();
        // back to the first
        click(&mut a, egui::pos2(40.0, 20.0));
        assert_eq!((a.active, a.title.as_str(), a.notes.as_str()), (0, "Session 0", "first"));
        assert_eq!(a.runner.shared.lock().unwrap().capture.end, len);
        // closing an unsaved one asks
        a.saved = false;
        click(&mut a, egui::pos2(134.0, 20.0));
        assert_eq!((a.sessions.len(), a.closing), (2, Some(0)));
        a.closing = None;
        a.saved = true;
        click(&mut a, egui::pos2(134.0, 20.0));
        assert_eq!((a.sessions.len(), a.active, a.title.as_str(), a.notes.as_str()), (1, 0, "Session 1", "second"));
    }

    #[test]
    fn close_keeps_the_right_one() {
        for (active, close, want) in [(0, 0, "Session 1"), (0, 2, "Session 0"), (2, 0, "Session 2"), (2, 2, "Session 1"), (1, 1, "Session 2")] {
            let mut a = app();
            a.new_session();
            a.new_session();
            a.show_session(active);
            a.close_session(close);
            assert_eq!(a.title, want, "{active} {close}");
        }
    }
}
