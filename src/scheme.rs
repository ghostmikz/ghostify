//! Follows the desktop's light or dark setting.
use futures_util::StreamExt;
use mpris_server::zbus::{self, OwnedVariant, Variant};
use std::sync::atomic::{AtomicBool, Ordering};

pub static DESKTOP_IS_LIGHT: AtomicBool = AtomicBool::new(false);

const NAMESPACE: &str = "org.freedesktop.appearance";
const KEY: &str = "color-scheme";

/// 1 means dark. GNOME reports its light style as 0, "no preference".
fn parse_is_light(value: &Variant) -> Option<bool> {
    match value {
        Variant::Variant(inner) => parse_is_light(inner),
        Variant::U32(scheme) => Some(*scheme != 1),
        _ => None,
    }
}
pub async fn watch_color_scheme(wake: impl Fn()) {
    if let Err(error) = watch_portal(wake).await {
        log::warn!("Can't tell if the desktop is light or dark: {error}");
    }
}
async fn watch_portal(wake: impl Fn()) -> zbus::Result<()> {
    let bus = zbus::Connection::session().await?;
    let portal = zbus::Proxy::new(
        &bus,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Settings",
    )
    .await?;
    let mut changes = portal.receive_signal("SettingChanged").await?;
    let set = |value: &Variant| {
        if let Some(light) = parse_is_light(value) {
            DESKTOP_IS_LIGHT.store(light, Ordering::Relaxed);
            wake();
        }
    };
    let now: OwnedVariant = portal.call("Read", &(NAMESPACE, KEY)).await?;
    set(&now);
    while let Some(change) = changes.next().await {
        let body = change.body();
        if let Ok((space, name, value)) = body.deserialize::<(String, String, Variant)>()
            && space == NAMESPACE
            && name == KEY
        {
            set(&value);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_wish_for_dark_is_dark() {
        assert_eq!(parse_is_light(&Variant::U32(1)), Some(false));
        assert_eq!(
            parse_is_light(&Variant::Variant(Box::new(Variant::U32(0)))),
            Some(true)
        );
        assert_eq!(parse_is_light(&Variant::U32(2)), Some(true));
        assert_eq!(parse_is_light(&Variant::Bool(true)), None);
    }
    #[tokio::test]
    #[ignore = "asks the desktop"]
    async fn real_desktop_says_light_or_dark() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            watch_color_scheme(move || {
                let _ = tx.send(DESKTOP_IS_LIGHT.load(Ordering::Relaxed));
            })
            .await
        });
        let mut heard = vec![];
        while let Ok(Some(light)) =
            tokio::time::timeout(std::time::Duration::from_secs(3), rx.recv()).await
        {
            heard.push(light);
        }
        println!("light: {heard:?}");
        assert!(!heard.is_empty());
    }
}
