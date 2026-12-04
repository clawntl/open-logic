//! Colours and sizes. Dark follows the original's theme (see MECHANICS.md); the header and the
//! card, chip and banner colours follow CAN Bench, as does the light / dark switch.
#![allow(non_snake_case)]
use egui::Color32;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

static DARK: AtomicBool = AtomicBool::new(true);

pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}
/// The light or the dark variant of a colour.
pub fn th(light: u32, dark: u32) -> Color32 {
    hex(if is_dark() { dark } else { light })
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub fn BG0() -> Color32 {
    th(0xFFFFFF, 0x141415)
}
pub fn BG10() -> Color32 {
    th(0xFAFBFD, 0x1B1B1C)
}
pub fn BG20() -> Color32 {
    th(0xF1F4F9, 0x212224)
}
pub fn BG30() -> Color32 {
    th(0xE2E7F0, 0x2C2C2E)
}
pub fn HOVER_BG() -> Color32 {
    th(0xECF0F7, 0x3A3A3E)
}
pub fn BORDER10() -> Color32 {
    th(0xDAE0EB, 0x303136)
}
pub fn BORDER20() -> Color32 {
    th(0xB9C2D2, 0x57575E)
}
pub fn PRIMARY() -> Color32 {
    th(0x775AD2, 0x775AD2)
}
pub fn PRIMARY_HOVER() -> Color32 {
    th(0x8267D5, 0x8267D5)
}
pub fn TEXT0() -> Color32 {
    th(0x101318, 0xFFFFFF)
}
pub fn TEXT10() -> Color32 {
    th(0x1E1E1E, 0xE0E0E0)
}
pub fn TEXT20() -> Color32 {
    th(0x5F6878, 0x909091)
}
pub fn TEXT30() -> Color32 {
    th(0x8A93A3, 0x5C5C5D)
}
pub fn POSITIVE() -> Color32 {
    th(0x00873C, 0x00994D)
}
pub fn NEGATIVE() -> Color32 {
    th(0xD2143C, 0xF52A66)
}
pub fn WARNING() -> Color32 {
    th(0xB26A00, 0xFBD86F)
}
pub fn STOP() -> Color32 {
    th(0xDB4C39, 0xDB4C39)
}
pub fn HIGHLIGHT() -> Color32 {
    th(0x1B86B8, 0x26A3D9)
}

pub const CHANNEL: [Color32; 8] = [
    hex(0xD4D4D4),
    hex(0xC79579),
    hex(0xFF6D7F),
    hex(0xFFB45B),
    hex(0xE8D836),
    hex(0x58C667),
    hex(0x53A9FD),
    hex(0xAF92FB),
];
pub const RANGE: [Color32; 4] = [hex(0xCD427E), hex(0x00994D), hex(0x2683D9), hex(0xDB4C39)];

/// Waveform colour; darker in light mode so pale channels stay readable.
pub fn channel(i: usize) -> Color32 {
    let c = CHANNEL[i % 8];
    if is_dark() {
        c
    } else {
        let d = |v: u8| (v as f32 * 0.62) as u8;
        Color32::from_rgb(d(c.r()), d(c.g()), d(c.b()))
    }
}
/// Fill of the numbered channel square (dark text on it in both modes).
pub fn channel_tag(i: usize) -> Color32 {
    CHANNEL[i % 8]
}

pub const TOOLBAR_H: f32 = 31.0;
pub const BOTTOM_BAR_H: f32 = 40.0;
pub const SIDEBAR_MIN_W: f32 = 300.0;
pub const SIDEBAR_TABS_W: f32 = 47.0;
pub const SIDEBAR_TAB_H: f32 = 56.0;
pub const LABEL_W: f32 = 105.0 + 53.0;
pub const RULER_H: f32 = 34.0;
pub const MAX_PX_PER_SAMPLE: f64 = 25.0;
pub const MIN_SAMPLES_ON_SCREEN: f64 = 20.0;
pub const ZOOM_FIT_MARGIN: f64 = 0.1;

// CAN Bench header
pub const HEADER: Color32 = hex(0x22345C);
pub const HEADER_ICON: Color32 = hex(0xE8EEFA);
pub const HEADER_BUTTON: Color32 = hex(0x374C7D);
pub const HEADER_STROKE: Color32 = hex(0x6E87BE);
pub const HEADER_ON: Color32 = hex(0xDCE6FA);
pub const HEADER_ON_TEXT: Color32 = hex(0x141E3C);
// CAN Bench cards
pub fn CARD() -> Color32 {
    th(0xFFFFFF, 0x282C35)
}
pub fn CARD_STROKE() -> Color32 {
    th(0xDAE0EB, 0x3A3F4B)
}
pub fn ACCENT() -> Color32 {
    th(0x2D5AAA, 0x6EA0F0)
}
pub fn GO() -> Color32 {
    th(0x288C46, 0x2D7D46)
}

/// Where settings are kept.
pub fn config_dir() -> PathBuf {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let base = if cfg!(windows) {
        env("APPDATA")
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        env("XDG_CONFIG_HOME").or_else(|| env("HOME").map(|h| h.join(".config")))
    };
    base.unwrap_or_default().join("OpenLogic")
}
/// One setting, kept as `<name>.txt`.
pub fn setting(name: &str) -> Option<String> {
    std::fs::read_to_string(config_dir().join(format!("{name}.txt"))).ok().map(|s| s.trim().to_string())
}
pub fn save_setting(name: &str, value: &str) {
    let d = config_dir();
    let _ = std::fs::create_dir_all(&d);
    let _ = std::fs::write(d.join(format!("{name}.txt")), value);
}
pub fn load_dark() -> bool {
    setting("theme").as_deref() != Some("light")
}
pub fn save_dark(dark: bool) {
    save_setting("theme", if dark { "dark" } else { "light" });
}

pub fn apply(ctx: &egui::Context, dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    let mut v = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = BG10();
    v.window_fill = BG20();
    v.extreme_bg_color = BG0();
    v.faint_bg_color = BG20();
    v.override_text_color = Some(TEXT10());
    v.selection.bg_fill = if dark { PRIMARY() } else { hex(0xD9D0F5) };
    v.selection.stroke = egui::Stroke::new(1.0, TEXT0());
    v.hyperlink_color = th(0x5B3FC0, 0xA997EF);
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, BORDER10());
    v.widgets.inactive.weak_bg_fill = th(0xE2E7F0, 0x3C414D);
    v.widgets.inactive.bg_fill = th(0xE2E7F0, 0x3C414D);
    v.widgets.hovered.weak_bg_fill = th(0xD3DAE6, 0x4B5262);
    v.widgets.hovered.bg_fill = th(0xD3DAE6, 0x4B5262);
    v.widgets.active.weak_bg_fill = th(0xC4CDDC, 0x775AD2);
    v.window_stroke = egui::Stroke::new(1.0, BORDER20());
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(6.0, 5.0);
        s.spacing.button_padding = egui::vec2(8.0, 3.0);
    });
}

/// Faint overlay: white on dark, black on light.
pub fn shade(a: u8) -> Color32 {
    if is_dark() { Color32::from_white_alpha(a) } else { Color32::from_black_alpha(a) }
}
