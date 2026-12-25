//! Follows Windows' light or dark setting for apps.
use crate::platform::show_light;
use windows::Win32::System::Registry::{HKEY, REG_NOTIFY_CHANGE_LAST_SET, RegNotifyChangeKeyValue};
use windows_registry::CURRENT_USER;

const SETTINGS: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

pub async fn watch(wake: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        if let Err(error) = watch_registry(wake) {
            log::warn!("Can't tell if Windows is light or dark: {error}");
        }
    });
}

fn watch_registry(wake: impl Fn()) -> windows::core::Result<()> {
    let settings = CURRENT_USER
        .options()
        .read()
        .access(windows::Win32::System::Registry::KEY_NOTIFY.0)
        .open(SETTINGS)?;
    loop {
        // Windows is light until someone chooses otherwise.
        let is_light = settings.get_u32("AppsUseLightTheme").unwrap_or(1) != 0;
        show_light(is_light, &wake);
        unsafe {
            RegNotifyChangeKeyValue(
                HKEY(settings.as_raw()),
                false,
                REG_NOTIFY_CHANGE_LAST_SET,
                None,
                false,
            )
            .ok()?;
        }
    }
}
