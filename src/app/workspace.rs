//! Workspaces: capture settings, channel names and analysers, saved to a file. The last one in
//! use comes back when the app starts.

use super::{default_name, renumber, App};
use crate::analysers::{Instance, Saved};
use crate::capture::TriggerKind;
use crate::theme;
use egui::Ui;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const EXT: &str = "olworkspace";
const FORMAT: &str = "open-logic-workspace";

#[derive(Clone, Serialize, Deserialize)]
struct Workspace {
    format: String,
    version: u32,
    rate: u64,
    /// 0 looping, 1 timer, 2 trigger
    mode: usize,
    buffer_s: f64,
    duration_s: f64,
    trigger_channel: usize,
    trigger: TriggerKind,
    after_s: f64,
    before_s: f64,
    /// Default names count from 0 here.
    names: Vec<String>,
    hidden: Vec<bool>,
    analysers: Vec<Saved>,
}

fn folder() -> PathBuf {
    theme::config_dir().join("workspaces")
}
fn last_file() -> PathBuf {
    theme::config_dir().join(format!("last.{EXT}"))
}

fn read(path: &Path) -> Result<Workspace, String> {
    let s = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let w: Workspace = serde_json::from_str(&s).map_err(|e| format!("Not a workspace file: {e}"))?;
    if w.format != FORMAT {
        return Err("Not an Open Logic workspace".into());
    }
    if w.version > 1 {
        return Err("This workspace needs a newer version of Open Logic.".into());
    }
    Ok(w)
}

/// Through a second file, so a crash can't leave half a workspace.
fn write(path: &Path, w: &Workspace) -> Result<(), String> {
    let text = serde_json::to_string_pretty(w).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, path)).map_err(|e| e.to_string())
}

/// Workspaces in the workspace folder, by name.
fn list() -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = std::fs::read_dir(folder())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == EXT))
        .filter_map(|p| Some((p.file_stem()?.to_string_lossy().to_string(), p)))
        .collect();
    v.sort();
    v
}

impl App {
    fn workspace(&self) -> Workspace {
        Workspace {
            format: FORMAT.into(),
            version: 1,
            rate: self.rate,
            mode: self.mode_idx,
            buffer_s: self.buffer_s,
            duration_s: self.duration_s,
            trigger_channel: self.trig_ch,
            trigger: self.trig_kind,
            after_s: self.after_s,
            before_s: self.pre_s,
            names: renumber(&self.names, self.first_ch, 0),
            hidden: self.hidden.clone(),
            analysers: self.analysers.iter().map(|a| a.save()).collect(),
        }
    }

    /// Returns what could not be taken over.
    fn apply_workspace(&mut self, w: Workspace) -> Vec<String> {
        let num = |v: f64, lo: f64, hi: f64, now: f64| if v.is_finite() { v.clamp(lo, hi) } else { now };
        self.rate = if self.rates.contains(&w.rate) { w.rate } else { self.rate };
        self.mode_idx = w.mode.min(2);
        // the ranges of the fields in Device Settings
        self.buffer_s = num(w.buffer_s, 0.01, 60.0, self.buffer_s);
        self.duration_s = num(w.duration_s, 0.001, 600.0, self.duration_s);
        self.after_s = num(w.after_s, 0.0001, 600.0, self.after_s);
        self.pre_s = num(w.before_s, 0.0, 10.0, self.pre_s);
        self.trig_kind = w.trigger;
        // as many channels as now
        let n = self.names.len();
        let mut names = w.names;
        names.truncate(n);
        names.extend((names.len()..n).map(|i| default_name(i, 0)));
        self.names = renumber(&names, 0, self.first_ch);
        self.hidden = (0..n).map(|i| w.hidden.get(i).copied().unwrap_or(false)).collect();
        self.trig_ch = w.trigger_channel.min(n.saturating_sub(1));
        let mut problems = Vec::new();
        self.analysers.clear();
        for s in &w.analysers {
            match Instance::load(s) {
                Ok(a) => self.analysers.push(a),
                Err(e) => problems.push(e),
            }
        }
        self.decode_all();
        problems
    }

    /// Remember the workspace for the next start (not from screenshots and tests).
    pub(super) fn remember_workspace(&self) {
        if self.screenshot.is_none() {
            let _ = std::fs::create_dir_all(theme::config_dir());
            let _ = write(&last_file(), &self.workspace());
        }
    }
    pub(super) fn restore_workspace(&mut self) {
        if self.screenshot.is_some() || !last_file().exists() {
            return;
        }
        let problems = read(&last_file()).map(|w| self.apply_workspace(w)).unwrap_or_else(|e| vec![e]);
        for p in problems {
            self.log.push((super::Note::Warn, format!("The last workspace was not fully restored: {p}")));
        }
    }

    fn load_workspace(&mut self, ctx: &egui::Context, path: &Path) {
        let name = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let msg = match read(path).map(|w| self.apply_workspace(w)) {
            Ok(p) if p.is_empty() => format!("Workspace {name} loaded"),
            Ok(p) => format!("Workspace {name} loaded, except: {}", p.join(", ")),
            Err(e) => e,
        };
        self.toast(ctx, msg);
    }

    pub(super) fn workspace_menu(&mut self, ui: &mut Ui) {
        let busy = self.runner.is_running() || self.opening.is_some();
        ui.menu_button("Workspaces", |ui| {
            if ui.button("Save workspace…").on_hover_text("Capture settings, channel names and analysers").clicked() {
                ui.close();
                let _ = std::fs::create_dir_all(folder());
                if let Some(p) = rfd::FileDialog::new().add_filter("Open Logic workspace", &[EXT]).set_directory(folder()).set_file_name(format!("workspace.{EXT}")).save_file() {
                    let r = write(&p, &self.workspace());
                    self.toast(ui.ctx(), r.map(|_| "Workspace saved".to_string()).unwrap_or_else(|e| e));
                }
            }
            ui.add_enabled_ui(!busy, |ui| {
                if ui.button("Open workspace…").clicked() {
                    ui.close();
                    let _ = std::fs::create_dir_all(folder());
                    if let Some(p) = rfd::FileDialog::new().add_filter("Open Logic workspace", &[EXT]).set_directory(folder()).pick_file() {
                        self.load_workspace(ui.ctx(), &p);
                    }
                }
                let saved = list();
                if !saved.is_empty() {
                    ui.separator();
                }
                for (name, path) in saved {
                    if ui.button(name).clicked() {
                        ui.close();
                        self.load_workspace(ui.ctx(), &path);
                    }
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let cc = eframe::CreationContext::_new_kittest(egui::Context::default());
        App::new(&cc, Some(PathBuf::from("unused.png")))
    }

    #[test]
    fn round_trip() {
        let mut a = app();
        a.first_ch = 1;
        a.names = (0..8).map(|i| default_name(i, 1)).collect();
        a.names[2] = "SDA".into();
        a.hidden[7] = true;
        a.mode_idx = 2;
        a.rate = 1_000_000;
        a.trig_ch = 3;
        for k in crate::analysers::KINDS {
            a.analysers.push(Instance::new(k));
        }
        let path = std::env::temp_dir().join(format!("open-logic-ws-{}.{EXT}", std::process::id()));
        write(&path, &a.workspace()).unwrap();
        // over an existing file too
        write(&path, &a.workspace()).unwrap();
        let mut b = app();
        b.first_ch = 0;
        assert!(b.apply_workspace(read(&path).unwrap()).is_empty());
        let _ = std::fs::remove_file(&path);
        // shown with b's own numbering
        assert_eq!((b.names[0].as_str(), b.names[2].as_str()), ("Channel 0", "SDA"));
        assert!(b.hidden[7]);
        assert_eq!((b.mode_idx, b.rate, b.trig_ch, b.analysers.len()), (2, 1_000_000, 3, crate::analysers::KINDS.len()));
    }

    #[test]
    fn odd_files() {
        let mut a = app();
        let mut w = a.workspace();
        w.names.truncate(3);
        w.hidden.clear();
        (w.mode, w.trigger_channel, w.rate, w.buffer_s) = (9, 99, 7, -1.0);
        w.analysers = serde_json::from_str(r#"[{"kind":"Nope","settings":{},"display":"Hex","on_graph":true},{"kind":"SPI","settings":{"bits":999},"display":"Hex","on_graph":true}]"#).unwrap();
        assert_eq!(a.apply_workspace(w).len(), 1);
        assert_eq!((a.names.len(), a.hidden.len(), a.mode_idx, a.trig_ch, a.rate, a.buffer_s, a.analysers.len()), (8, 8, 2, 7, 24_000_000, 0.01, 1));
        let path = std::env::temp_dir().join(format!("open-logic-bad-{}.{EXT}", std::process::id()));
        std::fs::write(&path, "{").unwrap();
        assert!(read(&path).is_err());
        let _ = std::fs::remove_file(&path);
    }
}
