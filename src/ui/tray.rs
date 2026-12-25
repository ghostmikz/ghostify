//! Waiting in the tray without a window.
use super::*;

/// The tray icon tries again every ten seconds, so this gives it a few chances.
const TRAY_WAIT: Duration = Duration::from_secs(35);

impl App {
    pub fn stays_in_tray(&self) -> bool {
        self.settings.tray
            && self
                .core
                .as_ref()
                .is_some_and(|c| c.tray.visible.load(Ordering::Relaxed))
    }
}

/// At login the desktop may show its tray later than it starts apps. Returns whether it came.
pub fn wait_for_tray(app: &Mutex<App>) -> bool {
    let started_at = Instant::now();
    while started_at.elapsed() < TRAY_WAIT {
        let mut app = lock(app);
        app.receive_news(&egui::Context::default());
        if app.raised || app.quitting {
            return false;
        }
        if app.stays_in_tray() {
            return true;
        }
        drop(app);
        platform::rest(Duration::from_millis(200));
    }
    false
}

/// Returns true to open the window again.
pub fn wait_in_tray(app: &Arc<Mutex<App>>) -> bool {
    {
        let mut app = lock(app);
        if std::mem::take(&mut app.reopening) && !app.quitting {
            if app.mini_closing_at.take().is_some() {
                app.mini = false;
                app.mini_alive.store(false, Ordering::Relaxed);
            }
            app.mini_initial_size = app.settings.sizes.sanitized().mini;
            return true;
        }
        app.raised = false;
        app.mini = false;
        app.mini_closing_at = None;
        app.mini_alive.store(false, Ordering::Relaxed);
        if app.resized_at.take().is_some() {
            app.save_settings();
        }
        if app.quitting || !app.stays_in_tray() {
            return false;
        }
        if let Some(core) = &app.core {
            core.audio_tap.set_watched(false);
        }
    }
    loop {
        platform::rest(Duration::from_millis(200));
        let mut app = lock(app);
        // The old window's context is gone.
        app.receive_news(&egui::Context::default());
        if app.quitting {
            return false;
        }
        if std::mem::take(&mut app.raised) {
            return true;
        }
    }
}
