//! Sessions. Each session has its own capture, names, markers and notes; the device and its
//! settings are shared.

use super::{App, Page, RangeMeas};
use crate::analysers::Instance;
use crate::capture::Capture;
use crate::session::Runner;
use crate::look::{self, Mark};
use eframe::egui::{self, vec2, Rect, Ui};
use std::mem::swap;
use std::path::PathBuf;
use tidy_ui::{Button, Row};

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
    pub(super) saved: bool,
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

    /// What the session on screen is called.
    pub(super) fn session_name(&self) -> String {
        Session::label(&self.title, &self.file_path)
    }

    /// The sessions, below the list of pages. Says where the lines and the button for a new one are.
    pub(super) fn session_list(&mut self, ui: &mut Ui) -> (Vec<Rect>, Rect) {
        let locked = self.sessions_locked();
        let many = self.sessions.len() > 1;
        let (mut show, mut close) = (None, None);
        let mut places = Vec::new();
        let add = ui.horizontal(|ui| {
            ui.add_space(6.0);
            tidy_ui::caption(ui, "Sessions");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                ui.add_enabled_ui(!locked, |ui| look::mark(ui, Mark::Plus, "New session")).inner
            })
        });
        let add = add.inner.inner;
        let height = ui.available_height() - 2.0 * f32::from(tidy_ui::size::GROOVE_MARGIN);
        tidy_ui::groove(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("sessions").max_height(height).show(ui, |ui| {
                for i in 0..self.sessions.len() {
                    let on = i == self.active;
                    let s = &self.sessions[i];
                    let name = if on { self.session_name() } else { Session::label(&s.title, &s.file_path) };
                    let saved = if on { self.saved } else { s.saved };
                    // room for the cross
                    let row = Row { name: &name, note: if many { "     " } else { "" }, selected: on, ..Row::default() };
                    let line = ui.add_enabled_ui(on || !locked, |ui| tidy_ui::list_row(ui, row)).inner;
                    places.push(line.rect);
                    if line.clicked() {
                        show = Some(i);
                    }
                    if many {
                        let at = Rect::from_center_size(line.rect.right_center() - vec2(17.0, 0.0), vec2(22.0, 22.0));
                        let cross = ui.new_child(egui::UiBuilder::new().id_salt(("close", i)).max_rect(at));
                        let mut cross = cross;
                        if locked {
                            cross.disable();
                        }
                        if look::mark(&mut cross, Mark::Close, &format!("Close {name}")).clicked() {
                            close = Some(i);
                        }
                    }
                    line.on_hover_text(if saved { name } else { format!("{name}, not saved") }).on_disabled_hover_text("Stop the capture first");
                }
            });
        });
        if add.clicked() {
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
            // its capture is what one wants to see
            if self.page != Page::Analysers {
                self.page = Page::Capture;
            }
        }
        (places, add.rect)
    }

    /// Asks before an unsaved session is closed.
    pub(super) fn close_question(&mut self, ui: &Ui) {
        let Some(i) = self.closing else { return };
        let mut open = true;
        let done = tidy_ui::dialog(ui, "Close this session?", 340.0, &mut open, |ui| {
            tidy_ui::note(ui, "Its capture and notes are not saved.");
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let close = look::danger(ui, true, "Close without saving").clicked();
                if close {
                    self.close_session(i);
                }
                close | tidy_ui::button(ui, "Cancel", Button::Normal).clicked()
            })
            .inner
        });
        if !open || done == Some(true) {
            self.closing = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        App::new(&egui::Context::default(), Vec::new(), false, Default::default())
    }
    /// Shows the list, and clicks where `at` says.
    fn click(app: &mut App, at: impl Fn(&(Vec<Rect>, Rect)) -> egui::Pos2) {
        let ctx = app.ctx.clone();
        tidy_ui::theme::install(&ctx);
        let mut pos = egui::Pos2::ZERO;
        for down in [None, None, Some(true), Some(false)] {
            let mut input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(200.0, 600.0))), ..Default::default() };
            input.events.push(egui::Event::PointerMoved(pos));
            if let Some(pressed) = down {
                input.events.push(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
            }
            let mut places = None;
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::no_frame().show(ui, |ui| places = Some(app.session_list(ui)));
            });
            // nobody draws it
            out.textures_delta.clear();
            pos = at(&places.unwrap());
        }
    }
    fn cross(r: &Rect) -> egui::Pos2 {
        r.right_center() - vec2(17.0, 0.0)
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
        click(&mut a, |p| p.1.center());
        assert_eq!((a.sessions.len(), a.active, a.title.as_str()), (2, 1, "Session 1"));
        assert_eq!(a.analysers[0].name, "I2C");
        assert!(a.notes.is_empty() && a.runner.shared.lock().unwrap().capture.is_empty());
        a.notes = "second".into();
        // back to the first
        click(&mut a, |p| p.0[0].left_center() + vec2(30.0, 0.0));
        assert_eq!((a.active, a.title.as_str(), a.notes.as_str()), (0, "Session 0", "first"));
        assert_eq!(a.runner.shared.lock().unwrap().capture.end, len);
        // closing an unsaved one asks
        a.saved = false;
        click(&mut a, |p| cross(&p.0[0]));
        assert_eq!((a.sessions.len(), a.closing), (2, Some(0)));
        a.closing = None;
        a.saved = true;
        click(&mut a, |p| cross(&p.0[0]));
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
