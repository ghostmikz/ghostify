//! The tray icon, for when the window is closed but music keeps playing.
use crate::{
    core::News,
    model::Playback,
    platform::{Remote, TrayAction, TrayFlags, TrayItem, tray_menu},
    ui::theme::{icon_bytes, rasterize_svg},
};
use ksni::{MenuItem, TrayMethods, menu::StandardItem};
use std::sync::{Arc, atomic::Ordering};
use tokio::sync::watch;

const GHOST: &[u8] = include_bytes!("../../assets/icons/ghost.svg");

struct TrayIcon {
    now: Playback,
    remote: Remote,
    flags: Arc<TrayFlags>,
    pixmap: Vec<ksni::Icon>,
}

impl ksni::Tray for TrayIcon {
    fn id(&self) -> String {
        "dev.ghostmikz.Ghostify".into()
    }

    fn title(&self) -> String {
        "Ghostify".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.pixmap.clone()
    }

    fn activate(&mut self, _: i32, _: i32) {
        self.remote.act(TrayAction::Open);
    }

    fn watcher_online(&self) {
        self.flags.visible.store(true, Ordering::Relaxed);
    }

    fn watcher_offline(&self, _: ksni::OfflineReason) -> bool {
        // Reopen a hidden window, since the user can't reach it any more.
        if self.flags.visible.swap(false, Ordering::Relaxed) {
            self.remote.send_news(News::TrayLost);
        }
        true
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let item = |label: &str, action: Option<TrayAction>| {
            MenuItem::from(StandardItem {
                label: label.replace('_', "__"),
                enabled: action.is_some(),
                activate: Box::new(move |tray: &mut Self| {
                    if let Some(action) = action {
                        tray.remote.act(action);
                    }
                }),
                ..Default::default()
            })
        };
        tray_menu(&self.now)
            .iter()
            .map(|entry| match entry {
                TrayItem::Song(name) => item(name, None),
                TrayItem::Button(label, action) => item(label, Some(*action)),
                TrayItem::Separator => MenuItem::Separator,
            })
            .collect()
    }
}

pub async fn run(flags: Arc<TrayFlags>, mut now: watch::Receiver<Playback>, remote: Remote) {
    let picture: Vec<_> = [22u32, 44]
        .into_iter()
        .filter_map(|size| {
            Some(ksni::Icon {
                width: size as i32,
                height: size as i32,
                data: icon_bytes(&rasterize_svg(GHOST, size, size)?)
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|[r, g, b, a]| [*a, *r, *g, *b])
                    .collect(),
            })
        })
        .collect();
    let mut told = false;
    loop {
        while !flags.wanted.load(Ordering::Relaxed) {
            flags.changed.notified().await;
        }
        let icon = TrayIcon {
            now: now.borrow().clone(),
            remote: remote.clone(),
            flags: flags.clone(),
            pixmap: picture.clone(),
        };
        let handle = match icon.spawn().await {
            Ok(handle) => handle,
            Err(error) => {
                // The desktop's tray may load later, for example with GNOME extensions.
                if !std::mem::replace(&mut told, true) {
                    log::info!("No tray icon yet: {error}");
                }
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
                    handle.update(move |icon| icon.now = state).await;
                }
            }
        }
        flags.visible.store(false, Ordering::Relaxed);
        handle.shutdown().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mpris_server::zbus;
    use std::time::Duration;

    struct Watcher;

    #[zbus::interface(name = "org.kde.StatusNotifierWatcher", crate = "mpris_server::zbus")]
    impl Watcher {
        fn register_status_notifier_item(&self, _service: String) {}

        fn register_status_notifier_host(&self, _service: String) {}

        #[zbus(property)]
        fn registered_status_notifier_items(&self) -> Vec<String> {
            vec![]
        }

        #[zbus(property)]
        fn is_status_notifier_host_registered(&self) -> bool {
            true
        }

        #[zbus(property)]
        fn protocol_version(&self) -> i32 {
            0
        }
    }

    /// Run on a bus of its own: dbus-run-session -- cargo test tray_that -- --ignored
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs an empty session bus"]
    async fn a_tray_that_turns_up_late_is_used() {
        let flags = Arc::new(TrayFlags::default());
        flags.wanted.store(true, Ordering::Relaxed);
        let ((_now, now), (ask, _asks), (news, _heard)) = (
            watch::channel(Playback::default()),
            tokio::sync::mpsc::unbounded_channel(),
            std::sync::mpsc::channel(),
        );
        let remote = Remote {
            ask,
            news,
            wake: Arc::new(|| {}),
        };
        tokio::spawn(run(flags.clone(), now, remote));
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(!flags.visible.load(Ordering::Relaxed));
        let _bus = zbus::connection::Builder::session()
            .name("org.kde.StatusNotifierWatcher")
            .serve_at("/StatusNotifierWatcher", Watcher)
            .build()
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_secs(11)).await;
        assert!(flags.visible.load(Ordering::Relaxed));
    }
}
