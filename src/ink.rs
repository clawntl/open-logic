//! The colours that are Open Logic's own: those of the channels and of the measured ranges, the same
//! in the graph, the lists and the menus.

use eframe::egui::Color32;
use tidy_ui::Theme;

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

const CHANNEL: [Color32; 8] = [
    rgb(0xD4D4D4),
    rgb(0xC79579),
    rgb(0xFF6D7F),
    rgb(0xFFB45B),
    rgb(0xE8D836),
    rgb(0x58C667),
    rgb(0x53A9FD),
    rgb(0xAF92FB),
];
const RANGE: [Color32; 4] = [rgb(0xCD427E), rgb(0x00994D), rgb(0x2683D9), rgb(0xDB4C39)];

/// A channel's line; darker in light mode, so that pale ones stay readable.
pub fn channel(t: &Theme, i: usize) -> Color32 {
    let c = CHANNEL[i % 8];
    if t.dark {
        return c;
    }
    let d = |v: u8| (f32::from(v) * 0.55) as u8;
    Color32::from_rgb(d(c.r()), d(c.g()), d(c.b()))
}

/// Behind a channel's number, the same in both modes.
pub fn tag(i: usize) -> Color32 {
    CHANNEL[i % 8]
}

/// The number on a [`tag`].
pub fn on_tag() -> Color32 {
    Theme::DARK.groove
}

/// A measured range.
pub fn range(i: usize) -> Color32 {
    RANGE[i % 4]
}
