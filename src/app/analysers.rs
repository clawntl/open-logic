//! Analysers page.

use super::pages::{banner, card, chip};
use super::{App, Note};
use super::Page;
use crate::analysers::{csv, Display, Frame, Instance, Results, CSV_HEAD, KINDS};
use crate::capture::Capture;
use crate::{format, theme};
use egui::{pos2, Align2, Color32, FontId, Rect, RichText};
use std::collections::VecDeque;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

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

    fn add_menu(&mut self, ui: &mut egui::Ui) {
        for group in KINDS.chunk_by(|a, b| a.group == b.group) {
            ui.menu_button(group[0].group, |ui| {
                for k in group {
                    if ui.button(k.name).clicked() {
                        ui.close();
                        self.analysers.push(Instance::new(k));
                        let n = self.analysers.len();
                        self.decode(n - 1..n);
                    }
                }
            });
        }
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

    fn poll_export(&mut self, ctx: &egui::Context) {
        let Some(r) = self.exporting.as_ref().and_then(|rx| rx.try_recv().ok()) else { return };
        self.exporting = None;
        self.toast(ctx, match r {
            Ok(n) => format!("Exported {n} results"),
            Err(e) => e,
        });
    }

    pub(super) fn analysers_page(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG10()).inner_margin(12)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Analysers").strong().size(17.0).color(theme::ACCENT()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.menu_button("+  Add analyser", |ui| self.add_menu(ui));
                        });
                    });
                    ui.label(RichText::new("Decode the protocols in a capture. Click a result to see it on the graph.").color(theme::TEXT20()));
                });
                let (mut remove, mut changed, mut save, mut go) = (None, None, None, None);
                let (rate, reference) = {
                    let g = self.runner.shared.lock().unwrap();
                    (g.capture.sample_rate as f64, g.capture.trigger.unwrap_or(g.capture.start))
                };
                for (i, a) in self.analysers.iter_mut().enumerate() {
                    ui.add_space(8.0);
                    ui.push_id(i, |ui| {
                        card(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&a.name).strong());
                                let (count, errors) = {
                                    let r = a.results();
                                    (r.frames.len(), r.errors)
                                };
                                chip(ui, &format!("{count} results"), Note::Info);
                                if errors > 0 {
                                    chip(ui, &format!("{errors} with errors"), Note::Bad);
                                }
                                if a.busy() {
                                    ui.spinner();
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.button("Remove").clicked() {
                                        remove = Some(i);
                                    }
                                    if ui.add_enabled(count > 0, egui::Button::new("Export CSV…")).clicked() {
                                        save = Some(i);
                                    }
                                    ui.checkbox(&mut a.on_graph, "Show on graph");
                                    egui::ComboBox::from_id_salt("display").width(80.0).selected_text(a.display.label()).show_ui(ui, |ui| {
                                        for d in Display::ALL {
                                            ui.selectable_value(&mut a.display, d, d.label());
                                        }
                                    });
                                });
                            });
                            if a.settings_ui(ui, &self.names) {
                                changed = Some(i);
                            }
                            let r = a.results();
                            if let Some(e) = &r.error {
                                banner(ui, e, Note::Bad);
                            }
                            if r.skipped {
                                banner(ui, "Decoding could not keep up with the capture: some of the signal was skipped.", Note::Warn);
                            }
                            ui.add_space(4.0);
                            // at the end, it follows the newest results
                            egui::ScrollArea::vertical().max_height(260.0).auto_shrink([false, true]).stick_to_bottom(!r.done).show_rows(ui, 18.0, r.frames.len(), |ui, rows| {
                                for f in r.frames.range(rows.start..rows.end.min(r.frames.len())) {
                                    if result_row(ui, f, a.display, rate, reference) {
                                        go = Some((f.start, f.end()));
                                    }
                                }
                            });
                        });
                    });
                }
                self.poll_export(ui.ctx());
                if let Some(i) = changed {
                    self.decode(i..i + 1);
                }
                if let Some(i) = save {
                    self.export_results(i, rate, reference);
                }
                if let Some(i) = remove {
                    self.analysers.remove(i);
                }
                if let Some((a, b)) = go {
                    let (a, b) = (a as f64 / rate, b as f64 / rate);
                    self.view_span = ((b - a) * 6.0).max(50.0 / rate);
                    self.view_start = (a + b) / 2.0 - self.view_span / 2.0;
                    self.follow_live = false;
                    self.page = Page::Capture;
                }
            });
        });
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

/// One result; true when clicked.
fn result_row(ui: &mut egui::Ui, f: &Frame, display: Display, rate: f64, reference: u64) -> bool {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 18.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, 3, theme::HOVER_BG());
    }
    let p = ui.painter();
    let text = |x: f32, s: String, c: Color32| p.text(pos2(r.left() + x, r.center().y), Align2::LEFT_CENTER, s, FontId::proportional(13.0), c);
    text(4.0, format::time((f.start as f64 - reference as f64) / rate), theme::TEXT20());
    if f.end() > f.start {
        text(100.0, format::time((f.end() - f.start) as f64 / rate), theme::TEXT30());
    }
    let q = Rect::from_center_size(pos2(r.left() + 196.0, r.center().y), egui::vec2(8.0, 8.0));
    p.rect_filled(q, 2, theme::channel(f.channel()));
    text(210.0, f.kind().into(), theme::TEXT20());
    text(300.0, f.text(display), if f.error { theme::NEGATIVE() } else { theme::TEXT10() });
    resp.clicked()
}

/// Draws the results on channel `ch` in `strip` (samples s0 to s1 are in view).
pub(super) fn draw_frames(p: &egui::Painter, frames: &VecDeque<Frame>, display: Display, ch: usize, cap: &Capture, (s0, s1): (u64, u64), strip: Rect, to_x: &impl Fn(f64) -> f32) {
    let rate = cap.sample_rate as f64;
    let x = |s: u64| to_x(s as f64 / rate);
    // frames are in start order; some before the view may reach into it
    let mut i = frames.partition_point(|f| f.start < s0).saturating_sub(16);
    let fill = theme::channel(ch);
    // samples, not the part of the view the capture covers
    let per_pixel = rate / (to_x(1.0) - to_x(0.0)).max(1e-6) as f64;
    while i < frames.len() && frames[i].start <= s1 {
        let f = &frames[i];
        i += 1;
        if f.channel() != ch {
            continue;
        }
        let (a, b) = (x(f.start), x(f.end()));
        let fill = if f.error { theme::NEGATIVE() } else { fill };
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
                    p.rect_filled(Rect::from_min_max(pos2(a, strip.top()), pos2(a + 1.5, strip.bottom())), 0, theme::NEGATIVE());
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
        let label = |t: &str| p.layout_no_wrap(t.into(), FontId::proportional(11.0), theme::TEXT0());
        let text = f.text(display);
        let mut g = label(&text);
        if let Some(short) = text.strip_prefix("0x").filter(|_| g.size().x + 6.0 > r.width()) {
            g = label(short);
        }
        // the label as it is, or cut off when the start of it still says something
        if g.size().x + 6.0 <= r.width() {
            p.galley(r.center() - g.size() / 2.0, g, theme::TEXT0());
        } else if r.width() > 26.0 {
            p.with_clip_rect(r.shrink(3.0).intersect(p.clip_rect())).galley(pos2(r.left() + 4.0, r.center().y - g.size().y / 2.0), g, theme::TEXT0());
        }
    }
}
