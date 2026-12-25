//! What is around the pages: the list of pages, the status bar and the app's own settings. The same
//! in all apps that use tidy-ui.

use super::{App, Page};
use crate::devices;
use crate::look::{self, Tone};
use crate::session::State;
use crate::settings::{self, Look, Settings};
use crate::format;
use eframe::egui::{self, Ui};
use std::cell::RefCell;
use std::rc::Rc;
use tidy_ui::{Button, Glyph, Row, Status};
use tidy_update_ui::{update, Asked, Options, Updates};

/// Hands the updates out of the window, to start the new version once it is closed.
pub type Restart = Rc<RefCell<Option<Updates>>>;

#[derive(Clone, Copy, PartialEq)]
pub enum Section {
    General,
    Updates,
    Help,
}

const PAGE: &str = "https://github.com/clawntl/open-logic";

pub fn updates() -> Updates {
    Updates::new("Open Logic", update::App::new("clawntl/open-logic", "open-logic", env!("CARGO_PKG_VERSION")))
}

fn options(s: &Settings) -> Options {
    Options { preview: s.previews, automatic: s.update_check }
}

impl App {
    pub(super) fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.apply_look(&ctx);
        let mut options = options(&self.settings.value);
        // `--updates` looks even if the user does not want that at every start
        options.automatic = self.look_for_updates && (options.automatic || self.page == Page::Settings);
        self.updates.poll(&ctx, &options);
        self.status_bar(ui);
        tidy_ui::sidebar(ui, |ui| self.sidebar(ui));
        tidy_ui::page(ui, |ui| {
            tidy_ui::appear(ui, "page", self.page as u8, |ui| match self.page {
                Page::Capture => self.capture_page(ui),
                Page::Analysers => self.analysers_page(ui),
                Page::Device => self.device_page(ui),
                Page::Settings => self.settings_page(ui),
            });
        });
        // not for every step of a drag
        if !ctx.input(|i| i.pointer.any_down()) {
            self.save_settings();
        }
    }

    pub(super) fn save_settings(&mut self) {
        if self.live {
            self.settings.save_changes();
        }
    }

    fn apply_look(&self, ctx: &egui::Context) {
        let set = self.settings.value.look;
        let shown = self.look_once.filter(|(_, was)| *was == set).map_or(set, |(look, _)| look);
        let look = match shown {
            Look::System => egui::ThemePreference::System,
            Look::Light => egui::ThemePreference::Light,
            Look::Dark => egui::ThemePreference::Dark,
        };
        if ctx.options(|o| o.theme_preference) != look {
            ctx.set_theme(look);
        }
    }

    pub(super) fn show_toast(&mut self, ctx: &egui::Context) {
        let Some((message, until)) = &self.toast else { return };
        if ctx.input(|i| i.time) < *until {
            look::toast(ctx, message);
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        } else {
            self.toast = None;
        }
    }

    fn entry(&mut self, ui: &mut Ui, page: Page, name: &str, icon: Glyph, changed: bool) {
        let row = Row { name, icon: Some(icon.into()), selected: self.page == page, changed, ..Row::default() };
        if tidy_ui::list_row(ui, row).clicked() {
            self.page = page;
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        tidy_ui::groove(ui, |ui| {
            self.entry(ui, Page::Capture, "Capture", Glyph::Play, false);
            self.entry(ui, Page::Analysers, "Analysers", Glyph::Grid, false);
            self.entry(ui, Page::Device, "Device", Glyph::Cube, self.device_error.is_some());
        });
        let news = self.updates.available(&options(&self.settings.value));
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            tidy_ui::groove(ui, |ui| self.entry(ui, Page::Settings, "Settings", Glyph::Gear, news));
            ui.add_space(8.0);
            self.start_button(ui);
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.add_space(10.0);
                self.session_list(ui);
            });
        });
    }

    /// The main thing to do, in reach on every page.
    fn start_button(&mut self, ui: &mut Ui) {
        if self.runner.is_running() {
            if look::wide_stop(ui, "Stop").on_hover_text("Space does it too, on the Capture page").clicked() {
                self.stop_capture();
            }
            return;
        }
        let opening = self.opening.is_some();
        let name = if opening { "Opening\u{2026}" } else { "Start" };
        let ready = !opening && self.selected.is_some();
        let start = ui.add_enabled_ui(ready, |ui| tidy_ui::wide_button(ui, Glyph::Play, name, Button::Primary)).inner;
        if start.on_hover_text("Space does it too, on the Capture page").clicked() {
            self.page = Page::Capture;
            self.start_capture();
        }
    }

    /// How the analyser is, in a word or two.
    pub(super) fn device_state(&self) -> (Status, &'static str) {
        let failed = self.device_error.is_some() || matches!(self.runner.shared.lock().unwrap().state, State::Failed(_));
        if self.runner.is_running() {
            (Status::Good, "Capturing")
        } else if self.opening.is_some() {
            (Status::Warning, "Opening the analyser")
        } else if failed {
            (Status::Error, "Problem with the analyser")
        } else if self.device.is_some() {
            (Status::Good, "Analyser ready")
        } else if self.selected.as_ref().is_some_and(|d| d.driver != "demo") {
            (Status::Idle, "Analyser found")
        } else if self.selected.is_some() {
            (Status::Idle, "Demo")
        } else {
            (Status::Idle, "No analyser")
        }
    }

    fn status_bar(&self, ui: &mut Ui) {
        let (state, text) = self.device_state();
        tidy_ui::status_bar(
            ui,
            |ui| {
                tidy_ui::status(ui, state, text);
                ui.add_space(8.0);
                let g = self.runner.shared.lock().unwrap();
                match &g.state {
                    State::Running { waiting_for_trigger: true } => tidy_ui::status(ui, Status::Warning, &g.status),
                    State::Failed(e) => tidy_ui::status(ui, Status::Error, e),
                    State::Idle if g.capture.is_empty() => tidy_ui::status(ui, Status::Plain, "Nothing captured"),
                    State::Idle => tidy_ui::status(ui, Status::Plain, &format!("{} of data", format::time(g.capture.duration_s()))),
                    _ => tidy_ui::status(ui, Status::Plain, &g.status),
                };
            },
            |ui| {
                if let Some(e) = self.settings.error() {
                    tidy_ui::status(ui, Status::Error, e);
                } else if let Some(d) = &self.selected {
                    tidy_ui::status(ui, Status::Plain, &format!("{}, {}", d.name, format::rate(self.rate)));
                }
            },
        );
    }

    fn settings_page(&mut self, ui: &mut Ui) {
        tidy_ui::heading(ui, "Settings", "");
        let tabs = [(Section::General, "General"), (Section::Updates, "Updates"), (Section::Help, "Help")];
        tidy_ui::tabs(ui, &mut self.section, &tabs);
        egui::ScrollArea::vertical().id_salt("settings").auto_shrink(false).show(ui, |ui| match self.section {
            Section::General => self.general(ui),
            Section::Updates => self.updates_page(ui),
            Section::Help => help(ui),
        });
    }

    fn general(&mut self, ui: &mut Ui) {
        tidy_ui::card(ui, Some("Appearance"), |ui| {
            let hint = "System follows the light or dark mode of your desktop";
            tidy_ui::row(ui, "Theme", hint, |ui| {
                let looks = [(Look::System, "System"), (Look::Light, "Light"), (Look::Dark, "Dark")];
                if tidy_ui::segments(ui, &mut self.settings.value.look, &looks) {
                    self.look_once = None;
                }
            });
            tidy_ui::rule(ui);
            tidy_ui::row(ui, "Channel numbers", "As they are printed on your analyser", |ui| {
                let mut first = self.first_ch;
                if tidy_ui::segments(ui, &mut first, &[(0, "0 to 7"), (1, "1 to 8")]) {
                    self.number_from(first);
                }
            });
        });
        tidy_ui::card(ui, Some("Files"), |ui| {
            let folder = settings::folder().join("workspaces");
            tidy_ui::row(ui, "Workspaces", &folder.display().to_string(), |ui| {
                if tidy_ui::icon_button(ui, Glyph::Folder, "Open folder", Button::Normal).clicked() {
                    let _ = std::fs::create_dir_all(&folder);
                    self.browse(&folder.display().to_string());
                }
            });
        });
        tidy_ui::card(ui, Some("About"), |ui| {
            tidy_ui::row(ui, "Open Logic", concat!("Version ", env!("CARGO_PKG_VERSION"), ", AGPL-3.0-or-later"), |ui| {
                if tidy_ui::button(ui, "View on GitHub", Button::Normal).clicked() {
                    self.browse(PAGE);
                }
            });
        });
    }

    pub(super) fn browse(&mut self, page: &str) {
        if let Err(e) = update::open_page(page) {
            self.toast(&self.ctx.clone(), format!("It does not open: {e}"));
        }
    }

    fn updates_page(&mut self, ui: &mut Ui) {
        // Installing ends the app, and a capture with it.
        if self.runner.is_running() {
            look::banner(ui, "Stop the capture to install an update.", Tone::Info);
            ui.disable();
        } else if !self.saved || self.sessions.iter().enumerate().any(|(i, s)| i != self.active && !s.saved) {
            look::banner(ui, "There are captures that are not saved. Installing an update closes them.", Tone::Warning);
        }
        let mut options = options(&self.settings.value);
        let asked = self.updates.page(ui, &mut options);
        self.settings.value.previews = options.preview;
        self.settings.value.update_check = options.automatic;
        let Some(asked) = asked else { return };
        self.runner.stop();
        self.remember_workspace();
        if asked == Asked::Restart {
            let updates = std::mem::replace(&mut self.updates, updates());
            *self.restart.borrow_mut() = Some(updates);
        }
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

fn help(ui: &mut Ui) {
    let lines = |ui: &mut Ui, all: &[(&str, &str)]| {
        for (i, (name, what)) in all.iter().enumerate() {
            if i > 0 {
                tidy_ui::rule(ui);
            }
            tidy_ui::row(ui, name, "", |ui| look::text(ui, what, Tone::Dim));
        }
    };
    tidy_ui::card(ui, Some("In the graph"), |ui| {
        lines(ui, &[
            ("Space", "Start or stop"),
            ("F", "Show the whole capture"),
            ("Mouse wheel", "Zoom around the pointer"),
            ("Drag, or Shift and the wheel", "Move along"),
            ("Shift and drag", "Measure a range"),
            ("Right-click", "Markers and zoom"),
            ("Pointer on a signal", "Pulse width, period, frequency and duty"),
            ("Click on a channel's name", "Rename it, hide it, or trigger on it"),
        ]);
    });
    tidy_ui::card(ui, Some("Analysers that work"), |ui| {
        for d in devices::drivers() {
            tidy_ui::row(ui, d.name(), "", |_| ());
        }
        tidy_ui::rule(ui);
        ui.add_space(6.0);
        tidy_ui::note(ui, "Each type is a small driver: one part finds analysers, the other streams samples. New ones go next to the FX2 and demo drivers.");
        ui.add_space(6.0);
    });
    tidy_ui::card(ui, Some("FX2 analysers on Windows"), |ui| {
        ui.add_space(6.0);
        tidy_ui::note(ui, "The analyser needs the WinUSB driver. If the vendor's software was installed, it is there already; otherwise install WinUSB for it with Zadig. If other software has used the analyser since it was plugged in, unplug it once.");
        ui.add_space(6.0);
    });
}
