//! The icon in the menu bar, for when the window is closed but music keeps playing.
use super::main_thread;
use crate::{
    model::Playback,
    platform::{
        Remote, TrayFlags,
        tray_menu::{self, build_menu, describe},
    },
    ui::theme::{icon_bytes, rasterize_svg},
};
use anyhow::Context;
use std::{cell::RefCell, sync::Arc};
use tokio::sync::watch;
use tray_icon::{TrayIcon, TrayIconBuilder};

const GHOST: &[u8] = include_bytes!("../../assets/icons/ghost.svg");
const ICON_SIZE: u32 = 44;

thread_local! {
    static ICON: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
}

/// Stands for the real icon, which can't leave the main thread.
struct MenuBarIcon;

impl tray_menu::Icon for MenuBarIcon {
    async fn create(now: Playback) -> anyhow::Result<Self> {
        main_thread::run(move |_| {
            let icon = build_icon(&now)?;
            ICON.set(Some(icon));
            Ok(Self)
        })
        .await?
    }

    fn show(&self, now: Playback) {
        main_thread::run_later(move |_| {
            ICON.with_borrow(|icon| {
                let Some(icon) = icon else { return };
                match build_menu(&now) {
                    Ok(menu) => icon.set_menu(Some(Box::new(menu))),
                    Err(error) => log::warn!("Couldn't change the menu bar menu: {error}"),
                }
                let _ = icon.set_tooltip(Some(describe(&now)));
            });
        });
    }
}

impl Drop for MenuBarIcon {
    fn drop(&mut self) {
        main_thread::run_later(|_| ICON.set(None));
    }
}

fn build_icon(now: &Playback) -> anyhow::Result<TrayIcon> {
    let picture = rasterize_svg(GHOST, ICON_SIZE, ICON_SIZE).context("no picture")?;
    let picture = tray_icon::Icon::from_rgba(icon_bytes(&picture), ICON_SIZE, ICON_SIZE)?;
    Ok(TrayIconBuilder::new()
        // The menu bar colours it to suit the wallpaper.
        .with_icon_templated(picture)
        .with_tooltip(describe(now))
        .with_menu(Box::new(build_menu(now)?))
        .build()?)
}

pub async fn run(flags: Arc<TrayFlags>, now: watch::Receiver<Playback>, remote: Remote) {
    tray_menu::keep_icon::<MenuBarIcon>(flags, now, remote).await;
}
