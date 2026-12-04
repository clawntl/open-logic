//! Update button and window, carried over from CAN Bench
//! (https://github.com/clawntl/can-bench, AGPL-3.0-or-later).

use super::pages::banner;
use super::{App, Note};
use crate::{theme, update};
use egui::{Color32, RichText};
use std::sync::mpsc::Receiver;

/// State of the in-app updater (header button and Updates window).
#[derive(Default)]
pub(super) struct Upd {
    rx: Option<Receiver<update::Ev>>,
    latest: Option<update::Release>,
    /// last check / install result: (text, is error)
    status: Option<(String, bool)>,
    progress: Option<(f32, String)>,
    installing: bool,
    installed: bool,
    pub(super) window: bool,
    /// check at start (saved in update-check.txt)
    pub(super) auto: bool,
    /// the window has been opened once for a new version (so it does not pop up again)
    prompted: bool,
}

impl Upd {
    pub(super) fn load() -> Self {
        Self { auto: theme::setting("update-check").as_deref() != Some("off"), ..Default::default() }
    }
}

impl App {
    /// Version in the header; green once there is a newer one.
    pub(super) fn update_button(&mut self, ui: &mut egui::Ui) {
        match self.upd.latest.as_ref().filter(|r| r.newer()) {
            Some(rel) => {
                let b = egui::Button::new(RichText::new(format!("⬆  Update to {}", rel.version)).color(Color32::WHITE).strong()).fill(theme::GO());
                if ui.add(b).on_hover_text("A new version of CAN Bench is available").clicked() {
                    self.upd.window = true;
                }
            }
            None => {
                let text = if self.upd.rx.is_some() && !self.upd.installing {
                    format!("v{} · checking…", update::VERSION)
                } else {
                    format!("v{} · Updates", update::VERSION)
                };
                let b = egui::Button::new(RichText::new(text).color(Color32::WHITE))
                    .fill(theme::HEADER_BUTTON)
                    .stroke(egui::Stroke::new(1.0, theme::HEADER_STROKE));
                if ui.add(b).on_hover_text("Version, release notes and updates").clicked() {
                    self.upd.window = true;
                }
            }
        }
    }

    pub(super) fn check_update(&mut self) {
        let c = self.ctx.clone();
        self.upd.rx = Some(update::check(move || c.request_repaint()));
        self.upd.status = Some(("Checking GitHub for a new version…".into(), false));
    }

    pub(super) fn poll_upd(&mut self) {
        let Some(rx) = &self.upd.rx else { return };
        let mut evs = Vec::new();
        while let Ok(e) = rx.try_recv() {
            evs.push(e);
        }
        for e in evs {
            match e {
                update::Ev::Checked(Ok(rel)) => {
                    // a new version found (at start or by hand): show it once
                    if rel.newer() && !self.upd.prompted {
                        self.upd.prompted = true;
                        self.upd.window = true;
                    }
                    self.upd.status = Some(if rel.newer() {
                        (format!("Version {} is available (you have {}).", rel.version, update::VERSION), false)
                    } else {
                        (format!("Open Logic is up to date (latest release: {}).", rel.version), false)
                    });
                    self.upd.latest = Some(rel);
                    self.upd.rx = None;
                }
                update::Ev::Checked(Err(e)) => {
                    self.upd.status = Some((format!("Update check failed: {e}"), true));
                    self.upd.rx = None;
                }
                update::Ev::Progress(p, s) => self.upd.progress = Some((p, s)),
                update::Ev::Installed => {
                    self.upd.installing = false;
                    self.upd.installed = true;
                    self.upd.progress = None;
                    self.upd.status = Some(("Update installed. Save your capture, then restart Open Logic to use the new version.".into(), false));
                    self.upd.rx = None;
                }
                update::Ev::QuitForInstaller => {
                    // the installer waits for this process to end, replaces it and starts the new one
                    self.runner.stop();
                    self.remember_workspace();
                    std::process::exit(0);
                }
                update::Ev::Failed(e) => {
                    self.upd.installing = false;
                    self.upd.progress = None;
                    self.upd.status = Some((format!("Update failed: {e}"), true));
                    self.upd.rx = None;
                }
            }
        }
    }

    pub(super) fn update_window(&mut self, ctx: &egui::Context) {
        let mut open = self.upd.window;
        let logo = self.logo_texture();
        let kind = update::install_kind();
        let busy = self.upd.rx.is_some();
        // replacing the program ends a capture, so not while one runs
        let capturing = self.runner.is_running();
        let newer = self.upd.latest.as_ref().filter(|r| r.newer()).cloned();
        egui::Window::new("Open Logic updates")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size([520.0, 0.0])
            .anchor(egui::Align2::CENTER_TOP, [0.0, 70.0])
            .show(ctx, |ui| {
                // who and what
                ui.horizontal(|ui| {
                    ui.image((logo.id(), egui::vec2(52.0, 52.0)));
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Open Logic").strong().size(20.0));
                        ui.label(RichText::new(format!("Version {} · {}", update::VERSION, kind.describe())).color(theme::TEXT20()));
                    });
                });
                ui.add_space(8.0);

                // status
                if self.upd.installed {
                    banner(ui, "✔  Update installed. Save your capture, then restart Open Logic to use it.", Note::Good);
                } else if let Some(rel) = &newer {
                    banner(ui, &format!("⬆  Version {} is available — you have {}.", rel.version, update::VERSION), Note::Good);
                } else if busy {
                    banner(ui, "Checking GitHub for a new version…", Note::Info);
                } else if let Some((s, err)) = &self.upd.status {
                    banner(ui, s, if *err { Note::Warn } else { Note::Info });
                }
                if let Some((p, s)) = &self.upd.progress {
                    ui.add_space(6.0);
                    ui.add(empty_bar(egui::ProgressBar::new(*p), *p).text(s.as_str()).corner_radius(6.0));
                }

                // what's new
                if let Some(rel) = newer.as_ref().filter(|r| !r.notes.trim().is_empty()) {
                    ui.add_space(8.0);
                    ui.label(RichText::new(format!("What's new in {}", rel.tag)).strong().size(15.0));
                    egui::Frame::new()
                        .fill(theme::th(0xF8F9FC, 0x20232A))
                        .stroke(egui::Stroke::new(1.0, theme::CARD_STROKE()))
                        .corner_radius(6.0)
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical().max_height(280.0).min_scrolled_height(280.0).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                release_notes(ui, &rel.notes);
                            });
                        });
                }

                // actions
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if self.upd.installed {
                        let b = egui::Button::new(RichText::new("⟳  Restart now").strong().size(15.0).color(Color32::WHITE)).fill(theme::GO()).min_size(egui::vec2(150.0, 34.0));
                        if ui.add(b).clicked() {
                            match update::restart() {
                                Ok(()) => {
                                    self.runner.stop();
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                                Err(e) => self.upd.status = Some((e, true)),
                            }
                        }
                    } else if let Some(rel) = &newer {
                        let can = rel.asset(kind).is_some();
                        let b = egui::Button::new(RichText::new(format!("⬇  Install {}", rel.version)).strong().size(15.0).color(Color32::WHITE))
                            .fill(theme::GO())
                            .min_size(egui::vec2(170.0, 34.0));
                        let r = ui.add_enabled(!busy && can && !capturing, b);
                        let r = if can {
                            r.on_disabled_hover_text("Stop the capture first").on_hover_text(match kind {
                                update::Install::WindowsSetup => "Downloads the installer and runs it; Open Logic closes and restarts. Save your capture first",
                                update::Install::Pacman => "Downloads the package and installs it with pacman (asks for your password)",
                                _ => "Downloads the new version and replaces this one",
                            })
                        } else {
                            r.on_disabled_hover_text("This release has no download for this installation; use the release page")
                        };
                        if r.clicked() {
                            let c = ctx.clone();
                            self.upd.installing = true;
                            self.upd.status = Some((format!("Installing {}…", rel.version), false));
                            self.upd.rx = Some(update::install(rel.clone(), move || c.request_repaint()));
                        }
                        if !rel.page.is_empty() {
                            ui.hyperlink_to("Release page", &rel.page);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add_enabled(!busy && !self.upd.installed, egui::Button::new("⟳  Check now")).clicked() {
                            self.check_update();
                        }
                    });
                });
                ui.add_space(8.0);
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut self.upd.auto, "Check for updates when Open Logic starts").changed() {
                        theme::save_setting("update-check", if self.upd.auto { "on" } else { "off" });
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.hyperlink_to("All releases", format!("https://github.com/{}/releases", update::REPO));
                    });
                });
            });
        if !self.upd.installing {
            self.upd.window = open;
        }
    }

    pub(super) fn logo_texture(&mut self) -> egui::TextureHandle {
        let ctx = &self.ctx;
        self.logo
            .get_or_insert_with(|| {
                let img = image::load_from_memory(include_bytes!("../../assets/icon-256.png")).map(|i| i.into_rgba8()).unwrap_or_else(|_| image::RgbaImage::new(1, 1));
                let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                ctx.load_texture("logo", ci, egui::TextureOptions::LINEAR)
            })
            .clone()
    }
}

fn empty_bar(bar: egui::ProgressBar, value: f32) -> egui::ProgressBar {
    if value <= 0.0 { bar.fill(Color32::TRANSPARENT) } else { bar }
}

/// Release notes (GitHub Markdown) as readable text: headings, bullets (with their wrapped lines
/// joined), tables; emphasis and code marks removed.
fn release_notes(ui: &mut egui::Ui, md: &str) {
    enum Block {
        Heading(String),
        Bullet(usize, String),
        Para(String),
        Table(String),
        Gap,
    }
    let clean = |t: &str| t.replace("**", "").replace(['`', '*'], "").replace("\\", "");
    let mut blocks: Vec<Block> = Vec::new();
    for line in md.lines() {
        let t = line.trim();
        let indent = line.len() - line.trim_start().len();
        if t.is_empty() {
            blocks.push(Block::Gap);
        } else if let Some(h) = t.strip_prefix('#') {
            blocks.push(Block::Heading(clean(h.trim_start_matches('#').trim())));
        } else if let Some(item) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
            blocks.push(Block::Bullet(indent, clean(item)));
        } else if t.starts_with('|') {
            if !t.trim_start_matches('|').trim_start().starts_with("---") {
                blocks.push(Block::Table(clean(t)));
            }
        } else {
            // a wrapped line continues the bullet or paragraph above it
            match blocks.last_mut() {
                Some(Block::Bullet(_, text)) | Some(Block::Para(text)) => {
                    text.push(' ');
                    text.push_str(&clean(t));
                }
                _ => blocks.push(Block::Para(clean(t))),
            }
        }
    }
    for b in blocks {
        match b {
            Block::Gap => ui.add_space(4.0),
            Block::Heading(h) => {
                ui.add_space(2.0);
                ui.label(RichText::new(h).strong().size(14.5));
            }
            Block::Bullet(indent, text) => {
                ui.horizontal_top(|ui| {
                    ui.add_space(indent as f32 * 4.0);
                    ui.label("•");
                    ui.add(egui::Label::new(text).wrap());
                });
            }
            Block::Para(text) => {
                ui.add(egui::Label::new(text).wrap());
            }
            Block::Table(row) => {
                let cells: Vec<&str> = row.trim_matches('|').split('|').map(str::trim).collect();
                ui.horizontal_wrapped(|ui| {
                    for (k, c) in cells.iter().enumerate() {
                        if k > 0 {
                            ui.label(RichText::new("·").color(theme::TEXT20()));
                        }
                        ui.label(*c);
                    }
                });
            }
        }
    }
}
