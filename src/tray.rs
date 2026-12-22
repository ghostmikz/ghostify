//! The icon in the top bar, for when the window is closed and the music isn't.
use crate::{core::{Ask, News}, model::Playback, soloist::Cmd};
use ksni::{MenuItem, TrayMethods, menu::StandardItem};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use tokio::sync::{Notify, mpsc::UnboundedSender, watch};

#[derive(Default)]
pub struct Flags {
    /// A tray icon is really there, so a closed window can be found again.
    pub up: AtomicBool,
    pub wanted: AtomicBool,
    pub changed: Notify,
}
struct Icon {
    now: Playback,
    ask: UnboundedSender<Ask>,
    news: std::sync::mpsc::Sender<News>,
    wake: Box<dyn Fn() + Send + Sync>,
    flags: Arc<Flags>,
    picture: Vec<ksni::Icon>,
}
impl Icon {
    fn tell(&self, news: News) {
        let _ = self.news.send(news);
        (self.wake)();
    }
}
impl ksni::Tray for Icon {
    fn id(&self) -> String { "dev.ghostmikz.Ghostly".into() }
    fn title(&self) -> String { "Ghostly".into() }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> { self.picture.clone() }
    fn activate(&mut self, _: i32, _: i32) { self.tell(News::Raise); }
    fn watcher_online(&self) { self.flags.up.store(true, Ordering::Relaxed); }
    fn watcher_offline(&self, _: ksni::OfflineReason) -> bool {
        // Nobody can see the icon now, so a hidden window has to come back.
        if self.flags.up.swap(false, Ordering::Relaxed) { self.tell(News::TrayLost); }
        true
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        let item = |label: String, enabled: bool, act: fn(&mut Self)| MenuItem::from(StandardItem { label: label.replace('_', "__"), enabled, activate: Box::new(act), ..Default::default() });
        let mut menu = Vec::new();
        if let Some(track) = &self.now.track {
            menu.push(item(format!("{} - {}", track.name, track.artist_line()).chars().take(60).collect(), false, |_| {}));
            menu.push(item(if self.now.playing { "Pause".into() } else { "Play".into() }, true, |t| { let _ = t.ask.send(Ask::Player(if t.now.playing { Cmd::Pause } else { Cmd::Play })); }));
            menu.push(item("Next".into(), true, |t| { let _ = t.ask.send(Ask::Player(Cmd::Next)); }));
            menu.push(item("Previous".into(), true, |t| { let _ = t.ask.send(Ask::Player(Cmd::Previous)); }));
            menu.push(MenuItem::Separator);
        }
        menu.push(item("Open Ghostly".into(), true, |t| t.tell(News::Raise)));
        menu.push(item("Quit".into(), true, |t| t.tell(News::Quit)));
        menu
    }
}

pub async fn run(flags: Arc<Flags>, mut now: watch::Receiver<Playback>, ask: UnboundedSender<Ask>, news: std::sync::mpsc::Sender<News>, wake: impl Fn() + Send + Sync + Clone + 'static) {
    let picture: Vec<_> = [22u32, 44].into_iter().filter_map(|size| {
        let image = crate::ui::theme::raster(crate::ui::theme::Icon::Ghost, size)?;
        Some(ksni::Icon { width: size as i32, height: size as i32, data: image.pixels().iter().flat_map(|p| [p.a(), p.r(), p.g(), p.b()]).collect() })
    }).collect();
    let mut told = false;
    loop {
        while !flags.wanted.load(Ordering::Relaxed) { flags.changed.notified().await; }
        let icon = Icon { now: now.borrow().clone(), ask: ask.clone(), news: news.clone(), wake: Box::new(wake.clone()), flags: flags.clone(), picture: picture.clone() };
        let handle = match icon.spawn().await {
            Ok(handle) => handle,
            Err(error) => {
                // Without a tray, closing the window simply closes Ghostly. One may still
                // turn up, when the desktop's extensions load or start again.
                if !std::mem::replace(&mut told, true) { log::info!("No tray icon yet: {error}"); }
                tokio::time::sleep(std::time::Duration::from_secs(10)).await;
                continue;
            }
        };
        flags.up.store(true, Ordering::Relaxed);
        while flags.wanted.load(Ordering::Relaxed) {
            tokio::select! {
                _ = flags.changed.notified() => {}
                changed = now.changed() => {
                    if changed.is_err() { return; }
                    let state = now.borrow_and_update().clone();
                    // Only what the menu shows, not every tick of the clock.
                    handle.update(move |icon| {
                        icon.now = state;
                    }).await;
                }
            }
        }
        flags.up.store(false, Ordering::Relaxed);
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
        fn registered_status_notifier_items(&self) -> Vec<String> { vec![] }
        #[zbus(property)]
        fn is_status_notifier_host_registered(&self) -> bool { true }
        #[zbus(property)]
        fn protocol_version(&self) -> i32 { 0 }
    }
    /// Run on a bus of its own: dbus-run-session -- cargo test tray_that -- --ignored
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs an empty session bus"]
    async fn a_tray_that_turns_up_late_is_used() {
        let flags = Arc::new(Flags::default());
        flags.wanted.store(true, Ordering::Relaxed);
        let ((_now, now), (ask, _asks), (news, _heard)) = (watch::channel(Playback::default()), tokio::sync::mpsc::unbounded_channel(), std::sync::mpsc::channel());
        tokio::spawn(run(flags.clone(), now, ask, news, || {}));
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(!flags.up.load(Ordering::Relaxed));
        let _bus = zbus::connection::Builder::session().name("org.kde.StatusNotifierWatcher").serve_at("/StatusNotifierWatcher", Watcher).build().await.unwrap();
        tokio::time::sleep(Duration::from_secs(11)).await;
        assert!(flags.up.load(Ordering::Relaxed));
    }
}
