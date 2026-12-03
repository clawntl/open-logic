//! Colours and sizes taken from the original's dark theme (see MECHANICS.md).
use egui::Color32;

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub const BG0: Color32 = hex(0x141415);
pub const BG10: Color32 = hex(0x1B1B1C);
pub const BG20: Color32 = hex(0x212224);
pub const BG30: Color32 = hex(0x2C2C2E);
pub const HOVER_BG: Color32 = hex(0x3A3A3E);
pub const BORDER10: Color32 = hex(0x303136);
pub const BORDER20: Color32 = hex(0x57575E);
pub const PRIMARY: Color32 = hex(0x775AD2);
pub const PRIMARY_HOVER: Color32 = hex(0x8267D5);
pub const TEXT0: Color32 = hex(0xFFFFFF);
pub const TEXT10: Color32 = hex(0xE0E0E0);
pub const TEXT20: Color32 = hex(0x909091);
pub const TEXT30: Color32 = hex(0x5C5C5D);
pub const POSITIVE: Color32 = hex(0x00994D);
pub const NEGATIVE: Color32 = hex(0xF52A66);
pub const WARNING: Color32 = hex(0xFBD86F);
pub const STOP: Color32 = hex(0xDB4C39);
pub const HIGHLIGHT: Color32 = hex(0x26A3D9);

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
pub const ANALYZER: [Color32; 8] = [
    hex(0x7EA0F8),
    hex(0xD881F7),
    hex(0xF69898),
    hex(0x75CACA),
    hex(0xD1B56E),
    hex(0x7ACB8C),
    hex(0x95A0B4),
    hex(0xABA48B),
];
pub const RANGE: [Color32; 4] = [hex(0xCD427E), hex(0x00994D), hex(0x2683D9), hex(0xDB4C39)];

pub fn channel(i: usize) -> Color32 {
    CHANNEL[i % 8]
}
pub fn analyzer(i: usize) -> Color32 {
    ANALYZER[i % 8]
}

pub const TOOLBAR_H: f32 = 31.0;
pub const BOTTOM_BAR_H: f32 = 40.0;
pub const SIDEBAR_MIN_W: f32 = 300.0;
pub const SIDEBAR_TABS_W: f32 = 47.0;
pub const SIDEBAR_TAB_H: f32 = 56.0;
pub const LABEL_W: f32 = 105.0 + 53.0;
pub const DIGITAL_ROW_H: f32 = 44.0;
pub const BUBBLE_H: f32 = 16.0;
pub const BUBBLE_PAD: f32 = 4.0;
pub const RULER_H: f32 = 34.0;
pub const MAX_PX_PER_SAMPLE: f64 = 25.0;
pub const MIN_SAMPLES_ON_SCREEN: f64 = 20.0;
pub const ZOOM_FIT_MARGIN: f64 = 0.1;

pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG10;
    v.window_fill = BG20;
    v.extreme_bg_color = BG0;
    v.faint_bg_color = BG20;
    v.override_text_color = Some(TEXT10);
    v.selection.bg_fill = PRIMARY;
    v.selection.stroke = egui::Stroke::new(1.0, TEXT0);
    v.hyperlink_color = hex(0xA997EF);
    v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, BORDER10);
    v.widgets.inactive.weak_bg_fill = BG30;
    v.widgets.inactive.bg_fill = BG30;
    v.widgets.hovered.weak_bg_fill = HOVER_BG;
    v.widgets.hovered.bg_fill = HOVER_BG;
    v.widgets.active.weak_bg_fill = PRIMARY;
    v.window_stroke = egui::Stroke::new(1.0, BORDER20);
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(6.0, 5.0);
        s.spacing.button_padding = egui::vec2(8.0, 3.0);
    });
}
