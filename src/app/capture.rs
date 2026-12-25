//! Capture page: its tools, and the graph with the panel next to it.

use super::{renumber, App, Panel};
use crate::look::{self, Mark, Tone};
use crate::session::Runner;
use crate::{fileio, format};
use eframe::egui::{self, Ui};
use tidy_ui::{Button, Glyph, Row};

impl App {
    pub(super) fn capture_page(&mut self, ui: &mut Ui) {
        let hint = format!("{}. {}", self.session_name(), self.mode_summary());
        let ctx = ui.ctx().clone();
        tidy_ui::heading_with(ui, "Capture", &hint, |ui| {
            let mut shown = self.settings.value.panel;
            if tidy_ui::icon_toggle(ui, Glyph::Sliders, "Panel with settings, measurements, results and notes", &mut shown).changed() {
                self.settings.value.panel = shown;
            }
            ui.add_space(4.0);
            let rate = self.runner.shared.lock().unwrap().capture.sample_rate;
            if tidy_ui::button(ui, "Fit", Button::Normal).on_hover_text("Show the whole capture (F)").clicked() {
                self.zoom_fit();
            }
            let middle = self.view_start + self.view_span / 2.0;
            if look::mark(ui, Mark::Plus, "Zoom in").clicked() {
                self.zoom_at(middle, 0.5, rate);
            }
            if look::mark(ui, Mark::Minus, "Zoom out").clicked() {
                self.zoom_at(middle, 2.0, rate);
            }
            ui.add_space(4.0);
            let placing = self.placing_marker.is_some();
            let name = if placing { "Click in the graph\u{2026}" } else { "Markers" };
            if tidy_ui::button(ui, name, Button::Normal).on_hover_text("Place A1 and A2, to measure the time between them").clicked() {
                self.placing_marker = (!placing).then_some(0);
            }
            look::menu(ui, "File", 250.0, |ui| self.file_menu(ui, &ctx));
        });
        if self.settings.value.panel {
            egui::Panel::right("capture-panel")
                .default_size(330.0)
                .size_range(304.0..=520.0)
                .resizable(true)
                .show_separator_line(false)
                .frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 14, ..Default::default() }))
                .show(ui, |ui| self.side_panel(ui));
        }
        self.graph(ui);
    }

    /// Says true when something was picked.
    fn file_menu(&mut self, ui: &mut Ui, ctx: &egui::Context) -> bool {
        let filter = |d: rfd::FileDialog| d.add_filter("Open Logic capture", &["olcap"]);
        if look::menu_item(ui, true, "Open a capture\u{2026}") {
            if let Some(p) = filter(rfd::FileDialog::new()).pick_file() {
                self.open_capture(ctx, p);
            }
            return true;
        }
        if look::menu_item(ui, true, "Save the capture\u{2026}") {
            if let Some(p) = filter(rfd::FileDialog::new()).set_file_name("capture.olcap").save_file() {
                let cap = self.runner.shared.lock().unwrap().capture.clone();
                match fileio::save(&p, &cap, &renumber(&self.names, self.first_ch, 0), &self.notes) {
                    Ok(()) => {
                        self.toast(ctx, "Capture saved");
                        self.saved = true;
                        self.file_path = Some(p);
                    }
                    Err(e) => self.toast(ctx, e),
                }
            }
            return true;
        }
        if look::menu_item(ui, true, "Export the signals as CSV\u{2026}") {
            if let Some(p) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name("digital.csv").save_file() {
                let done = fileio::export_csv(&p, &self.runner.shared.lock().unwrap().capture, &self.names);
                self.toast(ctx, done.map(|_| "Exported".to_string()).unwrap_or_else(|e| e));
            }
            return true;
        }
        tidy_ui::group(ui, "Workspaces");
        self.workspace_menu(ui, ctx)
    }

    fn open_capture(&mut self, ctx: &egui::Context, path: std::path::PathBuf) {
        match fileio::load(&path) {
            Ok(f) => {
                if self.runner.is_running() {
                    self.stop_capture();
                }
                if !self.saved {
                    self.new_session();
                }
                self.hidden = vec![false; f.names.len()];
                // default names are stored counting from 0
                self.names = renumber(&f.names, 0, self.first_ch);
                self.notes = f.notes;
                self.runner = Runner::new(f.capture);
                self.file_path = Some(path);
                self.saved = true;
                self.zoom_fit();
                self.decode_all();
            }
            Err(e) => self.toast(ctx, e),
        }
    }

    fn side_panel(&mut self, ui: &mut Ui) {
        let tabs = [(Panel::Setup, "Setup"), (Panel::Measure, "Measure"), (Panel::Results, "Results"), (Panel::Notes, "Notes")];
        tidy_ui::tabs(ui, &mut self.panel, &tabs);
        match self.panel {
            Panel::Results => return self.results_panel(ui),
            Panel::Notes => {
                if look::notes(ui, &mut self.notes, "Notes, saved with the capture").changed() {
                    self.saved = false;
                }
                return;
            }
            _ => {}
        }
        egui::ScrollArea::vertical().id_salt(self.panel as u8).auto_shrink(false).show(ui, |ui| {
            // clear of the bar
            ui.set_max_width(ui.available_width() - 6.0);
            if self.panel == Panel::Setup {
                self.setup_panel(ui);
            } else {
                self.measure_panel(ui);
            }
        });
    }

    /// The results of one analyser, next to the signals they come from.
    fn results_panel(&mut self, ui: &mut Ui) {
        if self.analysers.is_empty() {
            tidy_ui::note(ui, "An analyser reads what goes over a bus. Its results show up here, and above the signals.");
            ui.add_space(4.0);
            if tidy_ui::icon_button(ui, Glyph::Plus, "Add an analyser", Button::Normal).clicked() {
                self.page = super::Page::Analysers;
                self.adding = true;
            }
            return;
        }
        self.chosen = self.chosen.min(self.analysers.len() - 1);
        tidy_ui::groove(ui, |ui| {
            for (i, a) in self.analysers.iter().enumerate() {
                let (count, errors) = {
                    let r = a.results();
                    (r.frames.len(), r.errors)
                };
                let note = if errors > 0 { format!("{errors} errors") } else { count.to_string() };
                if tidy_ui::list_row(ui, Row { name: &a.name, note: &note, selected: i == self.chosen, ..Default::default() }).clicked() {
                    self.chosen = i;
                }
            }
        });
        ui.add_space(4.0);
        self.results(ui, self.chosen);
    }

    pub(super) fn times(&self) -> (f64, u64) {
        let g = self.runner.shared.lock().unwrap();
        (g.capture.sample_rate as f64, g.capture.trigger.unwrap_or(g.capture.start))
    }

    /// A time and its unit, or that there is none.
    pub(super) fn moment(ui: &mut Ui, t: Option<f64>) {
        match t {
            Some(t) => look::strong(ui, &format::time(t)),
            None => look::text(ui, "\u{2013}", Tone::Dim),
        };
    }
}
