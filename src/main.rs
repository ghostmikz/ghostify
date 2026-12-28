//! Starts the app, and opens its window again after it waited in the tray.

// No console window next to the app on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod art;
mod core;
#[cfg(debug_assertions)]
mod demo;
mod lock;
mod lyrics;
mod model;
mod platform;
mod soloist;
mod spectrum;
mod spotify;
mod store;
mod ui;

use eframe::egui;
use lock::lock;
use std::sync::{Arc, Mutex};

fn main() -> anyhow::Result<()> {
    let result = run();
    if let Err(error) = &result {
        // Nobody sees the terminal of an app opened from a menu.
        platform::show_error(&format!("{error:#}"));
    }
    result
}

fn run() -> anyhow::Result<()> {
    if std::env::args().any(|a| a == "--version") {
        println!("ghostify {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let dirs = store::Dirs::new()?;
    let log = dirs.state.join("ghostify.log");
    let demo = cfg!(debug_assertions) && std::env::args().nth(1).as_deref() == Some("--demo");
    if !demo {
        let _ = std::fs::rename(&log, dirs.state.join("ghostify.previous.log"));
    }
    start_logging(&log);

    let options = |sizes: store::Sizes| {
        let mut options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_app_id("dev.ghostmikz.Ghostify")
                .with_title("Ghostify")
                .with_inner_size(sizes.main)
                .with_maximized(sizes.maximized)
                .with_min_inner_size(store::Sizes::MIN_MAIN)
                .with_decorations(false)
                .with_transparent(true)
                .with_icon(ui::theme::window_icon()),
            // Windows would put it partly outside a small screen.
            centered: true,
            ..Default::default()
        };
        platform::share_turns_to_draw(&mut options);
        options
    };
    #[cfg(debug_assertions)]
    if std::env::args().nth(1).as_deref() == Some("--demo") {
        return demo::run(dirs, options(Default::default()));
    }
    let Some(_lock) = dirs.lock_instance() else {
        if let Err(error) = platform::raise_running_instance() {
            eprintln!("Ghostify is already running, and didn't answer: {error}");
        }
        return Ok(());
    };
    let settings: store::Settings = store::load_json(&dirs.config.join("settings.json"));
    // Wayland can't hide a window, so closing to the tray destroys it and this loop waits to open a
    // new one.
    let mut resting: Option<Arc<Mutex<ui::App>>> = None;
    if settings.tray && std::env::args().any(|a| a == platform::IN_TRAY) {
        if platform::TRAY_NEEDS_A_WINDOW_FIRST {
            // It is never seen, because it fails before it opens.
            let never_open = Box::new(|_: &eframe::CreationContext| Err("not now".into()));
            let _ = eframe::run_native("Ghostify", options(settings.sizes), never_open);
        }
        let app = ui::App::new(&Default::default(), dirs.clone(), settings.clone(), true)?;
        let app = Arc::new(Mutex::new(app));
        if ui::wait_for_tray(&app) && !ui::wait_in_tray(&app) {
            lock(&app).stop();
            return Ok(());
        }
        resting = Some(app);
    }
    loop {
        let sizes = resting
            .as_ref()
            .map_or(settings.sizes, |app| lock(app).window_sizes())
            .sanitized();
        let app: Arc<Mutex<Option<Arc<Mutex<ui::App>>>>> = Default::default();
        let (made, dirs, settings) = (app.clone(), dirs.clone(), settings.clone());
        let opened = eframe::run_native(
            "Ghostify",
            options(sizes),
            Box::new(move |cc| {
                let windows = match resting {
                    Some(app) => ui::Windows(app),
                    None => ui::Windows::new(ui::App::new(&cc.egui_ctx, dirs, settings, true)?),
                };
                platform::ignore_raw_mouse_movement();
                windows.app().attach_window(&cc.egui_ctx);
                *made.lock().unwrap() = Some(windows.0.clone());
                Ok(Box::new(windows))
            }),
        );
        let Some(app) = app.lock().unwrap().take() else {
            return opened.map_err(explain);
        };
        if let Err(error) = &opened {
            log::error!("The window failed: {error}");
        }
        if opened.is_err() || !ui::wait_in_tray(&app) {
            lock(&app).stop();
            return opened.map_err(explain);
        }
        resting = Some(app);
    }
}

fn start_logging(file: &std::path::Path) {
    let mut logger = env_logger::Builder::new();
    logger
        .filter_level(log::LevelFilter::Warn)
        .filter_module("ghostify", log::LevelFilter::Info)
        .parse_default_env();
    if !cfg!(debug_assertions)
        && let Ok(file) = std::fs::File::create(file)
    {
        logger.target(env_logger::Target::Pipe(Box::new(file)));
    }
    logger.init();
}

fn explain(error: eframe::Error) -> anyhow::Error {
    use eframe::Error::{Glutin, NoGlutinConfigs, OpenGL};
    let advice = match &error {
        Glutin(_) | NoGlutinConfigs(..) | OpenGL(_) => {
            " The graphics driver is probably missing or too old. Installing the newest one usually \
             helps."
        }
        _ => "",
    };
    anyhow::anyhow!("Ghostify can't show its window.{advice}\n\nDetails: {error}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_graphics_problems_blame_the_graphics_driver() {
        let graphics = eframe::Error::OpenGL("too old".to_owned().into());
        let text = explain(graphics).to_string();
        assert!(text.contains("graphics driver") && text.contains("too old"));
        let other = eframe::Error::AppCreation("no home folder".into());
        let text = explain(other).to_string();
        assert!(!text.contains("graphics driver") && text.contains("no home folder"));
    }
}
