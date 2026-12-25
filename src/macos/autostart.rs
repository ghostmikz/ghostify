//! Opening Ghostify when the user logs in, with a launch agent.
use crate::platform::IN_TRAY;
use std::path::{Path, PathBuf};

const NAME: &str = "dev.ghostmikz.Ghostify";

pub struct Autostart {
    file: PathBuf,
}

impl Autostart {
    /// `config` is Ghostify's own folder in the user's `Library/Application Support`.
    pub fn new(config: &Path) -> Self {
        let library = config.ancestors().nth(2).unwrap_or(config);
        Self {
            file: library.join("LaunchAgents").join(format!("{NAME}.plist")),
        }
    }

    pub fn is_on(&self) -> bool {
        self.file.exists()
    }

    pub fn turn_on(&self) -> std::io::Result<()> {
        if let Some(folder) = self.file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let agent = launch_agent(&std::env::current_exe()?);
        crate::store::write_atomic(&self.file, agent.as_bytes())
    }

    pub fn turn_off(&self) -> std::io::Result<()> {
        match std::fs::remove_file(&self.file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

fn launch_agent(program: &Path) -> String {
    let program = program
        .to_string_lossy()
        .replace('&', "&amp;")
        .replace('<', "&lt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key><string>{NAME}</string>
    <key>AssociatedBundleIdentifiers</key><string>{NAME}</string>
    <key>ProgramArguments</key>
    <array><string>{program}</string><string>{IN_TRAY}</string></array>
    <key>RunAtLoad</key><true/>
    <key>LimitLoadToSessionType</key><string>Aqua</string>
</dict>
</plist>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_at_login_can_be_switched_on_and_off() {
        let library = std::env::temp_dir().join(format!("ghostify-login-{}", std::process::id()));
        let autostart = Autostart::new(&library.join("Application Support/Ghostify"));
        assert!(!autostart.is_on());
        autostart.turn_off().unwrap();
        autostart.turn_on().unwrap();
        assert!(autostart.is_on());
        let file = library.join("LaunchAgents/dev.ghostmikz.Ghostify.plist");
        let check = std::process::Command::new("plutil").arg(&file).status();
        assert!(check.unwrap().success(), "macOS can't read it");
        autostart.turn_off().unwrap();
        assert!(!autostart.is_on());
        std::fs::remove_dir_all(library).unwrap();
    }

    #[test]
    fn a_folder_with_odd_letters_is_written_correctly() {
        assert!(launch_agent(Path::new("/A & <B>/ghostify")).contains("/A &amp; &lt;B>/ghostify"));
    }
}
