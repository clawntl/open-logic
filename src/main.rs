//! Open Logic — an open-source logic analyser app in Rust.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod analysers;
mod app;
mod capture;
mod devices;
mod fileio;
mod format;
mod ink;
mod look;
mod session;
mod settings;

use std::time::Duration;

fn main() -> eframe::Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut shot = tidy_app::Shot::from_args(&mut args);
    if let Some(shot) = &mut shot {
        // a capture and its results need a moment
        if shot.after.is_zero() {
            shot.after = Duration::from_secs(4);
        }
    }
    let live = shot.is_none();
    let restart = app::Restart::default();
    let left = restart.clone();
    // Not `one_window`: two analysers are used from two windows.
    let result = tidy_app::Start::new("Open Logic", "open-logic")
        .size([1440.0, 900.0], [1060.0, 640.0])
        .icon(include_bytes!("../assets/icon-256.png"))
        .running("OpenLogic.Running")
        .shot(shot)
        .run(move |cc| {
            tidy_ui::theme::install(&cc.egui_ctx);
            Box::new(app::App::new(&cc.egui_ctx, args, live, left))
        });
    // Only now, with the old window and its analyser closed.
    if let Some(updates) = restart.take() {
        if let Err(e) = updates.restart() {
            eprintln!("open-logic: {e}");
        }
    }
    result
}

#[cfg(test)]
mod tests {
    /// Colours, fonts and shapes belong to tidy-ui, so that updating it restyles the app. What it
    /// does not have is in `look.rs`, and the colours of the channels are in `ink.rs`.
    #[test]
    fn the_look_is_left_to_the_kit() {
        let files = [
            ("app.rs", include_str!("app.rs")),
            ("app/analysers.rs", include_str!("app/analysers.rs")),
            ("app/capture.rs", include_str!("app/capture.rs")),
            ("app/device.rs", include_str!("app/device.rs")),
            ("app/graph.rs", include_str!("app/graph.rs")),
            ("app/panel.rs", include_str!("app/panel.rs")),
            ("app/sessions.rs", include_str!("app/sessions.rs")),
            ("app/shell.rs", include_str!("app/shell.rs")),
            ("analysers/common.rs", include_str!("analysers/common.rs")),
        ];
        for (file, code) in files {
            for own in ["from_rgb(", "Color32::WHITE", "FontId", "Visuals", "set_visuals", "RichText"] {
                assert!(!code.contains(own), "{file} uses {own}");
            }
        }
    }
}
