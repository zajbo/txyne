#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! Txyne – lightweight universal translator powered by local LLMs.

mod app;
mod config;
mod download;
mod engine;
mod hw;
mod lang;
mod llm;
mod models;
mod platform;
mod voice;

fn main() -> eframe::Result<()> {
    if !platform::single_instance() {
        platform::activate_other_instance();
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Txyne")
            .with_inner_size([980.0, 560.0])
            .with_min_inner_size([640.0, 360.0])
            .with_icon(app::window_icon()),
        ..Default::default()
    };
    let r = eframe::run_native("Txyne", options, Box::new(|cc| Ok(Box::new(app::TxyneApp::new(cc)))));
    // Make sure no helper thread (tray, hotkey, downloads) keeps the process alive after the window closes.
    if r.is_ok() {
        std::process::exit(0);
    }
    r
}
