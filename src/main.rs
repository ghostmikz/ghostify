mod art;
mod backup;
mod core;
#[cfg(debug_assertions)]
mod demo;
mod history;
mod lyrics;
mod model;
mod mpris;
mod scheme;
mod soloist;
mod spectrum;
mod spotify;
mod store;
mod tray;
mod ui;

use eframe::egui;
use std::{
    os::fd::AsRawFd,
    sync::{Arc, Mutex},
};

/// Two instances would fight over one player.
fn acquire_instance_lock(dirs: &store::Dirs) -> Option<std::fs::File> {
    let file = std::fs::File::create(dirs.state.join("running.lock")).ok()?;
    (unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0).then_some(file)
}

fn main() -> anyhow::Result<()> {
    if std::env::args().any(|a| a == "--version") {
        println!("ghostly {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let dirs = store::Dirs::new()?;
    let log = dirs.state.join("ghostly.log");
    let demo = cfg!(debug_assertions) && std::env::args().nth(1).as_deref() == Some("--demo");
    if !demo {
        let _ = std::fs::rename(&log, dirs.state.join("ghostly.previous.log"));
    }
    let mut logger = env_logger::Builder::new();
    logger
        .filter_level(log::LevelFilter::Warn)
        .filter_module("ghostly", log::LevelFilter::Info)
        .parse_default_env();
    if !cfg!(debug_assertions)
        && let Ok(file) = std::fs::File::create(&log)
    {
        logger.target(env_logger::Target::Pipe(Box::new(file)));
    }
    logger.init();

    let options = |sizes: store::Sizes| eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("dev.ghostmikz.Ghostly")
            .with_title("Ghostly")
            .with_inner_size(sizes.main)
            .with_maximized(sizes.maximized)
            .with_min_inner_size(store::Sizes::MIN_MAIN)
            .with_decorations(false)
            .with_transparent(true),
        ..Default::default()
    };
    #[cfg(debug_assertions)]
    if std::env::args().nth(1).as_deref() == Some("--demo") {
        return demo::run(dirs, options(Default::default()));
    }
    let Some(_lock) = acquire_instance_lock(&dirs) else {
        if let Err(error) = mpris::raise_running_instance() {
            eprintln!("Ghostly is already running, and didn't answer: {error}");
        }
        return Ok(());
    };
    let settings: store::Settings = store::load_json(&dirs.config.join("settings.json"));
    // Wayland can't hide a window, so closing to the tray destroys it and this loop waits to open a
    // new one.
    let mut resting: Option<Arc<Mutex<ui::App>>> = None;
    loop {
        let sizes = resting
            .as_ref()
            .map_or(settings.sizes, |app| {
                app.lock().unwrap_or_else(|e| e.into_inner()).window_sizes()
            })
            .sanitized();
        let app: Arc<Mutex<Option<Arc<Mutex<ui::App>>>>> = Default::default();
        let (made, dirs, settings) = (app.clone(), dirs.clone(), settings.clone());
        let opened = eframe::run_native(
            "Ghostly",
            options(sizes),
            Box::new(move |cc| {
                let windows = match resting {
                    Some(app) => ui::Windows(app),
                    None => ui::Windows::new(ui::App::new(&cc.egui_ctx, dirs, settings, true)?),
                };
                windows.app().attach_window(&cc.egui_ctx);
                *made.lock().unwrap() = Some(windows.0.clone());
                Ok(Box::new(windows))
            }),
        );
        let Some(app) = app.lock().unwrap().take() else {
            return opened.map_err(|error| anyhow::anyhow!("The window couldn't open: {error}"));
        };
        if let Err(error) = &opened {
            log::error!("The window failed: {error}");
        }
        if opened.is_err() || !ui::wait_in_tray(&app) {
            app.lock().unwrap_or_else(|e| e.into_inner()).stop();
            return opened.map_err(|error| anyhow::anyhow!("The window failed: {error}"));
        }
        resting = Some(app);
    }
}
