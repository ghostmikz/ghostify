//! A notification from the desktop, for when there is no window to show something in.
use mpris_server::zbus::{self, Variant};
use std::{collections::HashMap, time::Duration};

/// The desktop keeps these until the user has seen them.
const CRITICAL: u8 = 2;
/// Without a desktop nobody may answer.
const LONGEST_WAIT: Duration = Duration::from_secs(3);

/// Tells the user why there is no window.
pub fn show_error(text: &str) {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    let sent = runtime.block_on(async { tokio::time::timeout(LONGEST_WAIT, notify(text)).await });
    if let Ok(Err(error)) = sent {
        log::warn!("Couldn't show a notification: {error}");
    }
}

async fn notify(text: &str) -> zbus::Result<()> {
    let bus = zbus::Connection::session().await?;
    let notifications = zbus::Proxy::new(
        &bus,
        "org.freedesktop.Notifications",
        "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications",
    )
    .await?;
    let (replaces, icon, buttons) = (0u32, "dev.ghostmikz.Ghostify", Vec::<&str>::new());
    let hints = HashMap::from([("urgency", Variant::from(CRITICAL))]);
    let default_time = -1i32;
    notifications
        .call_method(
            "Notify",
            &(
                "Ghostify",
                replaces,
                icon,
                "Ghostify",
                text,
                buttons,
                hints,
                default_time,
            ),
        )
        .await?;
    Ok(())
}
