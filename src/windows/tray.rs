//! The icon in the corner of the taskbar, for when the window is closed but music keeps playing.
use crate::{
    model::Playback,
    platform::{
        Remote, TrayAction, TrayFlags,
        tray_menu::{self, build_menu, describe},
    },
    ui::theme::{Icon, icon_bytes, raster},
};
use std::sync::{
    Arc,
    mpsc::{Receiver, Sender, channel},
};
use tokio::sync::watch;
use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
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

enum Order {
    Show(Box<Playback>),
    Remove,
}

/// The icon lives on a thread of its own, because Windows sends its clicks to the thread that made it.
struct IconThread {
    id: u32,
    orders: Sender<Order>,
}

impl tray_menu::Icon for IconThread {
    async fn create(now: Playback) -> anyhow::Result<Self> {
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

    fn show(&self, now: Playback) {
        self.send(Order::Show(Box::new(now)));
    }
}

impl Drop for IconThread {
    fn drop(&mut self) {
        self.send(Order::Remove);
    }
}

impl IconThread {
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

pub async fn run(flags: Arc<TrayFlags>, now: watch::Receiver<Playback>, remote: Remote) {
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
    tray_menu::keep_icon::<IconThread>(flags, now, remote).await;
}
