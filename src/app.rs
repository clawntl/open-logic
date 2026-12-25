//! The window's state and what it does; the pages are in the files next to this one.

mod analysers;
mod capture;
mod device;
mod graph;
mod panel;
mod sessions;
mod shell;
mod workspace;

pub use shell::Restart;

use crate::capture::{Capture, TriggerKind};
use crate::devices::{self, Device, DeviceInfo};
use crate::session::{Mode, Runner, State};
use crate::settings::{self, Look, Settings};
use crate::format;
use eframe::egui::{self, Ui};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use tidy_store::Store;
use tidy_update_ui::Updates;

const MAX_PX_PER_SAMPLE: f64 = 25.0;
const MIN_SAMPLES_ON_SCREEN: f64 = 20.0;
const FIT_MARGIN: f64 = 0.1;

/// The pages, picked at the left.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Capture,
    Analysers,
    Device,
    Settings,
}

/// What the panel next to the graph shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    Setup,
    Measure,
    Results,
    Notes,
}

#[derive(Clone, Copy, PartialEq)]
enum Note {
    Info,
    Good,
    Warn,
    Bad,
}

/// What to do once the analyser is open.
#[derive(Clone, Copy, PartialEq)]
enum Opening {
    Capture,
    Firmware,
}

type OpenResult = Result<Box<dyn Device>, String>;

struct RangeMeas {
    a: f64,
    b: f64,
    colour: usize,
}

pub struct App {
    ctx: egui::Context,
    /// Not for a picture or a test: nothing is saved then.
    live: bool,
    settings: Store<Settings>,
    /// `--look` for this run, and what was set then: a new choice ends it.
    look_once: Option<(Look, Look)>,
    section: shell::Section,
    updates: Updates,
    look_for_updates: bool,
    restart: Restart,
    device_list: Vec<DeviceInfo>,
    selected: Option<DeviceInfo>,
    device: Option<Box<dyn Device>>,
    device_error: Option<String>,
    rates: Vec<u64>,
    rate: u64,
    mode_idx: usize,
    buffer_s: f64,
    duration_s: f64,
    trig_ch: usize,
    trig_kind: TriggerKind,
    after_s: f64,
    pre_s: f64,
    runner: Runner,
    names: Vec<String>,
    hidden: Vec<bool>,
    /// Number shown for the first channel: 0 or 1.
    first_ch: usize,
    analysers: Vec<crate::analysers::Instance>,
    /// The analyser whose results are shown.
    chosen: usize,
    /// Picking a new one, by this name.
    adding: bool,
    find: String,
    /// How many results were exported, when that is done.
    exporting: Option<Receiver<Result<u64, String>>>,
    view_start: f64,
    view_span: f64,
    follow_live: bool,
    page: Page,
    opening: Option<(Opening, DeviceInfo, Receiver<OpenResult>)>,
    log: Vec<(Note, String)>,
    log_open: bool,
    panel: Panel,
    markers: [Option<f64>; 2],
    placing_marker: Option<usize>,
    ranges: Vec<RangeMeas>,
    drag_range: Option<f64>,
    notes: String,
    toast: Option<(String, f64)>,
    file_path: Option<PathBuf>,
    /// Nothing would be lost by closing this session.
    saved: bool,
    /// Every session; the entry of the one on screen is a placeholder (see `swap_session`).
    sessions: Vec<sessions::Session>,
    active: usize,
    next_session: usize,
    title: String,
    closing: Option<usize>,
}

impl App {
    pub fn new(ctx: &egui::Context, args: Vec<String>, live: bool, restart: Restart) -> Self {
        let flag = |n: &str| args.iter().any(|a| a == n);
        let value = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)).map(String::as_str);
        let settings = settings::open();
        let look = match value("--look") {
            Some("light") => Some(Look::Light),
            Some("dark") => Some(Look::Dark),
            _ if flag("--light") => Some(Look::Light),
            _ => flag("--dark").then_some(Look::Dark),
        };
        let look_once = look.map(|l| (l, settings.value.look));
        let device_list = devices::scan_all();
        let selected = device_list.iter().find(|d| d.driver != "demo").or(device_list.first()).cloned();
        let selected = if flag("--demo") { device_list.iter().find(|d| d.driver == "demo").cloned() } else { selected };
        let rate = 24_000_000;
        let first_ch = if flag("--from-1") { 1 } else if flag("--from-0") { 0 } else { usize::from(settings.value.from_one) };
        let page = if flag("--updates") || flag("--settings") {
            Page::Settings
        } else if flag("--firmware") || flag("--device") {
            Page::Device
        } else if flag("--analysers") {
            Page::Analysers
        } else {
            Page::Capture
        };
        let mut app = Self {
            ctx: ctx.clone(),
            live,
            settings,
            look_once,
            section: if flag("--updates") { shell::Section::Updates } else { shell::Section::General },
            updates: shell::updates(),
            look_for_updates: live && !flag("--no-update-check"),
            restart,
            device_list,
            selected,
            device: None,
            device_error: None,
            rates: devices::fx2::RATES.to_vec(),
            rate,
            mode_idx: 0,
            buffer_s: 1.0,
            duration_s: 1.0,
            trig_ch: 0,
            trig_kind: TriggerKind::Falling,
            after_s: 0.1,
            pre_s: 0.05,
            runner: Runner::new(Capture::new(rate, 8)),
            names: (0..8).map(|i| default_name(i, first_ch)).collect(),
            hidden: vec![false; 8],
            first_ch,
            analysers: Vec::new(),
            chosen: 0,
            adding: false,
            find: String::new(),
            exporting: None,
            view_start: 0.0,
            view_span: 400e-6,
            follow_live: false,
            page,
            opening: None,
            log: Vec::new(),
            log_open: false,
            panel: match value("--panel") {
                Some("measure") => Panel::Measure,
                Some("results") => Panel::Results,
                Some("notes") => Panel::Notes,
                _ => Panel::Setup,
            },
            markers: [None, None],
            placing_marker: None,
            ranges: Vec::new(),
            drag_range: None,
            notes: String::new(),
            toast: None,
            file_path: None,
            saved: true,
            sessions: vec![sessions::Session::empty(String::new(), Vec::new())],
            active: 0,
            next_session: 1,
            title: "Session 0".into(),
            closing: None,
        };
        app.restore_workspace();
        // for the pictures: `--add I2C`
        for name in args.windows(2).filter(|a| a[0] == "--add").map(|a| &a[1]) {
            match crate::analysers::KINDS.iter().find(|k| k.name == name) {
                Some(k) => app.add_analyser(k),
                None => eprintln!("There is no analyser called {name}"),
            }
        }
        if flag("--start") {
            app.start_capture();
        }
        app
    }

    fn mode(&self) -> Mode {
        match self.mode_idx {
            0 => Mode::Looping { buffer_s: self.buffer_s },
            2 => Mode::Trigger { ch: self.trig_ch, kind: self.trig_kind, after_s: self.after_s, pre_s: self.pre_s },
            _ => Mode::Timer { duration_s: self.duration_s },
        }
    }

    fn mode_summary(&self) -> String {
        match self.mode() {
            Mode::Looping { buffer_s } => format!("Looping, {} buffer", format::time(buffer_s)),
            Mode::Timer { duration_s } => format!("Timer, {}", format::time(duration_s)),
            Mode::Trigger { ch, kind, .. } => format!("Trigger, {} on {}", kind.label(), self.names.get(ch).cloned().unwrap_or_default()),
        }
    }

    fn start_capture(&mut self) {
        let Some(info) = self.selected.clone() else {
            self.device_error = Some("No device selected".into());
            return;
        };
        if self.device.as_ref().map(|d| d.info() != &info).unwrap_or(true) {
            self.open_device(info, Opening::Capture, false);
            return;
        }
        if !self.rates.contains(&self.rate) {
            self.rate = self.rates[0];
        }
        let dev = self.device.take().unwrap();
        self.device_error = None;
        // results of the capture before
        for a in &mut self.analysers {
            a.clear();
        }
        match self.runner.start(dev, self.rate, self.mode()) {
            Ok(()) => {
                self.remember_workspace();
                self.follow_live = true;
                self.saved = false;
                self.decode_all();
                self.markers = [None, None];
                self.ranges.clear();
            }
            Err((e, dev)) => {
                // Open it again next time: it may have been unplugged or reset.
                drop(dev);
                self.fail(e);
            }
        }
    }

    fn fail(&mut self, e: String) {
        self.log.push((Note::Bad, e.clone()));
        self.device_error = Some(e);
        self.show_panel(Panel::Setup);
    }

    /// Open the analyser on a thread: loading the firmware takes a second or so.
    fn open_device(&mut self, info: DeviceInfo, then: Opening, reload: bool) {
        if self.opening.is_some() || self.runner.is_running() {
            return;
        }
        let Some(driver) = devices::find_driver(info.driver) else { return };
        self.device = None;
        self.device_error = None;
        self.log.push((Note::Info, if reload { "Loading the firmware\u{2026}".into() } else { format!("Opening {}\u{2026}", info.name) }));
        let (tx, rx) = channel();
        let (ctx, i) = (self.ctx.clone(), info.clone());
        std::thread::spawn(move || {
            let _ = tx.send(if reload { driver.reload(&i) } else { driver.open(&i) });
            ctx.request_repaint();
        });
        self.opening = Some((then, info, rx));
    }

    fn poll_opening(&mut self) {
        let Some((then, info, rx)) = &self.opening else { return };
        let (then, same) = (*then, self.selected.as_ref() == Some(info));
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("Opening the analyser failed".into()),
        };
        self.opening = None;
        match result {
            Ok(_) if !same => {} // another device was picked meanwhile
            Ok(d) => {
                self.rates = d.sample_rates();
                while self.names.len() < d.channel_count() {
                    self.names.push(default_name(self.names.len(), self.first_ch));
                    self.hidden.push(false);
                }
                let what: Vec<String> = d.details().iter().map(|(k, v)| format!("{k} {v}")).collect();
                self.log.push((Note::Good, format!("{} is ready. {}", d.info().name, what.join(", "))));
                self.device = Some(d);
                if then == Opening::Capture {
                    self.start_capture();
                }
            }
            Err(e) => self.fail(e),
        }
    }

    fn rescan(&mut self) {
        self.device_list = devices::scan_all();
        let gone = self.selected.as_ref().is_some_and(|s| !self.device_list.contains(s));
        let real = self.device_list.iter().find(|d| d.driver != "demo").cloned();
        if gone || (self.selected.as_ref().is_some_and(|s| s.driver == "demo") && real.is_some()) {
            if gone {
                self.device = None;
            }
            self.selected = real.or(self.device_list.first().cloned());
        }
    }

    /// The capture ended: keep the device open, unless it failed (the next start reopens it).
    fn take_back(&mut self, d: Box<dyn Device>) {
        let failed = match &self.runner.shared.lock().unwrap().state {
            State::Failed(e) => Some(e.clone()),
            _ => None,
        };
        match failed {
            Some(e) => {
                drop(d);
                self.fail(e);
            }
            None => self.device = Some(d),
        }
    }

    fn stop_capture(&mut self) {
        if let Some(d) = self.runner.stop() {
            self.take_back(d);
        }
        self.follow_live = false;
        self.zoom_fit();
    }

    fn zoom_fit(&mut self) {
        let c = &self.runner.shared.lock().unwrap().capture;
        if c.is_empty() {
            return;
        }
        let d = c.duration_s();
        self.view_start = c.seconds(c.start as f64) - d * FIT_MARGIN / 2.0;
        self.view_span = d * (1.0 + FIT_MARGIN);
    }

    fn clamp_view(&mut self, rate: u64, width_px: f32) {
        let min_span = (MIN_SAMPLES_ON_SCREEN / rate as f64).max(width_px as f64 / (MAX_PX_PER_SAMPLE * rate as f64));
        self.view_span = self.view_span.clamp(min_span, 1e5);
    }

    fn toast(&mut self, ctx: &egui::Context, msg: impl Into<String>) {
        self.toast = Some((msg.into(), ctx.input(|i| i.time) + 4.0));
    }

    fn show_panel(&mut self, panel: Panel) {
        self.panel = panel;
        self.settings.value.panel = true;
    }

    /// Number the channels from 0 or from 1.
    fn number_from(&mut self, first: usize) {
        self.names = renumber(&self.names, self.first_ch, first);
        for s in &mut self.sessions {
            s.names = renumber(&s.names, self.first_ch, first);
        }
        self.first_ch = first;
        self.settings.value.from_one = first == 1;
    }

    fn reference_time(&self) -> f64 {
        let g = self.runner.shared.lock().unwrap();
        let c = &g.capture;
        c.seconds(c.trigger.unwrap_or(c.start) as f64)
    }

    fn zoom_at(&mut self, t: f64, factor: f64, rate: u64) {
        let frac = (t - self.view_start) / self.view_span;
        self.view_span *= factor;
        self.clamp_view(rate, 800.0);
        self.view_start = t - frac * self.view_span;
        self.follow_live = false;
    }

    /// Show these samples, with some of what is around them.
    fn show_samples(&mut self, from: u64, to: u64, rate: f64) {
        let (a, b) = (from as f64 / rate, to as f64 / rate);
        self.view_span = ((b - a) * 6.0).max(50.0 / rate);
        self.view_start = (a + b) / 2.0 - self.view_span / 2.0;
        self.follow_live = false;
        self.page = Page::Capture;
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() || self.closing.is_some() {
            return;
        }
        let (space, fit, esc) = ctx.input(|i| (i.key_pressed(egui::Key::Space), i.key_pressed(egui::Key::F), i.key_pressed(egui::Key::Escape)));
        if space {
            self.start_or_stop();
        }
        if fit {
            self.zoom_fit();
        }
        if esc {
            self.placing_marker = None;
        }
    }

    fn start_or_stop(&mut self) {
        if self.runner.is_running() {
            self.stop_capture();
        } else {
            self.start_capture();
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Some(d) = self.runner.poll_finished() {
            self.take_back(d);
            self.follow_live = false;
            self.zoom_fit();
        }
        if self.runner.is_running() {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
        self.poll_opening();
        self.poll_analysers();
        self.poll_export(&ctx);
        if self.opening.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if self.page == Page::Capture {
            self.shortcuts(&ctx);
        }
        self.frame(ui);
        self.close_question(ui);
        self.show_toast(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.runner.stop();
        self.remember_workspace();
        self.save_settings();
    }
}

fn default_name(i: usize, first: usize) -> String {
    format!("Channel {}", i + first)
}

/// Default channel names follow the numbering; names the user typed stay.
fn renumber(names: &[String], from: usize, to: usize) -> Vec<String> {
    names.iter().enumerate().map(|(i, n)| if *n == default_name(i, from) { default_name(i, to) } else { n.clone() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbering() {
        let zero: Vec<String> = (0..8).map(|i| default_name(i, 0)).collect();
        let mut one = renumber(&zero, 0, 1);
        assert_eq!((one[0].as_str(), one[7].as_str()), ("Channel 1", "Channel 8"));
        assert_eq!(renumber(&one, 1, 0), zero);
        one[2] = "SDA".into();
        assert_eq!(renumber(&one, 1, 0)[2], "SDA");
    }
}
