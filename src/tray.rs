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
    loop {
        while !flags.wanted.load(Ordering::Relaxed) { flags.changed.notified().await; }
        let icon = Icon { now: now.borrow().clone(), ask: ask.clone(), news: news.clone(), wake: Box::new(wake.clone()), flags: flags.clone(), picture: picture.clone() };
        let handle = match icon.spawn().await {
            Ok(handle) => handle,
            Err(error) => {
                // Without a tray, closing the window simply closes Ghostly.
                log::info!("No tray icon: {error}");
                return;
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
