mod art;
mod core;
#[cfg(debug_assertions)]
mod demo;
mod lyrics;
mod model;
mod mpris;
mod soloist;
mod spectrum;
mod spotify;
mod store;
mod ui;

use eframe::egui;
use std::os::fd::AsRawFd;

/// Two copies would fight over one player, so the second one bows out.
fn only_copy(dirs: &store::Dirs) -> Option<std::fs::File> {
    let file = std::fs::File::create(dirs.state.join("running.lock")).ok()?;
    (unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0).then_some(file)
}

fn main() -> anyhow::Result<()> {
    if std::env::args().any(|a| a == "--version") {
        println!("ghostly {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let dirs = store::Dirs::new()?;
    // A fresh log each start, keeping the one before.
    let log = dirs.state.join("ghostly.log");
    let _ = std::fs::rename(&log, dirs.state.join("ghostly.previous.log"));
    let mut logger = env_logger::Builder::new();
    logger.filter_level(log::LevelFilter::Warn).filter_module("ghostly", log::LevelFilter::Info).parse_default_env();
    if !cfg!(debug_assertions) && let Ok(file) = std::fs::File::create(&log) {
        logger.target(env_logger::Target::Pipe(Box::new(file)));
    }
    logger.init();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_app_id("dev.ghostmikz.Ghostly").with_title("Ghostly")
            .with_inner_size([1180.0, 760.0]).with_min_inner_size([760.0, 520.0]).with_decorations(false).with_transparent(true),
        ..Default::default()
    };
    #[cfg(debug_assertions)]
    if std::env::args().nth(1).as_deref() == Some("--demo") {
        return demo::run(dirs, options);
    }
    let Some(_lock) = only_copy(&dirs) else {
        eprintln!("Ghostly is already running.");
        return Ok(());
    };
    let settings: store::Settings = store::load(&dirs.config.join("settings.json"));
    eframe::run_native("Ghostly", options, Box::new(move |cc| Ok(Box::new(ui::Windows::new(ui::App::new(&cc.egui_ctx, dirs, settings, true)?)))))
        .map_err(|error| anyhow::anyhow!("The window couldn't open: {error}"))
}
