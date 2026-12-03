//! Open Logic — an open-source logic analyser app in Rust.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod analyzers;
mod app;
mod capture;
mod devices;
mod fileio;
mod format;
mod session;
mod theme;

use std::path::PathBuf;

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    let mut screenshot: Option<PathBuf> = None;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--screenshot" {
            screenshot = args.get(i + 1).map(PathBuf::from);
            i += 1;
        } else if args[i] == "--write-firmware" {
            // Save the built-in FX2 firmware image (for flashing or inspection).
            if let Some(p) = args.get(i + 1) {
                std::fs::write(p, devices::fx2_firmware::build()).expect("write firmware");
            }
            return Ok(());
        }
        i += 1;
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Open Logic")
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([800.0, 500.0]);
    if screenshot.is_some() {
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions { viewport, ..Default::default() };
    #[cfg(target_os = "macos")]
    if screenshot.is_some() {
        options.event_loop_builder = Some(Box::new(|b| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            b.with_activate_ignoring_other_apps(false);
        }));
    }
    eframe::run_native("Open Logic", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, screenshot)))))
}
