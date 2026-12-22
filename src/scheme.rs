//! Whether the desktop is set to light or dark, and when that changes.
use futures_util::StreamExt;
use mpris_server::zbus::{self, OwnedVariant, Variant};
use std::sync::atomic::{AtomicBool, Ordering};

/// True while the desktop is light. Dark until the desktop has answered.
pub static LIGHT: AtomicBool = AtomicBool::new(false);

const SPACE: &str = "org.freedesktop.appearance";
const NAME: &str = "color-scheme";

/// 1 asks for dark. GNOME's light style says 0, "no preference".
fn light(value: &Variant) -> Option<bool> {
    match value {
        Variant::Variant(inner) => light(inner),
        Variant::U32(scheme) => Some(*scheme != 1),
        _ => None,
    }
}
pub async fn follow(wake: impl Fn()) {
    if let Err(error) = watch(wake).await { log::warn!("Can't tell if the desktop is light or dark: {error}"); }
}
async fn watch(wake: impl Fn()) -> zbus::Result<()> {
    let bus = zbus::Connection::session().await?;
    let portal = zbus::Proxy::new(&bus, "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Settings").await?;
    let mut changes = portal.receive_signal("SettingChanged").await?;
    let set = |value: &Variant| if let Some(light) = light(value) {
        LIGHT.store(light, Ordering::Relaxed);
        wake();
    };
    let now: OwnedVariant = portal.call("Read", &(SPACE, NAME)).await?;
    set(&now);
    while let Some(change) = changes.next().await {
        let body = change.body();
        if let Ok((space, name, value)) = body.deserialize::<(String, String, Variant)>() && space == SPACE && name == NAME { set(&value); }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_wish_for_dark_is_dark() {
        assert_eq!(light(&Variant::U32(1)), Some(false));
        assert_eq!(light(&Variant::Variant(Box::new(Variant::U32(0)))), Some(true));
        assert_eq!(light(&Variant::U32(2)), Some(true));
        assert_eq!(light(&Variant::Bool(true)), None);
    }
    #[tokio::test]
    #[ignore = "asks the desktop"]
    async fn real_desktop_says_light_or_dark() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move { follow(move || { let _ = tx.send(LIGHT.load(Ordering::Relaxed)); }).await });
        let mut heard = vec![];
        while let Ok(Some(light)) = tokio::time::timeout(std::time::Duration::from_secs(3), rx.recv()).await { heard.push(light); }
        println!("light: {heard:?}");
        assert!(!heard.is_empty());
    }
}
