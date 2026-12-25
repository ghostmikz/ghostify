//! The tray icon's menu on Windows and macOS, which use the same library for it.
use crate::{
    model::Playback,
    platform::{Remote, TrayAction, TrayFlags, TrayItem, tray_menu},
};
use std::sync::{Arc, atomic::Ordering};
use tokio::sync::watch;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};

const BUTTONS: [(&str, TrayAction); 6] = [
    ("play", TrayAction::Play),
    ("pause", TrayAction::Pause),
    ("next", TrayAction::Next),
    ("previous", TrayAction::Previous),
    ("open", TrayAction::Open),
    ("quit", TrayAction::Quit),
];

/// An icon in the tray, on whichever thread the system wants it. Dropping it takes it away.
pub trait Icon: Sized + Send + Sync {
    fn create(now: Playback) -> impl Future<Output = anyhow::Result<Self>> + Send;

    fn show(&self, now: Playback);
}

pub fn build_menu(now: &Playback) -> anyhow::Result<Menu> {
    let menu = Menu::new();
    for entry in tray_menu(now) {
        match entry {
            TrayItem::Song(name) => {
                menu.append(&MenuItem::new(name.replace('&', "&&"), false, None))?
            }
            TrayItem::Button(label, action) => {
                let id = BUTTONS
                    .iter()
                    .find(|(_, a)| *a == action)
                    .map_or("", |(id, _)| *id);
                menu.append(&MenuItem::with_id(id, label, true, None))?
            }
            TrayItem::Separator => menu.append(&PredefinedMenuItem::separator())?,
        }
    }
    Ok(menu)
}

pub fn describe(now: &Playback) -> String {
    now.track.as_ref().map_or("Ghostify".into(), |track| {
        // Windows shows at most 127 letters.
        format!("{} - {}", track.name, track.artist_names())
            .chars()
            .take(100)
            .collect()
    })
}

pub async fn keep_icon<I: Icon>(
    flags: Arc<TrayFlags>,
    mut now: watch::Receiver<Playback>,
    remote: Remote,
) {
    MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        if let Some((_, action)) = BUTTONS.iter().find(|(id, _)| event.id == *id) {
            remote.act(*action);
        }
    })));
    loop {
        while !flags.wanted.load(Ordering::Relaxed) {
            flags.changed.notified().await;
        }
        let mut shown = now.borrow_and_update().clone();
        let icon = match I::create(shown.clone()).await {
            Ok(icon) => icon,
            Err(error) => {
                log::warn!("No tray icon yet: {error}");
                tokio::time::sleep(std::time::Duration::from_secs(10)).await;
                continue;
            }
        };
        flags.visible.store(true, Ordering::Relaxed);
        while flags.wanted.load(Ordering::Relaxed) {
            tokio::select! {
                _ = flags.changed.notified() => {}
                changed = now.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    let state = now.borrow_and_update().clone();
                    // The position changes all the time, and replacing the menu would close it.
                    if (&state.track, state.playing) != (&shown.track, shown.playing) {
                        shown = state;
                        icon.show(shown.clone());
                    }
                }
            }
        }
        flags.visible.store(false, Ordering::Relaxed);
    }
}
