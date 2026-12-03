use crate::analyzers::{self, Analyzer, Display, Frame};
use crate::capture::{Capture, TriggerKind};
use crate::devices::{self, Device, DeviceInfo};
use crate::session::{Mode, Runner, State};
use crate::{fileio, format, theme};
use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    Device,
    Analyzers,
    Measurements,
    Notes,
    About,
}

impl Panel {
    const ALL: [Panel; 5] = [Panel::Device, Panel::Analyzers, Panel::Measurements, Panel::Notes, Panel::About];
    fn title(self) -> &'static str {
        match self {
            Panel::Device => "Device Settings",
            Panel::Analyzers => "Analyzers",
            Panel::Measurements => "Measurements",
            Panel::Notes => "Capture Notes",
            Panel::About => "About & Help",
        }
    }
}

struct AnalyzerSlot {
    a: Box<dyn Analyzer>,
    display: Display,
    frames: Vec<Frame>,
    decoded_gen: u64,
    dirty: bool,
    color: usize,
    open: bool,
}

struct RangeMeas {
    a: f64,
    b: f64,
    color: usize,
}

struct Screenshot {
    path: PathBuf,
    frames: u32,
    requested: bool,
    done: Arc<AtomicBool>,
}

pub struct App {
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
    view_start: f64,
    view_span: f64,
    follow_live: bool,
    analyzers: Vec<AnalyzerSlot>,
    next_color: usize,
    panel: Panel,
    sidebar_open: bool,
    markers: [Option<f64>; 2],
    placing_marker: Option<usize>,
    ranges: Vec<RangeMeas>,
    drag_range: Option<f64>,
    table_filter: String,
    show_terminal: bool,
    notes: String,
    toast: Option<(String, f64)>,
    screenshot: Option<Screenshot>,
    last_decode_time: f64,
    file_path: Option<PathBuf>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, screenshot: Option<PathBuf>) -> Self {
        theme::apply(&cc.egui_ctx);
        let device_list = devices::scan_all();
        let selected = device_list.iter().find(|d| d.driver != "demo").or(device_list.first()).cloned();
        // Start with a demo capture on screen, like opening a saved session.
        let rate = 24_000_000;
        let mut cap = Capture::new(rate, 8);
        let pat = devices::demo::pattern(rate);
        for _ in 0..5 {
            cap.push_raw(&pat, 1);
        }
        let mut app = Self {
            device_list,
            selected,
            device: None,
            device_error: None,
            rates: devices::fx2::RATES.to_vec(),
            rate,
            mode_idx: 1,
            buffer_s: 1.0,
            duration_s: 1.0,
            trig_ch: 0,
            trig_kind: TriggerKind::Falling,
            after_s: 0.1,
            pre_s: 0.05,
            runner: Runner::new(cap),
            names: (0..8).map(|i| format!("Channel {i}")).collect(),
            hidden: vec![false; 8],
            view_start: 0.0,
            view_span: 400e-6,
            follow_live: false,
            analyzers: Vec::new(),
            next_color: 0,
            panel: Panel::Analyzers,
            sidebar_open: true,
            markers: [None, None],
            placing_marker: None,
            ranges: Vec::new(),
            drag_range: None,
            table_filter: String::new(),
            show_terminal: false,
            notes: String::new(),
            toast: None,
            screenshot: screenshot.map(|path| Screenshot { path, frames: 0, requested: false, done: Arc::new(AtomicBool::new(false)) }),
            last_decode_time: 0.0,
            file_path: None,
        };
        let mut serial = analyzers::Serial::new();
        serial.baud = 1_000_000;
        app.add_analyzer(Box::new(serial), Display::Ascii);
        app.add_analyzer(analyzers::create("I2C", 8), Display::Hex);
        app.add_analyzer(analyzers::create("SPI", 8), Display::Hex);
        for (i, n) in ["UART TX", "I2C SCL", "I2C SDA", "SPI CLK", "SPI MOSI", "SPI MISO", "SPI CS", "PWM"].iter().enumerate() {
            app.names[i] = n.to_string();
        }
        app
    }

    fn add_analyzer(&mut self, a: Box<dyn Analyzer>, display: Display) {
        self.analyzers.push(AnalyzerSlot { a, display, frames: Vec::new(), decoded_gen: 0, dirty: true, color: self.next_color, open: false });
        self.next_color += 1;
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
            self.device = None;
            let Some(driver) = devices::find_driver(info.driver) else { return };
            match driver.open(&info) {
                Ok(d) => {
                    self.rates = d.sample_rates();
                    let n = d.channel_count();
                    while self.names.len() < n {
                        self.names.push(format!("Channel {}", self.names.len()));
                        self.hidden.push(false);
                    }
                    self.device = Some(d);
                }
                Err(e) => {
                    self.device_error = Some(e);
                    self.panel = Panel::Device;
                    self.sidebar_open = true;
                    return;
                }
            }
        }
        if !self.rates.contains(&self.rate) {
            self.rate = self.rates[0];
        }
        let dev = self.device.take().unwrap();
        self.device_error = None;
        match self.runner.start(dev, self.rate, self.mode()) {
            Ok(()) => {
                self.follow_live = true;
                self.markers = [None, None];
                self.ranges.clear();
                for a in &mut self.analyzers {
                    a.frames.clear();
                    a.dirty = true;
                }
            }
            Err((e, dev)) => {
                self.device = Some(dev);
                self.device_error = Some(e);
            }
        }
    }

    fn stop_capture(&mut self) {
        if let Some(d) = self.runner.stop() {
            self.device = Some(d);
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
        self.view_start = c.seconds(c.start as f64) - d * theme::ZOOM_FIT_MARGIN / 2.0;
        self.view_span = d * (1.0 + theme::ZOOM_FIT_MARGIN);
    }

    fn clamp_view(&mut self, rate: u64, width_px: f32) {
        let min_span = (theme::MIN_SAMPLES_ON_SCREEN / rate as f64).max(width_px as f64 / (theme::MAX_PX_PER_SAMPLE * rate as f64));
        self.view_span = self.view_span.clamp(min_span, 1e5);
    }

    fn toast(&mut self, ctx: &egui::Context, msg: impl Into<String>) {
        self.toast = Some((msg.into(), ctx.input(|i| i.time) + 4.0));
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Some(d) = self.runner.poll_finished() {
            self.device = Some(d);
            self.follow_live = false;
            self.zoom_fit();
        }
        if self.runner.is_running() {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
        self.decode_if_needed(&ctx);
        self.shortcuts(&ctx);

        egui::Panel::top("toolbar")
            .exact_size(theme::TOOLBAR_H)
            .frame(egui::Frame::new().fill(theme::HOVER_BG).stroke(Stroke::new(1.0, theme::BORDER20)))
            .show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("bottombar")
            .exact_size(theme::BOTTOM_BAR_H)
            .frame(egui::Frame::new().fill(theme::HOVER_BG).stroke(Stroke::new(1.0, theme::BORDER20)))
            .show(ui, |ui| self.bottom_bar(ui));
        egui::Panel::right("tabs")
            .exact_size(theme::SIDEBAR_TABS_W)
            .resizable(false)
            .frame(egui::Frame::new().fill(theme::HOVER_BG).stroke(Stroke::new(1.0, theme::BORDER20)))
            .show(ui, |ui| self.tab_strip(ui));
        if self.sidebar_open {
            egui::Panel::right("sidebar")
                .default_size(360.0)
                .min_size(theme::SIDEBAR_MIN_W)
                .resizable(true)
                .frame(egui::Frame::new().fill(theme::BG10).inner_margin(12).stroke(Stroke::new(1.0, theme::BORDER20)))
                .show(ui, |ui| self.sidebar(ui));
        }
        egui::CentralPanel::no_frame().show(ui, |ui| self.graph(ui));

        if let Some((msg, until)) = self.toast.clone() {
            if ctx.input(|i| i.time) < until {
                egui::Area::new(egui::Id::new("toast")).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -60.0)).show(&ctx, |ui| {
                    egui::Frame::new().fill(theme::BG30).corner_radius(6).inner_margin(10).stroke(Stroke::new(1.0, theme::BORDER20)).show(ui, |ui| {
                        ui.label(msg);
                    });
                });
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
            } else {
                self.toast = None;
            }
        }
        self.handle_screenshot(&ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.runner.stop();
    }
}

impl App {
    fn handle_screenshot(&mut self, ctx: &egui::Context) {
        let Some(s) = &mut self.screenshot else { return };
        ctx.request_repaint();
        s.frames += 1;
        if s.done.load(Ordering::Relaxed) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if s.frames >= 120 && !s.requested {
            s.requested = true;
            let path = s.path.clone();
            let done = s.done.clone();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                let [w, h] = img.size;
                let mut bytes = Vec::with_capacity(w * h * 4);
                for p in &img.pixels {
                    bytes.extend_from_slice(&p.to_array());
                }
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                    if let Err(e) = buf.save(&path) {
                        eprintln!("screenshot save failed: {e}");
                    }
                }
                done.store(true, Ordering::Relaxed);
            })));
        }
        if s.frames > 900 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let (space, fit, esc) = ctx.input(|i| (i.key_pressed(egui::Key::Space), i.key_pressed(egui::Key::F), i.key_pressed(egui::Key::Escape)));
        if space {
            if self.runner.is_running() {
                self.stop_capture();
            } else {
                self.start_capture();
            }
        }
        if fit {
            self.zoom_fit();
        }
        if esc {
            self.placing_marker = None;
        }
    }

    fn decode_if_needed(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let running = self.runner.is_running();
        let shared = self.runner.shared.clone();
        let g = shared.lock().unwrap();
        for a in &mut self.analyzers {
            let stale = a.decoded_gen != g.generation;
            if a.dirty || (stale && (!running || now - self.last_decode_time > 0.5)) {
                a.frames = a.a.decode(&g.capture, a.display);
                a.frames.sort_by_key(|f| (f.channel, f.start));
                a.decoded_gen = g.generation;
                a.dirty = false;
                self.last_decode_time = now;
            }
        }
    }

    // ------------------------------------------------------------ toolbar

    fn toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            ui.add_space(4.0);
            ui.menu_button("File", |ui| self.main_menu(ui));
            ui.separator();
            let running = self.runner.is_running();
            let (rect, resp) = ui.allocate_exact_size(vec2(26.0, 24.0), Sense::click());
            let fill = match (running, resp.hovered()) {
                (true, _) => theme::STOP,
                (false, true) => theme::PRIMARY_HOVER,
                (false, false) => theme::PRIMARY,
            };
            ui.painter().circle_filled(rect.center(), 12.0, fill);
            if running {
                ui.painter().rect_filled(Rect::from_center_size(rect.center(), vec2(9.0, 9.0)), 1, theme::TEXT0);
            } else {
                let c = rect.center();
                ui.painter().add(egui::Shape::convex_polygon(
                    vec![pos2(c.x - 3.5, c.y - 6.0), pos2(c.x + 6.0, c.y), pos2(c.x - 3.5, c.y + 6.0)],
                    theme::TEXT0,
                    Stroke::NONE,
                ));
            }
            let is_demo = self.selected.as_ref().is_some_and(|d| d.driver == "demo");
            let resp = resp.on_hover_text(if running { "Stop (Space)" } else if is_demo { "Start Demo (Space)" } else { "Start (Space)" });
            if resp.clicked() {
                if running {
                    self.stop_capture();
                } else {
                    self.start_capture();
                }
            }
            let dev_name = self.selected.as_ref().map(|d| d.name.clone()).unwrap_or("No device".into());
            let summary = format!("{}  ·  {}  ·  {}", dev_name, format::rate(self.rate), self.mode_summary());
            if ui.add(egui::Label::new(egui::RichText::new(summary).color(theme::TEXT10)).sense(Sense::click())).on_hover_text("Device settings").clicked() {
                self.panel = Panel::Device;
                self.sidebar_open = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(6.0);
                let rate = self.runner.shared.lock().unwrap().capture.sample_rate;
                if ui.button("Fit").on_hover_text("Zoom to fit (F)").clicked() {
                    self.zoom_fit();
                }
                if ui.button("+").on_hover_text("Zoom in").clicked() {
                    self.zoom_at(self.view_start + self.view_span / 2.0, 0.5, rate);
                }
                if ui.button("-").on_hover_text("Zoom out").clicked() {
                    self.zoom_at(self.view_start + self.view_span / 2.0, 2.0, rate);
                }
                ui.separator();
                let marker_txt = if self.placing_marker.is_some() { "Click the graph…" } else { "Markers" };
                if ui.button(marker_txt).on_hover_text("Place the timing marker pair A1/A2").clicked() {
                    self.placing_marker = Some(0);
                }
            });
        });
    }

    fn main_menu(&mut self, ui: &mut Ui) {
        if ui.button("Open capture…").clicked() {
            ui.close();
            if let Some(p) = rfd::FileDialog::new().add_filter("Open Logic capture", &["olcap"]).pick_file() {
                match fileio::load(&p) {
                    Ok(f) => {
                        self.runner.stop();
                        self.hidden = vec![false; f.names.len()];
                        self.names = f.names;
                        self.notes = f.notes;
                        self.runner = Runner::new(f.capture);
                        for a in &mut self.analyzers {
                            a.dirty = true;
                        }
                        self.file_path = Some(p);
                        self.zoom_fit();
                    }
                    Err(e) => self.toast(ui.ctx(), e),
                }
            }
        }
        if ui.button("Save capture…").clicked() {
            ui.close();
            if let Some(p) = rfd::FileDialog::new().add_filter("Open Logic capture", &["olcap"]).set_file_name("capture.olcap").save_file() {
                let cap = self.runner.shared.lock().unwrap().capture.clone();
                match fileio::save(&p, &cap, &self.names, &self.notes) {
                    Ok(()) => {
                        self.toast(ui.ctx(), "Capture saved");
                        self.file_path = Some(p);
                    }
                    Err(e) => self.toast(ui.ctx(), e),
                }
            }
        }
        ui.separator();
        if ui.button("Export raw data (CSV)…").clicked() {
            ui.close();
            if let Some(p) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name("digital.csv").save_file() {
                let r = {
                    let g = self.runner.shared.lock().unwrap();
                    fileio::export_csv(&p, &g.capture, &self.names)
                };
                self.toast(ui.ctx(), r.map(|_| "Exported".to_string()).unwrap_or_else(|e| e));
            }
        }
        if ui.button("Export analyzer table (CSV)…").clicked() {
            ui.close();
            self.export_table(ui.ctx());
        }
        ui.separator();
        if ui.button("Rescan devices").clicked() {
            ui.close();
            self.device_list = devices::scan_all();
        }
    }

    fn export_table(&mut self, ctx: &egui::Context) {
        if let Some(p) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).set_file_name("analyzers.csv").save_file() {
            let rate = self.runner.shared.lock().unwrap().capture.sample_rate as f64;
            let mut s = String::from("name,type,start_time,duration,value\n");
            for a in &self.analyzers {
                for f in &a.frames {
                    s += &format!(
                        "{},{},{:.9},{:.9},\"{}\"\n",
                        a.a.kind(),
                        f.kind,
                        f.start as f64 / rate,
                        (f.end - f.start) as f64 / rate,
                        f.text.replace('"', "\"\"")
                    );
                }
            }
            let r = std::fs::write(&p, s).map_err(|e| e.to_string());
            self.toast(ctx, r.map(|_| "Exported".to_string()).unwrap_or_else(|e| e));
        }
    }

    fn bottom_bar(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            let name = self.file_path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or("Session 0".into());
            let (rect, _) = ui.allocate_exact_size(vec2(150.0, theme::BOTTOM_BAR_H), Sense::hover());
            ui.painter().rect_filled(rect, 0, theme::BG10);
            ui.painter().line_segment([rect.left_top(), rect.right_top()], Stroke::new(2.0, theme::PRIMARY));
            ui.painter().text(rect.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, name, FontId::proportional(13.0), theme::TEXT0);
            ui.add_space(8.0);
            ui.label(egui::RichText::new("+").color(theme::TEXT20)).on_hover_text("One session at a time in this version");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(10.0);
                let g = self.runner.shared.lock().unwrap();
                let (color, text) = match &g.state {
                    State::Running { waiting_for_trigger: true } => (theme::WARNING, g.status.clone()),
                    State::Running { .. } => (theme::POSITIVE, g.status.clone()),
                    State::Failed(e) => (theme::NEGATIVE, e.clone()),
                    State::Done => (theme::TEXT20, g.status.clone()),
                    State::Idle => (theme::TEXT20, format!("{} of data", format::time(g.capture.duration_s()))),
                };
                ui.label(egui::RichText::new(text).color(color));
                let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, color);
            });
        });
    }

    fn tab_strip(&mut self, ui: &mut Ui) {
        ui.add_space(8.0);
        for p in Panel::ALL {
            let (rect, resp) = ui.allocate_exact_size(vec2(theme::SIDEBAR_TABS_W, theme::SIDEBAR_TAB_H), Sense::click());
            let selected = self.sidebar_open && self.panel == p;
            if selected {
                ui.painter().rect_filled(rect, 0, theme::BG30);
                ui.painter().line_segment([rect.left_top(), rect.left_bottom()], Stroke::new(2.0, theme::TEXT0));
            }
            let col = if selected || resp.hovered() { theme::TEXT0 } else { theme::TEXT20 };
            draw_icon(ui.painter(), p, rect.center(), col);
            if resp.on_hover_text(p.title()).clicked() {
                if selected {
                    self.sidebar_open = false;
                } else {
                    self.panel = p;
                    self.sidebar_open = true;
                }
            }
        }
    }

    // ------------------------------------------------------------ sidebar

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.label(egui::RichText::new(self.panel.title()).size(16.0).strong().color(theme::TEXT0));
        ui.add_space(6.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.panel {
            Panel::Device => self.device_panel(ui),
            Panel::Analyzers => self.analyzers_panel(ui),
            Panel::Measurements => self.measurements_panel(ui),
            Panel::Notes => {
                ui.add(egui::TextEdit::multiline(&mut self.notes).desired_rows(20).desired_width(f32::INFINITY).hint_text("Notes saved with the capture"));
            }
            Panel::About => about(ui),
        });
    }

    fn device_panel(&mut self, ui: &mut Ui) {
        let running = self.runner.is_running();
        ui.add_enabled_ui(!running, |ui| {
            ui.horizontal(|ui| {
                let sel = self.selected.as_ref().map(|d| d.name.clone()).unwrap_or("Select a device".into());
                egui::ComboBox::from_id_salt("dev").width(200.0).selected_text(sel).show_ui(ui, |ui| {
                    for d in self.device_list.clone() {
                        let on = self.selected.as_ref() == Some(&d);
                        if ui.selectable_label(on, &d.name).on_hover_text(&d.detail).clicked() {
                            self.selected = Some(d);
                            self.device = None;
                        }
                    }
                });
                if ui.button("Rescan").on_hover_text("Look for devices again").clicked() {
                    self.device_list = devices::scan_all();
                }
            });
            if let Some(d) = &self.selected {
                ui.label(egui::RichText::new(&d.detail).small().color(theme::TEXT20));
            }
            if let Some(e) = &self.device_error {
                ui.colored_label(theme::NEGATIVE, e);
            }
            ui.add_space(10.0);
            ui.label(egui::RichText::new("Digital sample rate").color(theme::TEXT20));
            egui::ComboBox::from_id_salt("rate").selected_text(format::rate(self.rate)).show_ui(ui, |ui| {
                for r in self.rates.clone() {
                    ui.selectable_value(&mut self.rate, r, format::rate(r));
                }
            });
            ui.add_space(10.0);
            ui.label(egui::RichText::new("Capture mode").color(theme::TEXT20));
            ui.horizontal(|ui| {
                for (i, (name, tip)) in [
                    ("Looping", "Continuous recording that deletes old data as new data is recorded"),
                    ("Timer", "Capture for a pre-defined duration"),
                    ("Trigger", "Continuously record data until a digital trigger is found"),
                ]
                .into_iter()
                .enumerate()
                {
                    ui.selectable_value(&mut self.mode_idx, i, name).on_hover_text(tip);
                }
            });
            match self.mode_idx {
                0 => {
                    ui.horizontal(|ui| {
                        ui.label("Buffer length (s)");
                        ui.add(egui::DragValue::new(&mut self.buffer_s).range(0.01..=60.0).speed(0.05));
                    });
                }
                1 => {
                    ui.horizontal(|ui| {
                        ui.label("Stop recording after (s)");
                        ui.add(egui::DragValue::new(&mut self.duration_s).range(0.001..=600.0).speed(0.05));
                    });
                }
                _ => {
                    ui.horizontal(|ui| {
                        ui.label("Trigger on");
                        egui::ComboBox::from_id_salt("tch").selected_text(self.names[self.trig_ch].clone()).show_ui(ui, |ui| {
                            for (i, n) in self.names.clone().iter().enumerate() {
                                ui.selectable_value(&mut self.trig_ch, i, n);
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        for k in TriggerKind::ALL {
                            ui.selectable_value(&mut self.trig_kind, k, k.label());
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Record after trigger (s)");
                        ui.add(egui::DragValue::new(&mut self.after_s).range(0.0001..=600.0).speed(0.01));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Keep before trigger (s)");
                        ui.add(egui::DragValue::new(&mut self.pre_s).range(0.0..=10.0).speed(0.01));
                    });
                }
            }
        });
        ui.add_space(12.0);
        ui.label(egui::RichText::new("Channels").color(theme::TEXT20));
        for i in 0..self.names.len() {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                ui.painter().rect_filled(r, 2, theme::channel(i));
                let mut shown = !self.hidden[i];
                if ui.checkbox(&mut shown, "").on_hover_text("Show this channel").changed() {
                    self.hidden[i] = !shown;
                }
                ui.add(egui::TextEdit::singleline(&mut self.names[i]).desired_width(160.0));
            });
        }
        ui.add_space(12.0);
        egui::CollapsingHeader::new("Firmware").default_open(false).show(ui, |ui| {
            let fw = devices::fx2_firmware::build();
            ui.label(format!(
                "FX2 analysers run Open Logic's own open-source firmware ({} bytes), built into this app and loaded into the analyser each time it's opened. Nothing from the original software is used.",
                fw.len()
            ));
            ui.add_space(6.0);
            ui.label(egui::RichText::new("How it works").strong());
            for line in [
                "1. When the analyser is opened, the app holds its chip in reset, writes the firmware into its memory and lets it run.",
                "2. The chip keeps its own USB identity, so the driver already installed keeps working.",
                "3. Start sends one small command with the sampling timing. The chip's sampling engine then reads the 8 inputs on its own and streams one byte per sample to the computer.",
                "4. Sample rate = 48 MHz ÷ a whole number (the same rule as the original), from 24 MS/s down to 25 kS/s.",
                "5. Stop halts the sampling engine and empties its buffer.",
            ] {
                ui.label(egui::RichText::new(line).small().color(theme::TEXT20));
            }
            ui.label(egui::RichText::new("Full details: docs/FX2_FIRMWARE.md next to the app's source.").small().color(theme::TEXT30));
            if ui.button("Save firmware image…").clicked() {
                if let Some(p) = rfd::FileDialog::new().set_file_name("open-logic-fx2.bin").save_file() {
                    let r = std::fs::write(p, &fw).map_err(|e| e.to_string());
                    self.toast(ui.ctx(), r.map(|_| "Saved".to_string()).unwrap_or_else(|e| e));
                }
            }
        });
    }

    fn analyzers_panel(&mut self, ui: &mut Ui) {
        let nch = self.names.len();
        ui.menu_button("+ Add analyzer", |ui| {
            for k in analyzers::KINDS {
                if ui.button(*k).clicked() {
                    self.add_analyzer(analyzers::create(k, nch), Display::Hex);
                    if let Some(a) = self.analyzers.last_mut() {
                        a.open = true;
                    }
                    ui.close();
                }
            }
        });
        ui.add_space(6.0);
        let mut remove = None;
        let names = self.names.clone();
        for (idx, a) in self.analyzers.iter_mut().enumerate() {
            egui::Frame::new().fill(theme::BG20).corner_radius(4).inner_margin(8).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                    ui.painter().rect_filled(r, 2, theme::analyzer(a.color));
                    let chans: Vec<String> = a.a.channels().iter().filter_map(|&c| names.get(c).cloned()).collect();
                    ui.label(egui::RichText::new(a.a.kind()).strong().color(theme::TEXT0));
                    ui.label(egui::RichText::new(chans.join(", ")).small().color(theme::TEXT20));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("x").on_hover_text("Remove").clicked() {
                            remove = Some(idx);
                        }
                        if ui.small_button("Edit").on_hover_text("Settings").clicked() {
                            a.open = !a.open;
                        }
                    });
                });
                if a.open {
                    ui.separator();
                    ui.push_id(idx, |ui| {
                        if a.a.settings_ui(ui, &names) {
                            a.dirty = true;
                        }
                        egui::ComboBox::from_label("Display").selected_text(a.display.label()).show_ui(ui, |ui| {
                            for d in Display::ALL {
                                if ui.selectable_value(&mut a.display, d, d.label()).changed() {
                                    a.dirty = true;
                                }
                            }
                        });
                    });
                }
            });
            ui.add_space(4.0);
        }
        if let Some(i) = remove {
            self.analyzers.remove(i);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.show_terminal, false, "Data table");
            ui.selectable_value(&mut self.show_terminal, true, "Terminal");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Export").clicked() {
                    self.export_table(ui.ctx());
                }
            });
        });
        let rate = self.runner.shared.lock().unwrap().capture.sample_rate as f64;
        if self.show_terminal {
            let mut text = String::new();
            for a in &self.analyzers {
                if a.a.kind() == "Async Serial" {
                    for f in &a.frames {
                        if let Some(v) = f.value {
                            let c = char::from_u32(v).unwrap_or('?');
                            if c == '\r' {
                                continue;
                            }
                            text.push(if c == '\n' || (' '..='~').contains(&c) { c } else { '·' });
                        }
                        if text.len() > 200_000 {
                            break;
                        }
                    }
                }
            }
            egui::Frame::new().fill(theme::BG0).inner_margin(8).show(ui, |ui| {
                ui.add(egui::Label::new(egui::RichText::new(if text.is_empty() { "No serial data".into() } else { text }).monospace()).wrap());
            });
            return;
        }
        ui.add(egui::TextEdit::singleline(&mut self.table_filter).hint_text("Search").desired_width(f32::INFINITY));
        let filter = self.table_filter.to_lowercase();
        let mut rows: Vec<(usize, &Frame)> = Vec::new();
        for (i, a) in self.analyzers.iter().enumerate() {
            for f in &a.frames {
                if filter.is_empty() || f.text.to_lowercase().contains(&filter) {
                    rows.push((i, f));
                }
            }
        }
        rows.sort_by_key(|r| r.1.start);
        let mut jump = None;
        let row_h = 18.0;
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.add_sized([86.0, row_h], egui::Label::new(egui::RichText::new("Time").color(theme::TEXT20)));
            ui.add_sized([58.0, row_h], egui::Label::new(egui::RichText::new("Type").color(theme::TEXT20)));
            ui.label(egui::RichText::new("Value").color(theme::TEXT20));
        });
        egui::ScrollArea::vertical().id_salt("table").max_height(360.0).show_rows(ui, row_h, rows.len(), |ui, range| {
            for (ai, f) in &rows[range] {
                let resp = ui
                    .horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(4.0, 14.0), Sense::hover());
                        ui.painter().rect_filled(r, 0, theme::analyzer(self.analyzers[*ai].color));
                        ui.add_sized([86.0, row_h], egui::Label::new(egui::RichText::new(format::time(f.start as f64 / rate)).monospace().size(11.0)));
                        ui.add_sized([58.0, row_h], egui::Label::new(egui::RichText::new(f.kind).size(11.0).color(theme::TEXT20)));
                        ui.add(egui::Label::new(egui::RichText::new(&f.text).monospace().size(11.0).color(if f.error { theme::NEGATIVE } else { theme::TEXT10 })).truncate());
                    })
                    .response
                    .interact(Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(resp.rect, 0, Color32::from_white_alpha(8));
                }
                if resp.clicked() {
                    jump = Some((f.start + f.end) as f64 / 2.0 / rate);
                }
            }
        });
        if rows.is_empty() {
            ui.label(egui::RichText::new("No decoded data. Add an analyzer, then capture.").color(theme::TEXT30));
        }
        if let Some(t) = jump {
            self.view_start = t - self.view_span / 2.0;
            self.follow_live = false;
        }
    }

    fn measurements_panel(&mut self, ui: &mut Ui) {
        ui.label(egui::RichText::new("Timing markers").color(theme::TEXT20));
        ui.horizontal(|ui| {
            for (i, name) in ["A1", "A2"].iter().enumerate() {
                if ui.button(format!("Place {name}")).clicked() {
                    self.placing_marker = Some(i);
                }
            }
            if ui.button("Clear").clicked() {
                self.markers = [None, None];
            }
        });
        let reference = self.reference_time();
        for (i, name) in ["A1", "A2"].iter().enumerate() {
            if let Some(t) = self.markers[i] {
                ui.label(format!("{name}: {}", format::time(t - reference)));
            }
        }
        if let [Some(a), Some(b)] = self.markers {
            let d = (b - a).abs();
            ui.label(egui::RichText::new(format!("|A2 − A1| = {}", format::time(d))).strong().color(theme::TEXT0));
            if d > 0.0 {
                ui.label(format!("1 / Δt = {}", format::freq(1.0 / d)));
            }
        }
        ui.add_space(12.0);
        ui.label(egui::RichText::new("Range measurements").color(theme::TEXT20));
        ui.label(egui::RichText::new("Hold Shift and drag across the graph to measure a range.").small().color(theme::TEXT30));
        let shared = self.runner.shared.clone();
        let g = shared.lock().unwrap();
        let cap = &g.capture;
        let mut remove = None;
        for (ri, m) in self.ranges.iter().enumerate() {
            let (a, b) = (m.a.min(m.b), m.a.max(m.b));
            egui::Frame::new().fill(theme::BG20).corner_radius(4).inner_margin(8).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                    ui.painter().rect_filled(r, 2, theme::RANGE[m.color % 4]);
                    ui.label(egui::RichText::new(format!("Δt = {}", format::time(b - a))).strong().color(theme::TEXT0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("x").clicked() {
                            remove = Some(ri);
                        }
                    });
                });
                let rate = cap.sample_rate as f64;
                let (sa, sb) = ((a * rate).max(0.0) as u64, (b * rate).max(0.0) as u64);
                for ch in 0..cap.num_channels() {
                    if self.hidden.get(ch).copied().unwrap_or(false) {
                        continue;
                    }
                    let st = range_stats(cap, ch, sa, sb);
                    let mut s = format!("{} edges", st.edges);
                    if let Some(f) = st.freq {
                        s += &format!(" · {}", format::freq(f));
                    }
                    if let Some(d) = st.duty {
                        s += &format!(" · duty {:.1}%", d * 100.0);
                    }
                    if let (Some(mn), Some(mx)) = (st.min_pulse, st.max_pulse) {
                        s += &format!(" · pulse {}…{}", format::time(mn / rate), format::time(mx / rate));
                    }
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                        ui.painter().rect_filled(r, 1, theme::channel(ch));
                        ui.label(egui::RichText::new(&self.names[ch]).size(11.0));
                        ui.label(egui::RichText::new(s).size(11.0).color(theme::TEXT20));
                    });
                }
            });
        }
        drop(g);
        if let Some(i) = remove {
            self.ranges.remove(i);
        }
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

    // ------------------------------------------------------------ graph

    fn graph(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        let painter = ui.painter_at(full);
        painter.rect_filled(full, 0, theme::BG10);
        let shared = self.runner.shared.clone();
        let g = shared.lock().unwrap();
        let cap = &g.capture;
        let rate = cap.sample_rate;
        let wave_left = full.left() + theme::LABEL_W;
        let wave_w = (full.right() - wave_left).max(10.0);
        self.clamp_view(rate, wave_w);
        if self.follow_live && !cap.is_empty() {
            let end = cap.seconds(cap.end as f64);
            self.view_start = end - self.view_span * 0.95;
        }
        let (v0, span) = (self.view_start, self.view_span);
        let to_x = |t: f64| wave_left + ((t - v0) / span * wave_w as f64) as f32;
        let to_t = |x: f32| v0 + (x - wave_left) as f64 / wave_w as f64 * span;
        let reference = cap.seconds(cap.trigger.unwrap_or(cap.start) as f64);

        // Rows layout.
        let visible: Vec<usize> = (0..cap.num_channels()).filter(|&c| !self.hidden.get(c).copied().unwrap_or(false)).collect();
        let has_bubbles = |ch: usize| self.analyzers.iter().any(|a| a.frames.iter().any(|f| f.channel == ch));
        let avail = full.height() - theme::RULER_H;
        let bub_h = theme::BUBBLE_H + theme::BUBBLE_PAD * 2.0;
        let extra: f32 = visible.iter().map(|&c| if has_bubbles(c) { bub_h } else { 0.0 }).sum();
        let row_h = if visible.is_empty() { 0.0 } else { ((avail - extra) / visible.len() as f32).clamp(28.0, 90.0) };
        let mut rows = Vec::new();
        let mut y = full.top() + theme::RULER_H;
        for &ch in &visible {
            let bub = if has_bubbles(ch) { bub_h } else { 0.0 };
            let r = Rect::from_min_max(pos2(full.left(), y), pos2(full.right(), y + row_h + bub));
            rows.push((ch, r, bub));
            y += row_h + bub;
        }
        let wave_rect = Rect::from_min_max(pos2(wave_left, full.top() + theme::RULER_H), full.right_bottom());

        // Interaction over the waveform area.
        let resp = ui.interact(Rect::from_min_max(pos2(wave_left, full.top()), full.right_bottom()), ui.id().with("wave"), Sense::click_and_drag());
        let hover = resp.hover_pos();
        if resp.hovered() {
            let (scroll, zoom_delta, shift) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers.shift));
            if let Some(p) = hover {
                let t = to_t(p.x);
                if scroll.y != 0.0 && !shift {
                    self.zoom_at(t, (-(scroll.y as f64) / 200.0).exp(), rate);
                } else if scroll.x != 0.0 || (shift && scroll.y != 0.0) {
                    let dx = if scroll.x != 0.0 { scroll.x } else { scroll.y };
                    self.view_start -= dx as f64 / wave_w as f64 * self.view_span;
                    self.follow_live = false;
                }
                if zoom_delta != 1.0 {
                    self.zoom_at(t, 1.0 / zoom_delta as f64, rate);
                }
            }
        }
        let shift = ui.input(|i| i.modifiers.shift);
        if resp.drag_started() && shift {
            self.drag_range = resp.interact_pointer_pos().map(|p| to_t(p.x));
        }
        if resp.dragged() && self.drag_range.is_none() {
            self.view_start -= resp.drag_delta().x as f64 / wave_w as f64 * self.view_span;
            self.follow_live = false;
        }
        if resp.drag_stopped() {
            if let (Some(a), Some(p)) = (self.drag_range.take(), resp.interact_pointer_pos()) {
                let b = to_t(p.x);
                if (to_x(b) - to_x(a)).abs() > 3.0 {
                    self.ranges.push(RangeMeas { a, b, color: self.ranges.len() });
                    self.panel = Panel::Measurements;
                    self.sidebar_open = true;
                }
            }
        }
        if resp.clicked() {
            if let (Some(i), Some(p)) = (self.placing_marker, resp.interact_pointer_pos()) {
                self.markers[i] = Some(snap(cap, &rows, p, to_t(p.x), to_x));
                self.placing_marker = if i == 0 { Some(1) } else { None };
                if i == 1 {
                    self.panel = Panel::Measurements;
                    self.sidebar_open = true;
                }
            }
        }
        let mut ctx_action = None;
        resp.context_menu(|ui| {
            for (i, label) in ["Place marker A1 here", "Place marker A2 here", "Zoom to fit", "Clear markers and measurements"].iter().enumerate() {
                if ui.button(*label).clicked() {
                    ctx_action = Some(i);
                    ui.close();
                }
            }
        });
        let mut want_fit = false;
        if let Some(a) = ctx_action {
            let t = ui.ctx().input(|i| i.pointer.latest_pos()).map(|p| to_t(p.x)).unwrap_or(v0 + span / 2.0);
            match a {
                0 | 1 => self.markers[a] = Some(t),
                2 => want_fit = true,
                _ => {
                    self.markers = [None, None];
                    self.ranges.clear();
                }
            }
        }

        // Ruler.
        let ruler = Rect::from_min_max(pos2(wave_left, full.top()), pos2(full.right(), full.top() + theme::RULER_H));
        painter.rect_filled(Rect::from_min_max(full.left_top(), ruler.right_bottom()), 0, theme::BG20);
        painter.hline(full.x_range(), ruler.bottom(), Stroke::new(1.0, theme::BORDER20));
        let step = format::nice_step(span / (wave_w as f64 / 110.0));
        let first = ((v0 - reference) / step).floor() as i64;
        let wave_painter = ui.painter_at(Rect::from_min_max(pos2(wave_left, full.top()), full.right_bottom()));
        for k in first..first + (span / step) as i64 + 2 {
            let t = reference + k as f64 * step;
            let x = to_x(t);
            wave_painter.vline(x, ruler.bottom()..=full.bottom(), Stroke::new(1.0, theme::BORDER10));
            wave_painter.vline(x, (ruler.bottom() - 8.0)..=ruler.bottom(), Stroke::new(1.0, theme::BORDER20));
            for m in 1..5 {
                let xm = to_x(t + step * m as f64 / 5.0);
                wave_painter.vline(xm, (ruler.bottom() - 4.0)..=ruler.bottom(), Stroke::new(1.0, theme::BORDER20));
            }
            let label = if k == 0 { "0 s".to_string() } else if k > 0 { format!("+{}", format::time(k as f64 * step)) } else { format::time(k as f64 * step) };
            wave_painter.text(pos2(x + 3.0, ruler.top() + 7.0), Align2::LEFT_TOP, label, FontId::proportional(11.0), theme::TEXT20);
        }
        painter.text(pos2(full.left() + 10.0, ruler.center().y), Align2::LEFT_CENTER, format!("{} / div", format::time(step)), FontId::proportional(11.0), theme::TEXT30);

        // Rows.
        let s0 = (v0 * rate as f64).floor().max(cap.start as f64) as u64;
        let s1 = ((v0 + span) * rate as f64).ceil().min(cap.end as f64).max(s0 as f64) as u64;
        for (i, &(ch, r, bub)) in rows.iter().enumerate() {
            if r.top() > full.bottom() {
                break;
            }
            if i % 2 == 1 {
                painter.rect_filled(Rect::from_min_max(pos2(wave_left, r.top()), r.right_bottom()), 0, Color32::from_white_alpha(3));
            }
            painter.hline(full.x_range(), r.bottom(), Stroke::new(1.0, theme::BORDER10));
            let label_rect = Rect::from_min_max(r.left_top(), pos2(wave_left, r.bottom()));
            painter.rect_filled(label_rect, 0, theme::BG20);
            painter.hline(label_rect.x_range(), r.bottom(), Stroke::new(1.0, theme::BORDER10));
            painter.vline(wave_left, r.y_range(), Stroke::new(1.0, theme::BORDER20));
            let col = theme::channel(ch);
            let sq = Rect::from_min_size(pos2(r.left() + 10.0, r.center().y - 11.0), vec2(22.0, 22.0));
            painter.rect_filled(sq, 3, col);
            painter.text(sq.center(), Align2::CENTER_CENTER, ch.to_string(), FontId::proportional(12.0), theme::BG0);
            painter.text(pos2(sq.right() + 10.0, r.center().y), Align2::LEFT_CENTER, &self.names[ch], FontId::proportional(13.0), theme::TEXT10);
            if cap.trigger.is_some() && matches!(self.mode(), Mode::Trigger { ch: tc, .. } if tc == ch) {
                painter.text(pos2(wave_left - 8.0, r.center().y), Align2::RIGHT_CENTER, "T", FontId::proportional(12.0), theme::WARNING);
            }
            let wy_top = r.top() + bub + 8.0;
            let wy_bot = r.bottom() - 8.0;
            if !cap.is_empty() && s1 > s0 {
                draw_digital(&wave_painter, cap, ch, s0, s1, wave_left, wave_w, v0, span, wy_top, wy_bot, col);
            }
            if bub > 0.0 {
                let by = Rect::from_min_max(pos2(wave_left, r.top() + theme::BUBBLE_PAD), pos2(full.right(), r.top() + theme::BUBBLE_PAD + theme::BUBBLE_H));
                for a in &self.analyzers {
                    draw_bubbles(&wave_painter, a, ch, s0, s1, by, &to_x, rate);
                }
            }
            if let Some(p) = hover {
                if r.contains(p) && p.x > wave_left && !cap.is_empty() && self.drag_range.is_none() {
                    let s = (to_t(p.x) * rate as f64).max(0.0) as u64;
                    if s >= cap.start && s < cap.end {
                        pulse_readout(&wave_painter, cap, ch, s, wy_top, wy_bot, &to_x, col);
                    }
                }
            }
        }
        if let Some(&(_, last, _)) = rows.last() {
            if last.bottom() < full.bottom() {
                painter.rect_filled(Rect::from_min_max(pos2(full.left(), last.bottom() + 1.0), pos2(wave_left, full.bottom())), 0, theme::BG20);
                painter.vline(wave_left, last.bottom()..=full.bottom(), Stroke::new(1.0, theme::BORDER20));
            }
        }
        if rows.is_empty() {
            painter.text(wave_rect.center(), Align2::CENTER_CENTER, "All channels are hidden", FontId::proportional(14.0), theme::TEXT30);
        }
        // Range measurements.
        let mut all_ranges: Vec<(f64, f64, usize)> = self.ranges.iter().map(|m| (m.a, m.b, m.color)).collect();
        if let (Some(a), Some(p)) = (self.drag_range, hover) {
            all_ranges.push((a, to_t(p.x), self.ranges.len()));
        }
        for (a, b, c) in all_ranges {
            let (x0, x1) = (to_x(a.min(b)), to_x(a.max(b)));
            let color = theme::RANGE[c % 4];
            wave_painter.rect_filled(Rect::from_x_y_ranges(x0..=x1, wave_rect.y_range()), 0, color.gamma_multiply(0.15));
            wave_painter.vline(x0, wave_rect.y_range(), Stroke::new(1.0, color));
            wave_painter.vline(x1, wave_rect.y_range(), Stroke::new(1.0, color));
            let galley = wave_painter.layout_no_wrap(format::time((b - a).abs()), FontId::proportional(11.0), theme::TEXT0);
            let br = Rect::from_center_size(pos2((x0 + x1) / 2.0, wave_rect.top() + 12.0), galley.size() + vec2(10.0, 4.0));
            wave_painter.rect_filled(br, 3, color);
            wave_painter.galley(br.min + vec2(5.0, 2.0), galley, theme::TEXT0);
        }
        // Timing markers.
        for (i, m) in self.markers.iter().enumerate() {
            if let Some(t) = m {
                let x = to_x(*t);
                let color = if i == 0 { theme::HIGHLIGHT } else { theme::RANGE[0] };
                wave_painter.vline(x, ruler.top()..=full.bottom(), Stroke::new(1.5, color));
                let head = Rect::from_min_size(pos2(x - 12.0, ruler.bottom() - 16.0), vec2(24.0, 14.0));
                wave_painter.rect_filled(head, 3, color);
                wave_painter.text(head.center(), Align2::CENTER_CENTER, if i == 0 { "A1" } else { "A2" }, FontId::proportional(10.0), theme::TEXT0);
            }
        }
        if let [Some(a), Some(b)] = self.markers {
            let (x0, x1) = (to_x(a.min(b)), to_x(a.max(b)));
            let yy = ruler.bottom() + 10.0;
            wave_painter.line_segment([pos2(x0, yy), pos2(x1, yy)], Stroke::new(1.0, theme::TEXT0));
            wave_painter.text(pos2((x0 + x1) / 2.0, yy + 2.0), Align2::CENTER_TOP, format!("Δ {}", format::time((b - a).abs())), FontId::proportional(11.0), theme::TEXT0);
        }
        // Hover cursor.
        if let Some(p) = hover {
            if p.x > wave_left && self.drag_range.is_none() {
                wave_painter.vline(p.x, ruler.bottom()..=full.bottom(), Stroke::new(1.0, Color32::from_white_alpha(40)));
                wave_painter.text(pos2(p.x + 4.0, ruler.bottom() - 2.0), Align2::LEFT_BOTTOM, format::time(to_t(p.x) - reference), FontId::proportional(10.0), theme::TEXT0);
            }
            if self.placing_marker.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
        }
        if cap.is_empty() && !self.runner.is_running() {
            painter.text(wave_rect.center(), Align2::CENTER_CENTER, "Press Start to capture", FontId::proportional(16.0), theme::TEXT30);
        }
        if let State::Running { waiting_for_trigger: true } = g.state {
            painter.text(wave_rect.center_top() + vec2(0.0, 30.0), Align2::CENTER_CENTER, "Waiting for trigger…", FontId::proportional(15.0), theme::WARNING);
        }
        drop(g);
        if want_fit {
            self.zoom_fit();
        }
    }
}

/// Snap a marker to the nearest edge of the channel under the pointer (within 8 px).
fn snap(cap: &Capture, rows: &[(usize, Rect, f32)], p: Pos2, t: f64, to_x: impl Fn(f64) -> f32) -> f64 {
    let rate = cap.sample_rate as f64;
    if let Some(&(ch, _, _)) = rows.iter().find(|r| r.1.contains(p)) {
        let s = (t * rate).max(0.0) as u64;
        let cands = [cap.prev_edge(ch, s), cap.next_edge(ch, s)];
        let best = cands.iter().flatten().map(|&e| e as f64 / rate).min_by(|a, b| (to_x(*a) - p.x).abs().total_cmp(&(to_x(*b) - p.x).abs()));
        if let Some(b) = best {
            if (to_x(b) - p.x).abs() <= 8.0 {
                return b;
            }
        }
    }
    t
}

#[allow(clippy::too_many_arguments)]
fn draw_digital(p: &egui::Painter, cap: &Capture, ch: usize, s0: u64, s1: u64, left: f32, w: f32, v0: f64, span: f64, top: f32, bot: f32, col: Color32) {
    let rate = cap.sample_rate as f64;
    let to_x = |s: u64| left + ((s as f64 / rate - v0) / span * w as f64) as f32;
    let y = |lvl: bool| if lvl { top } else { bot };
    let edges = cap.edges_in(ch, s0 + 1, s1);
    let stroke = Stroke::new(1.5, col);
    let x_start = to_x(s0).max(left - 2.0);
    let x_end = to_x(s1);
    let mut level = cap.level_at(ch, s0);
    if edges.len() as f32 <= w * 1.5 {
        let mut pts = vec![pos2(x_start, y(level))];
        for &e in edges {
            let x = to_x(e);
            pts.push(pos2(x, y(level)));
            level = !level;
            pts.push(pos2(x, y(level)));
        }
        pts.push(pos2(x_end, y(level)));
        p.add(egui::Shape::line(pts, stroke));
    } else {
        // Many edges per pixel: draw a solid band where the signal toggles.
        let mut k = 0usize;
        let mut x = x_start;
        let mut flat_start = x_start;
        while x < x_end {
            let nx = x + 1.0;
            let sb = ((v0 + (nx - left) as f64 / w as f64 * span) * rate) as u64;
            let k0 = k;
            while k < edges.len() && edges[k] < sb {
                k += 1;
            }
            if k > k0 {
                if x > flat_start {
                    p.hline(flat_start..=x, y(level), stroke);
                }
                p.vline(x, top..=bot, stroke);
                if (k - k0) % 2 == 1 {
                    level = !level;
                }
                flat_start = nx;
            }
            x = nx;
        }
        if x_end > flat_start {
            p.hline(flat_start..=x_end, y(level), stroke);
        }
    }
    if s1 >= cap.end && x_end < left + w {
        p.vline(x_end, top..=bot, Stroke::new(1.0, theme::TEXT30));
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_bubbles(p: &egui::Painter, a: &AnalyzerSlot, ch: usize, s0: u64, s1: u64, r: Rect, to_x: &impl Fn(f64) -> f32, rate: u64) {
    let color = theme::analyzer(a.color);
    let frames = &a.frames;
    let lo = frames.partition_point(|f| f.channel < ch);
    let hi = frames.partition_point(|f| f.channel <= ch);
    let fr = &frames[lo..hi];
    let first = fr.partition_point(|f| f.start < s0).saturating_sub(4);
    let mut last_x = f32::MIN;
    let mut drawn = 0;
    for f in &fr[first..] {
        if f.start > s1 {
            break;
        }
        if f.end < s0 {
            continue;
        }
        let x0 = to_x(f.start as f64 / rate as f64);
        let x1 = to_x(f.end as f64 / rate as f64);
        if f.start == f.end {
            let c = if f.kind == "start" { theme::POSITIVE } else { theme::STOP };
            p.circle_filled(pos2(x0, r.center().y), 4.0, c);
            continue;
        }
        if x1 < last_x + 1.0 {
            continue;
        }
        last_x = x1;
        drawn += 1;
        if drawn > 4000 {
            break;
        }
        let br = Rect::from_x_y_ranges(x0..=x1.max(x0 + 1.0), r.y_range());
        let fill = if f.error { theme::NEGATIVE } else { color };
        p.rect_filled(br, CornerRadius::same(3), fill.gamma_multiply(0.9));
        if br.width() > 14.0 {
            let galley = p.layout_no_wrap(f.text.clone(), FontId::proportional(11.0), theme::BG0);
            let gs = galley.size();
            let clip = p.with_clip_rect(br.shrink2(vec2(2.0, 0.0)).intersect(p.clip_rect()));
            clip.galley(pos2((br.center().x - gs.x / 2.0).max(br.left() + 3.0), br.center().y - gs.y / 2.0), galley, theme::BG0);
        }
    }
}

/// Width / period / frequency / duty of the pulse under the pointer.
#[allow(clippy::too_many_arguments)]
fn pulse_readout(p: &egui::Painter, cap: &Capture, ch: usize, s: u64, top: f32, bot: f32, to_x: &impl Fn(f64) -> f32, col: Color32) {
    let rate = cap.sample_rate as f64;
    let (Some(a), Some(b)) = (cap.prev_edge(ch, s), cap.next_edge(ch, s)) else { return };
    if b >= cap.end {
        return;
    }
    let width = (b - a) as f64 / rate;
    let level = cap.level_at(ch, s);
    let mut text = format!("w: {}", format::time(width));
    if let Some(c) = cap.next_edge(ch, b) {
        if c < cap.end {
            let period = (c - a) as f64 / rate;
            let high = if level { width } else { period - width };
            text += &format!("   T: {}   f: {}   duty: {:.1}%", format::time(period), format::freq(1.0 / period), high / period * 100.0);
        }
    }
    let (xa, xb) = (to_x(a as f64 / rate), to_x(b as f64 / rate));
    let yy = (top + bot) / 2.0;
    let stroke = Stroke::new(1.0, theme::TEXT0);
    if xb - xa > 8.0 {
        p.line_segment([pos2(xa, yy), pos2(xb, yy)], stroke);
        p.line_segment([pos2(xa, yy), pos2(xa + 4.0, yy - 3.0)], stroke);
        p.line_segment([pos2(xa, yy), pos2(xa + 4.0, yy + 3.0)], stroke);
        p.line_segment([pos2(xb, yy), pos2(xb - 4.0, yy - 3.0)], stroke);
        p.line_segment([pos2(xb, yy), pos2(xb - 4.0, yy + 3.0)], stroke);
    }
    let galley = p.layout_no_wrap(text, FontId::proportional(11.0), theme::TEXT0);
    let pos = pos2(((xa + xb) / 2.0 - galley.size().x / 2.0).max(p.clip_rect().left() + 2.0), yy - galley.size().y - 6.0);
    let bg = Rect::from_min_size(pos - vec2(4.0, 2.0), galley.size() + vec2(8.0, 4.0));
    p.rect_filled(bg, 3, theme::BG0.gamma_multiply(0.9));
    p.rect_stroke(bg, 3, Stroke::new(1.0, col), StrokeKind::Inside);
    p.galley(pos, galley, theme::TEXT0);
}

struct RangeStats {
    edges: usize,
    freq: Option<f64>,
    duty: Option<f64>,
    min_pulse: Option<f64>,
    max_pulse: Option<f64>,
}

fn range_stats(cap: &Capture, ch: usize, a: u64, b: u64) -> RangeStats {
    let e = cap.edges_in(ch, a, b);
    let rate = cap.sample_rate as f64;
    let mut st = RangeStats { edges: e.len(), freq: None, duty: None, min_pulse: None, max_pulse: None };
    if e.len() >= 3 {
        let n_periods = (e.len() - 1) / 2;
        let span = (e[n_periods * 2] - e[0]) as f64;
        if span > 0.0 {
            st.freq = Some(n_periods as f64 * rate / span);
        }
        let (mut high, mut total, mut mn, mut mx) = (0u64, 0u64, u64::MAX, 0u64);
        for w in e.windows(2) {
            let d = w[1] - w[0];
            mn = mn.min(d);
            mx = mx.max(d);
            total += d;
            if cap.level_at(ch, w[0]) {
                high += d;
            }
        }
        if total > 0 {
            st.duty = Some(high as f64 / total as f64);
        }
        st.min_pulse = Some(mn as f64);
        st.max_pulse = Some(mx as f64);
    }
    st
}

fn about(ui: &mut Ui) {
    ui.label("Open Logic is an open-source logic analyser app written in Rust.");
    ui.add_space(8.0);
    ui.label(egui::RichText::new("Controls").strong());
    for (k, v) in [
        ("Space", "Start / stop capture"),
        ("F", "Zoom to fit"),
        ("Mouse wheel", "Zoom around the pointer"),
        ("Drag", "Pan"),
        ("Shift + drag", "Measure a range"),
        ("Shift + wheel", "Pan"),
        ("Right-click", "Markers and zoom menu"),
        ("Hover a signal", "Pulse width, period, frequency, duty"),
    ] {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(k).monospace().color(theme::TEXT0));
            ui.label(egui::RichText::new(v).color(theme::TEXT20));
        });
    }
    ui.add_space(8.0);
    ui.label(egui::RichText::new("Supported devices").strong());
    for d in devices::drivers() {
        ui.label(format!("• {}", d.name()));
    }
    ui.add_space(8.0);
    ui.label(egui::RichText::new("Using an FX2 analyser on Windows").strong());
    ui.label("The analyser needs the WinUSB driver. If the original vendor software was installed it is already there; otherwise install WinUSB for it with Zadig. If other software used the analyser since it was plugged in, unplug and replug it once.");
    ui.add_space(8.0);
    ui.label(egui::RichText::new("Adding more devices").strong());
    ui.label("Each device type is a small driver: one part finds devices, the other streams samples. New drivers sit next to the FX2 and demo drivers and are added to the driver list.");
}

/// Simple drawn icons for the side tab strip.
fn draw_icon(p: &egui::Painter, panel: Panel, c: Pos2, col: Color32) {
    let st = Stroke::new(1.6, col);
    match panel {
        Panel::Device => {
            p.circle_stroke(c, 7.0, st);
            p.circle_filled(c, 2.5, col);
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::TAU / 8.0;
                let d = vec2(a.cos(), a.sin());
                p.line_segment([c + d * 7.0, c + d * 10.0], st);
            }
        }
        Panel::Analyzers => {
            let pts = vec![
                c + vec2(-10.0, 6.0), c + vec2(-6.0, 6.0), c + vec2(-6.0, -1.0), c + vec2(-1.0, -1.0),
                c + vec2(-1.0, 6.0), c + vec2(4.0, 6.0), c + vec2(4.0, -1.0), c + vec2(10.0, -1.0),
            ];
            p.add(egui::Shape::line(pts, st));
            p.rect_stroke(Rect::from_center_size(c + vec2(0.0, -8.0), vec2(18.0, 5.0)), 2, Stroke::new(1.2, col), StrokeKind::Middle);
        }
        Panel::Measurements => {
            p.line_segment([c + vec2(-9.0, -6.0), c + vec2(-9.0, 6.0)], st);
            p.line_segment([c + vec2(9.0, -6.0), c + vec2(9.0, 6.0)], st);
            p.line_segment([c + vec2(-9.0, 0.0), c + vec2(9.0, 0.0)], st);
            p.line_segment([c + vec2(-9.0, 0.0), c + vec2(-5.0, -3.0)], st);
            p.line_segment([c + vec2(-9.0, 0.0), c + vec2(-5.0, 3.0)], st);
            p.line_segment([c + vec2(9.0, 0.0), c + vec2(5.0, -3.0)], st);
            p.line_segment([c + vec2(9.0, 0.0), c + vec2(5.0, 3.0)], st);
        }
        Panel::Notes => {
            p.rect_stroke(Rect::from_center_size(c, vec2(16.0, 20.0)), 2, st, StrokeKind::Middle);
            for k in 0..3 {
                let y = c.y - 4.0 + k as f32 * 4.0;
                p.line_segment([pos2(c.x - 4.0, y), pos2(c.x + 4.0, y)], Stroke::new(1.2, col));
            }
        }
        Panel::About => {
            p.circle_stroke(c, 9.0, st);
            p.circle_filled(c + vec2(0.0, -4.0), 1.5, col);
            p.line_segment([c + vec2(0.0, -1.0), c + vec2(0.0, 5.0)], Stroke::new(2.0, col));
        }
    }
}
