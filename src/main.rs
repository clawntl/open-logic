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
mod update;

use std::path::PathBuf;

/// Held while Open Logic runs, so the Windows installer can wait for it to quit before replacing it.
#[cfg(windows)]
fn hold_running_mutex() {
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name: Vec<u16> = "OpenLogic.Running".encode_utf16().chain(std::iter::once(0)).collect();
    // never closed: Windows releases it when the process ends
    let _ = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
}

/// The icon in the title bar and taskbar (the .exe / .desktop / .app carry their own copy).
fn window_icon() -> egui::IconData {
    let img = image::load_from_memory(include_bytes!("../assets/icon-256.png")).map(|i| i.into_rgba8());
    match img {
        Ok(img) => egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() },
        Err(_) => egui::IconData::default(),
    }
}

fn main() -> eframe::Result {
    #[cfg(windows)]
    hold_running_mutex();
    update::init();
    let args: Vec<String> = std::env::args().collect();
    let mut screenshot: Option<PathBuf> = None;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--screenshot" {
            screenshot = args.get(i + 1).map(PathBuf::from);
            i += 1;
        }
        i += 1;
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Open Logic")
        .with_app_id("open-logic") // Wayland: matches open-logic.desktop
        .with_icon(window_icon())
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
