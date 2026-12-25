//! Opening Ghostify when the user logs in, with Windows' own list of startup apps.
use crate::platform::IN_TRAY;
use std::path::Path;
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows_registry::CURRENT_USER;

const STARTUP_APPS: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Windows remembers which startup apps the user switched off in its own settings.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

pub struct Autostart {
    name: String,
}

impl Autostart {
    pub fn new(_config: &Path) -> Self {
        Self {
            name: "Ghostify".into(),
        }
    }

    /// Read each time, since Windows' own settings can change it too.
    pub fn is_on(&self) -> bool {
        let is_listed = CURRENT_USER
            .open(STARTUP_APPS)
            .and_then(|apps| apps.get_string(&self.name))
            .is_ok();
        let is_blocked = CURRENT_USER
            .open(APPROVED)
            .and_then(|approved| approved.get_value(&self.name))
            // An odd first number means switched off.
            .is_ok_and(|value| value.first().is_some_and(|first| first % 2 == 1));
        is_listed && !is_blocked
    }

    pub fn turn_on(&self) -> std::io::Result<()> {
        let program = std::env::current_exe()?;
        CURRENT_USER
            .create(STARTUP_APPS)?
            .set_string(&self.name, format!("\"{}\" {IN_TRAY}", program.display()))?;
        self.forget(APPROVED)
    }

    pub fn turn_off(&self) -> std::io::Result<()> {
        self.forget(STARTUP_APPS)
    }

    fn forget(&self, list: &str) -> std::io::Result<()> {
        let removed = CURRENT_USER
            .options()
            .read()
            .write()
            .open(list)
            .and_then(|list| list.remove_value(&self.name));
        match removed {
            Err(error) if error.code() != ERROR_FILE_NOT_FOUND.to_hresult() => Err(error.into()),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_at_login_can_be_switched_on_and_off() {
        let autostart = Autostart {
            name: format!("Ghostify test {}", std::process::id()),
        };
        assert!(!autostart.is_on());
        autostart.turn_off().unwrap();
        autostart.turn_on().unwrap();
        assert!(autostart.is_on());
        let approved = CURRENT_USER.create(APPROVED).unwrap();
        approved
            .set_bytes(
                &autostart.name,
                windows_registry::Type::Bytes,
                &[3, 0, 0, 0],
            )
            .unwrap();
        assert!(!autostart.is_on(), "switched off in Windows' settings");
        autostart.turn_on().unwrap();
        assert!(autostart.is_on());
        autostart.turn_off().unwrap();
        assert!(!autostart.is_on());
    }
}
