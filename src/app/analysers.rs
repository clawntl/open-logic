//! Analysers page: what an analyser found at the left, how it reads the signals at the right.

use super::App;
use crate::analysers::{csv, Display, Frame, Instance, Kind, Results, CSV_HEAD, KINDS};
use crate::capture::Capture;
use crate::look::{self, Tone};
use crate::{format, ink};
use eframe::egui::{self, pos2, vec2, Align2, Rect, Role, Sense, Ui, WidgetInfo};
use std::collections::VecDeque;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use tidy_ui::theme::{regular, semibold};
use tidy_ui::{size, Button, Glyph, Row, Theme};

/// Width of the column with the analysers and their settings.
const SIDE: f32 = 330.0;

impl App {
    /// Decode from the start: another capture.
    pub(super) fn decode_all(&mut self) {
        for i in 0..self.analysers.len() {
            self.decode(i..i + 1);
        }
    }

    fn decode(&mut self, which: std::ops::Range<usize>) {
        for a in &mut self.analysers[which] {
            let ctx = self.ctx.clone();
            a.decode(self.runner.shared.clone(), move || ctx.request_repaint());
        }
    }

    /// New results are drawn as they come.
    pub(super) fn poll_analysers(&mut self) {
        if self.analysers.iter().any(|a| a.busy()) {
            self.ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    pub(super) fn add_analyser(&mut self, kind: &Kind) {
        self.analysers.push(Instance::new(kind));
        let n = self.analysers.len();
        self.chosen = n - 1;
        self.adding = false;
        self.find.clear();
        self.decode(n - 1..n);
    }

    /// Write the results to a file on a thread: there can be millions.
    fn export_results(&mut self, i: usize, rate: f64, reference: u64) {
        let Some(p) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name("analyser.csv").save_file() else { return };
        let (results, display, names, ctx) = (self.analysers[i].shared_results(), self.analysers[i].display, self.names.clone(), self.ctx.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(export(&p, &results, display, &names, rate, reference).map_err(|e| e.to_string()));
            ctx.request_repaint();
        });
        self.exporting = Some(rx);
    }

    pub(super) fn poll_export(&mut self, ctx: &egui::Context) {
        let Some(r) = self.exporting.as_ref().and_then(|rx| rx.try_recv().ok()) else { return };
        self.exporting = None;
        self.toast(ctx, match r {
            Ok(n) => format!("Exported {n} results"),
            Err(e) => e,
        });
    }

    pub(super) fn analysers_page(&mut self, ui: &mut Ui) {
        self.chosen = self.chosen.min(self.analysers.len().saturating_sub(1));
        let choosing = self.adding || self.analysers.is_empty();
        let hint = if choosing { "Choose what goes over the wires. It reads the capture there is, and those that follow." } else { "What goes over the wires, in words and numbers. Click a result to see it in the graph." };
        let (mut remove, mut save) = (false, false);
        tidy_ui::heading_with(ui, "Analysers", hint, |ui| {
            if choosing {
                if !self.analysers.is_empty() && tidy_ui::button(ui, "Cancel", Button::Normal).clicked() {
                    self.adding = false;
                }
                let field = tidy_ui::search(ui, &mut self.find, "Name", 220.0);
                if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    if let Some(k) = KINDS.iter().find(|k| fits(k, &self.find)) {
                        self.add_analyser(k);
                    }
                }
                return;
            }
            let any = !self.analysers[self.chosen].results().frames.is_empty();
            save = tidy_ui::button_enabled(ui, any && self.exporting.is_none(), "Export as CSV\u{2026}", Button::Normal).clicked();
            let a = &mut self.analysers[self.chosen];
            let ways = Display::ALL.map(|d| (d, d.label()));
            tidy_ui::segments(ui, &mut a.display, &ways);
        });
        if choosing {
            return self.chooser(ui);
        }
        let area = ui.available_rect_before_wrap();
        let split = area.right() - SIDE;
        let left = &mut ui.new_child(egui::UiBuilder::new().id_salt("results").max_rect(area.with_max_x(split - 14.0)));
        self.results(left, self.chosen);
        let right = &mut ui.new_child(egui::UiBuilder::new().id_salt("settings").max_rect(area.with_min_x(split)));
        egui::ScrollArea::vertical().id_salt("settings").auto_shrink(false).show(right, |ui| {
            // clear of the bar
            ui.set_max_width(ui.available_width() - 6.0);
            tidy_ui::groove(ui, |ui| {
                for (i, a) in self.analysers.iter().enumerate() {
                    let note = summary(&a.results());
                    if tidy_ui::list_row(ui, Row { name: &a.name, note: &note, selected: i == self.chosen, ..Default::default() }).clicked() {
                        self.chosen = i;
                    }
                }
            });
            if tidy_ui::wide_button(ui, Glyph::Plus, "Add an analyser", Button::Normal).clicked() {
                self.adding = true;
            }
            ui.add_space(8.0);
            let a = &mut self.analysers[self.chosen];
            let mut changed = false;
            let name = a.name.clone();
            tidy_ui::card(ui, Some(&name), |ui| {
                ui.push_id(self.chosen, |ui| changed = a.settings_ui(ui, &self.names));
                tidy_ui::rule(ui);
                tidy_ui::row(ui, "Show in the graph", "", |ui| tidy_ui::switch(ui, "Show in the graph", &mut a.on_graph));
                tidy_ui::rule(ui);
                tidy_ui::row(ui, "", "", |ui| remove = tidy_ui::button(ui, "Remove", Button::Normal).clicked());
            });
            if changed {
                self.decode(self.chosen..self.chosen + 1);
            }
        });
        ui.advance_cursor_after_rect(area);
        if save {
            let (rate, reference) = self.times();
            self.export_results(self.chosen, rate, reference);
        }
        if remove {
            self.analysers.remove(self.chosen);
        }
    }

    /// Every analyser there is, by what it is for.
    fn chooser(&mut self, ui: &mut Ui) {
        let mut picked = None;
        egui::ScrollArea::vertical().id_salt("chooser").auto_shrink(false).show(ui, |ui| {
            ui.set_max_width(ui.available_width() - 8.0);
            let mut none = true;
            for group in KINDS.chunk_by(|a, b| a.group == b.group) {
                let found: Vec<&Kind> = group.iter().filter(|k| fits(k, &self.find)).collect();
                if found.is_empty() {
                    continue;
                }
                none = false;
                tidy_ui::card(ui, Some(group[0].group), |ui| {
                    ui.add_space(4.0);
                    let columns = ((ui.available_width() / 210.0) as usize).max(1);
                    let width = (ui.available_width() - 8.0 * (columns - 1) as f32) / columns as f32;
                    for line in found.chunks(columns) {
                        ui.horizontal(|ui| {
                            for k in line {
                                let one = ui.allocate_ui(vec2(width, size::ROW), |ui| tidy_ui::list_row(ui, Row { name: k.name, icon: Some(Glyph::Plus.into()), ..Default::default() }));
                                if one.inner.clicked() {
                                    picked = Some(*k);
                                }
                            }
                        });
                    }
                    ui.add_space(4.0);
                });
            }
            if none {
                tidy_ui::note(ui, "There is no analyser with this name.");
            }
        });
        if let Some(k) = picked {
            self.add_analyser(k);
        }
    }

    /// What analyser `i` found, as a table that fills the rest.
    pub(super) fn results(&mut self, ui: &mut Ui, i: usize) {
        let (rate, reference) = self.times();
        let a = &self.analysers[i];
        let r = a.results();
        if let Some(e) = &r.error {
            look::banner(ui, e, Tone::Error);
            ui.add_space(4.0);
        }
        if r.skipped {
            look::banner(ui, "Decoding could not keep up with the capture: some of the signal was skipped.", Tone::Warning);
            ui.add_space(4.0);
        }
        let mut go = None;
        look::well(ui, |ui| {
            if r.frames.is_empty() {
                let text = if !r.done { "Reading the signal" } else if self.runner.shared.lock().unwrap().capture.is_empty() { "Nothing captured yet." } else { "Nothing found. Check the channels and the settings." };
                look::text(ui, text, Tone::Dim);
                return;
            }
            let columns = Columns::of(ui.available_width());
            columns.head(ui);
            ui.spacing_mut().item_spacing.y = 0.0;
            // at the end, it follows the newest results
            egui::ScrollArea::vertical().id_salt(("results", i)).auto_shrink(false).stick_to_bottom(!r.done).show_rows(ui, 22.0, r.frames.len(), |ui, rows| {
                for f in r.frames.range(rows.start..rows.end.min(r.frames.len())) {
                    if columns.row(ui, f, a.display, rate, reference) {
                        go = Some((f.start, f.end()));
                    }
                }
            });
        });
        drop(r);
        if let Some((from, to)) = go {
            self.show_samples(from, to, rate);
        }
    }
}

/// Whether an analyser is one of those looked for.
fn fits(k: &Kind, find: &str) -> bool {
    let text = format!("{} {}", k.name, k.group).to_lowercase();
    find.to_lowercase().split_whitespace().all(|w| text.contains(w))
}

/// How much an analyser found, for a list.
pub(super) fn summary(r: &Results) -> String {
    match (r.frames.len(), r.errors) {
        (n, 0) => n.to_string(),
        (n, e) => format!("{n}, {e} wrong"),
    }
}

/// Where the columns of the results are.
struct Columns {
    length: Option<f32>,
    kind: f32,
    value: f32,
}

impl Columns {
    fn of(width: f32) -> Self {
        if width < 460.0 {
            Self { length: None, kind: 104.0, value: 184.0 }
        } else {
            Self { length: Some(112.0), kind: 214.0, value: 340.0 }
        }
    }

    fn head(&self, ui: &mut Ui) {
        let t = Theme::of(ui.ctx());
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        let names = [Some((6.0, "Time")), self.length.map(|x| (x, "Length")), Some((self.kind + 16.0, "What")), Some((self.value, "Value"))];
        for (x, name) in names.into_iter().flatten() {
            ui.painter().text(pos2(r.left() + x, r.center().y), Align2::LEFT_CENTER, name, semibold(size::SMALL), t.dim);
        }
    }

    /// One result; true when clicked.
    fn row(&self, ui: &mut Ui, f: &Frame, display: Display, rate: f64, reference: u64) -> bool {
        let t = Theme::of(ui.ctx());
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(r, 5.0, t.plate.gamma_multiply(0.6));
            ui.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let value = f.text(display);
        let line = |x: f32, text: String, ink, to: f32| {
            let mut job = egui::text::LayoutJob::simple_singleline(text, regular(size::BODY), ink);
            job.wrap = egui::text::TextWrapping::truncate_at_width((to - x).max(0.0));
            let g = ui.fonts_mut(|f| f.layout_job(job));
            ui.painter().galley(pos2(r.left() + x, r.center().y - g.size().y / 2.0), g, ink);
        };
        line(6.0, format::moment((f.start as f64 - reference as f64) / rate), t.dim, self.length.unwrap_or(self.kind) - 6.0);
        if let Some(x) = self.length.filter(|_| f.end() > f.start) {
            line(x, format::time((f.end() - f.start) as f64 / rate), t.dim, self.kind - 6.0);
        }
        ui.painter().circle_filled(pos2(r.left() + self.kind + 5.0, r.center().y), 3.5, ink::channel(&t, f.channel()));
        line(self.kind + 16.0, f.kind().into(), t.text, self.value - 6.0);
        line(self.value, value.to_string(), if f.error { t.error } else { t.text }, r.width() - 4.0);
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{} {value}", f.kind())));
        resp.clicked()
    }
}

/// In pieces, so that the decoder and the window don't wait.
fn export(path: &Path, results: &Mutex<Results>, display: Display, names: &[String], rate: f64, reference: u64) -> std::io::Result<u64> {
    let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
    out.write_all(CSV_HEAD.as_bytes())?;
    // counted from the first result there ever was
    let (mut next, mut written) = (0, 0);
    loop {
        let rows: Vec<Frame> = {
            let r = results.lock().unwrap();
            let from = next.max(r.dropped) - r.dropped;
            let rows: Vec<Frame> = r.frames.iter().skip(from as usize).take(10_000).cloned().collect();
            next = r.dropped + from + rows.len() as u64;
            rows
        };
        if rows.is_empty() {
            return out.flush().map(|_| written);
        }
        for f in &rows {
            out.write_all(csv(f, display, names, rate, reference).as_bytes())?;
        }
        written += rows.len() as u64;
    }
}

/// Height of the results strip above a waveform.
pub(super) const STRIP: f32 = 17.0;

/// Draws the results on channel `ch` in `strip` (samples s0 to s1 are in view).
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_frames(p: &egui::Painter, t: &Theme, frames: &VecDeque<Frame>, display: Display, ch: usize, cap: &Capture, (s0, s1): (u64, u64), strip: Rect, to_x: &impl Fn(f64) -> f32) {
    let rate = cap.sample_rate as f64;
    let x = |s: u64| to_x(s as f64 / rate);
    // frames are in start order; some before the view may reach into it
    let mut i = frames.partition_point(|f| f.start < s0).saturating_sub(16);
    let fill = ink::channel(t, ch);
    // samples, not the part of the view the capture covers
    let per_pixel = rate / (to_x(1.0) - to_x(0.0)).max(1e-6) as f64;
    while i < frames.len() && frames[i].start <= s1 {
        let f = &frames[i];
        i += 1;
        if f.channel() != ch {
            continue;
        }
        let (a, b) = (x(f.start), x(f.end()));
        let fill = if f.error { t.error } else { fill };
        if b - a < 4.0 {
            // too small for a label: a tick, and nothing more until the next pixel
            if b >= strip.left() {
                p.rect_filled(Rect::from_min_max(pos2(a, strip.top()), pos2(b.max(a + 1.5), strip.bottom())), 0, fill.gamma_multiply(if f.start == f.end() { 1.0 } else { 0.55 }));
            }
            let until = f.start + per_pixel as u64;
            if until > f.start + 1 {
                // keep errors visible when zoomed out
                let n = frames.partition_point(|f| f.start < until).saturating_sub(i);
                if let Some(e) = frames.range(i..i + n).find(|f| f.error && f.channel() == ch) {
                    let a = x(e.start);
                    p.rect_filled(Rect::from_min_max(pos2(a, strip.top()), pos2(a + 1.5, strip.bottom())), 0, t.error);
                }
                i += n;
            }
            continue;
        }
        let r = Rect::from_min_max(pos2(a.max(strip.left() - 4.0), strip.top()), pos2(b.min(strip.right() + 4.0), strip.bottom()));
        if r.width() <= 0.0 {
            continue;
        }
        p.rect_filled(r, 4, fill.gamma_multiply(0.28));
        p.rect_stroke(r, 4, egui::Stroke::new(1.0, fill), egui::StrokeKind::Inside);
        let label = |s: &str| p.layout_no_wrap(s.into(), regular(size::SMALL), t.text);
        let text = f.text(display);
        let mut g = label(&text);
        if let Some(short) = text.strip_prefix("0x").filter(|_| g.size().x + 6.0 > r.width()) {
            g = label(short);
        }
        // the label as it is, or cut off when the start of it still says something
        if g.size().x + 6.0 <= r.width() {
            p.galley(r.center() - g.size() / 2.0, g, t.text);
        } else if r.width() > 26.0 {
            p.with_clip_rect(r.shrink(3.0).intersect(p.clip_rect())).galley(pos2(r.left() + 4.0, r.center().y - g.size().y / 2.0), g, t.text);
        }
    }
}
