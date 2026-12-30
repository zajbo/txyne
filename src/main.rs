#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! Txyne – InterGalactic Multi-Purpose-Entity Know-It-All: a lightweight helper powered by local LLMs (translation, voice input).

mod app;
mod applog;
mod babeldoc;
mod bundle;
mod brand;
mod canary;
mod config;
mod docs;
mod imgtrans;
mod export;
mod keepfmt;
mod pdfkeep;
mod pdfview;
mod scanpdf;
mod download;
mod engine;
mod hw;
mod lang;
mod llm;
mod models;
mod ocr;
mod update;
mod platform;
mod voice;

fn main() -> eframe::Result<()> {
    applog::init();
    update::cleanup_old();
    // After an update/rollback the previous process may still be shutting down.
    if std::env::args().any(|a| a == "--restarted") {
        std::thread::sleep(std::time::Duration::from_millis(2500));
    }
    if !platform::single_instance() {
        platform::activate_other_instance();
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(brand::brand().name.clone())
            .with_inner_size([980.0, 560.0])
            .with_min_inner_size([640.0, 360.0])
            .with_icon(app::window_icon()),
        ..Default::default()
    };
    let r = eframe::run_native(&brand::brand().name, options, Box::new(|cc| Ok(Box::new(app::TxyneApp::new(cc)))));
    // Make sure no helper thread (tray, hotkey, downloads) keeps the process alive after the window closes.
    if r.is_ok() {
        std::process::exit(0);
    }
    r
}
