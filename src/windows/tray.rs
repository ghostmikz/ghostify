//! The icon in the corner of the taskbar, for when the window is closed but music keeps playing.
use crate::{
    model::Playback,
    platform::{Remote, TrayAction, TrayFlags, TrayItem, tray_menu},
    ui::theme::{Icon, icon_bytes, raster},
};
use std::sync::{
    Arc,
    atomic::Ordering,
    mpsc::{Receiver, Sender, channel},
};
use tokio::sync::watch;
use tray_icon::{
    MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::WindowsAndMessaging::{
        DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
        TranslateMessage, WM_APP,
    },
};

const ICON_SIZE: u32 = 32;
/// Tells the icon's thread to look at its orders.
const NEW_ORDER: u32 = WM_APP + 1;
const BUTTONS: [(&str, TrayAction); 6] = [
    ("play", TrayAction::Play),
    ("pause", TrayAction::Pause),
    ("next", TrayAction::Next),
    ("previous", TrayAction::Previous),
    ("open", TrayAction::Open),
    ("quit", TrayAction::Quit),
];

enum Order {
    Show(Box<Playback>),
    Remove,
}
/// The icon lives on a thread of its own, because Windows sends its clicks to the thread that made it.
struct IconThread {
    id: u32,
    orders: Sender<Order>,
}
impl IconThread {
    async fn start(now: Playback) -> anyhow::Result<Self> {
        let (orders, waiting) = channel();
        let (tell, started) = tokio::sync::oneshot::channel();
        std::thread::Builder::new()
            .name("tray".into())
            .spawn(move || run_icon(now, waiting, tell))?;
        Ok(Self {
            id: started.await??,
            orders,
        })
    }
    fn send(&self, order: Order) {
        let _ = self.orders.send(order);
        let _ = unsafe { PostThreadMessageW(self.id, NEW_ORDER, WPARAM(0), LPARAM(0)) };
    }
}

fn run_icon(
    now: Playback,
    orders: Receiver<Order>,
    tell: tokio::sync::oneshot::Sender<anyhow::Result<u32>>,
) {
    let mut message = MSG::default();
    // Asking for messages once gives this thread a place to receive them.
    let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE) };
    let icon = match build_icon(&now) {
        Ok(icon) => icon,
        Err(error) => {
            let _ = tell.send(Err(error));
            return;
        }
    };
    let _ = tell.send(Ok(unsafe { GetCurrentThreadId() }));
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        if message.hwnd.is_invalid() && message.message == NEW_ORDER {
            for order in orders.try_iter() {
                match order {
                    Order::Show(now) => match build_menu(&now) {
                        Ok(menu) => {
                            icon.set_menu(Some(Box::new(menu)));
                            let _ = icon.set_tooltip(Some(describe(&now)));
                        }
                        Err(error) => log::warn!("Couldn't change the tray menu: {error}"),
                    },
                    Order::Remove => return,
                }
            }
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}
/// The taskbar can be light or dark, so the ghost brings its own background.
fn build_icon(now: &Playback) -> anyhow::Result<tray_icon::TrayIcon> {
    let picture = raster(Icon::LogoDark, ICON_SIZE).ok_or_else(|| anyhow::anyhow!("no picture"))?;
    Ok(TrayIconBuilder::new()
        .with_icon(tray_icon::Icon::from_rgba(
            icon_bytes(&picture),
            ICON_SIZE,
            ICON_SIZE,
        )?)
        .with_tooltip(describe(now))
        .with_menu(Box::new(build_menu(now)?))
        .with_menu_on_left_click(false)
        .build()?)
}
fn build_menu(now: &Playback) -> anyhow::Result<Menu> {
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
fn describe(now: &Playback) -> String {
    now.track.as_ref().map_or("Ghostify".into(), |track| {
        // Windows shows at most 127 letters.
        format!("{} - {}", track.name, track.artist_names())
            .chars()
            .take(100)
            .collect()
    })
}

pub async fn run(flags: Arc<TrayFlags>, mut now: watch::Receiver<Playback>, remote: Remote) {
    let clicked = remote.clone();
    TrayIconEvent::set_event_handler(Some(move |event| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            clicked.act(TrayAction::Open);
        }
    }));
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
        let icon = match IconThread::start(shown.clone()).await {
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
                        icon.send(Order::Remove);
                        return;
                    }
                    let state = now.borrow_and_update().clone();
                    // The position changes all the time, and replacing the menu would close it.
                    if (&state.track, state.playing) != (&shown.track, shown.playing) {
                        shown = state;
                        icon.send(Order::Show(Box::new(shown.clone())));
                    }
                }
            }
        }
        flags.visible.store(false, Ordering::Relaxed);
        icon.send(Order::Remove);
    }
}
