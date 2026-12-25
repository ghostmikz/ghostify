//! Everything that differs between Linux, macOS and Windows. The three folders offer the same
//! functions, so the rest of the app doesn't need to know where it runs.
#[cfg(target_os = "linux")]
#[path = "linux/mod.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "macos/mod.rs"]
mod system;
#[cfg(windows)]
#[path = "windows/mod.rs"]
mod system;
#[cfg(not(target_os = "linux"))]
#[path = "tray_menu.rs"]
mod tray_menu;
#[cfg(unix)]
#[path = "unix.rs"]
mod unix;

use crate::{
    core::{Ask, News},
    model::Playback,
    soloist::Cmd,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::Sender,
};
pub use system::*;
use tokio::sync::{Notify, mpsc::UnboundedSender};

/// Starts Ghostify without a window, with just the tray icon.
pub const IN_TRAY: &str = "--in-tray";

pub static DESKTOP_IS_LIGHT: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
pub struct TrayFlags {
    /// Whether the desktop actually shows the icon.
    pub visible: AtomicBool,
    pub wanted: AtomicBool,
    pub changed: Notify,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrayAction {
    Play,
    Pause,
    Next,
    Previous,
    Open,
    Quit,
}

pub enum TrayItem {
    Song(String),
    Button(&'static str, TrayAction),
    Separator,
}

/// Passes on what the user does outside the window.
#[derive(Clone)]
pub struct Remote {
    pub ask: UnboundedSender<Ask>,
    pub news: Sender<News>,
    pub wake: Arc<dyn Fn() + Send + Sync>,
}

impl Remote {
    pub fn send(&self, cmd: Cmd) {
        let _ = self.ask.send(Ask::Player(cmd));
    }

    pub fn send_news(&self, news: News) {
        let _ = self.news.send(news);
        (self.wake)();
    }

    pub fn act(&self, action: TrayAction) {
        match action {
            TrayAction::Play => self.send(Cmd::Play),
            TrayAction::Pause => self.send(Cmd::Pause),
            TrayAction::Next => self.send(Cmd::Next),
            TrayAction::Previous => self.send(Cmd::Previous),
            TrayAction::Open => self.send_news(News::Raise),
            TrayAction::Quit => self.send_news(News::Quit),
        }
    }
}

pub fn tray_menu(now: &Playback) -> Vec<TrayItem> {
    let mut menu = Vec::new();
    if let Some(track) = &now.track {
        let song = format!("{} - {}", track.name, track.artist_names());
        menu.extend([
            TrayItem::Song(song.chars().take(60).collect()),
            if now.playing {
                TrayItem::Button("Pause", TrayAction::Pause)
            } else {
                TrayItem::Button("Play", TrayAction::Play)
            },
            TrayItem::Button("Next", TrayAction::Next),
            TrayItem::Button("Previous", TrayAction::Previous),
            TrayItem::Separator,
        ]);
    }
    menu.extend([
        TrayItem::Button("Open Ghostify", TrayAction::Open),
        TrayItem::Button("Quit", TrayAction::Quit),
    ]);
    menu
}

pub fn show_light(is_light: bool, wake: &impl Fn()) {
    DESKTOP_IS_LIGHT.store(is_light, Ordering::Relaxed);
    wake();
}
