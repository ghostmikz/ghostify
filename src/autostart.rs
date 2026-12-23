//! Opening Ghostify when the user logs in, with the desktop's own list of startup apps.
use std::path::{Path, PathBuf};

const FILE_NAME: &str = "dev.ghostmikz.Ghostify.desktop";
/// Starts without a window, with just the tray icon.
pub const IN_TRAY: &str = "--in-tray";

pub struct Autostart {
    file: PathBuf,
}
impl Autostart {
    /// `config` is Ghostify's own settings folder, which sits next to the desktop's.
    pub fn new(config: &Path) -> Self {
        Self {
            file: config.with_file_name("autostart").join(FILE_NAME),
        }
    }
    /// Read from the file each time, since the desktop's own settings can change it too.
    pub fn is_on(&self) -> bool {
        std::fs::read_to_string(&self.file).is_ok_and(|entry| {
            !entry
                .lines()
                .any(|line| matches!(line, "Hidden=true" | "X-GNOME-Autostart-enabled=false"))
        })
    }
    pub fn turn_on(&self) -> std::io::Result<()> {
        if let Some(folder) = self.file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let entry = desktop_entry(&std::env::current_exe()?);
        crate::store::write_atomic(&self.file, entry.as_bytes())
    }
    pub fn turn_off(&self) -> std::io::Result<()> {
        match std::fs::remove_file(&self.file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

fn desktop_entry(program: &Path) -> String {
    // Linux adds this to the path when an update replaced the running program.
    let program = program.to_string_lossy();
    let program = program.trim_end_matches(" (deleted)");
    let mut quoted = String::new();
    for letter in program.chars() {
        match letter {
            // Escaped once for the quotes and once for the file.
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '`' | '$' => quoted.extend([r"\\", &letter.to_string()]),
            '%' => quoted.push_str("%%"),
            _ => quoted.push(letter),
        }
    }
    format!(
        "[Desktop Entry]\nType=Application\nName=Ghostify\nExec=\"{quoted}\" {IN_TRAY}\n\
         Icon=dev.ghostmikz.Ghostify\nTerminal=false\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_at_login_can_be_switched_on_and_off() {
        let root = std::env::temp_dir().join(format!("ghostify-login-{}", std::process::id()));
        let autostart = Autostart::new(&root.join("ghostify"));
        assert!(!autostart.is_on());
        autostart.turn_off().unwrap();
        autostart.turn_on().unwrap();
        assert!(autostart.is_on());
        let file = root.join("autostart").join(FILE_NAME);
        let entry = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, format!("{entry}X-GNOME-Autostart-enabled=false\n")).unwrap();
        assert!(!autostart.is_on(), "switched off in the desktop's settings");
        autostart.turn_on().unwrap();
        assert!(autostart.is_on());
        autostart.turn_off().unwrap();
        assert!(!autostart.is_on() && !file.exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_startup_entry_points_at_the_installed_program() {
        let command = |path: &str| {
            desktop_entry(Path::new(path))
                .lines()
                .find_map(|line| Some(line.strip_prefix("Exec=")?.to_owned()))
                .unwrap()
        };
        let plain = r#""/home/me/.local/bin/ghostify" --in-tray"#;
        assert_eq!(command("/home/me/.local/bin/ghostify"), plain);
        assert_eq!(command("/home/me/.local/bin/ghostify (deleted)"), plain);
        assert_eq!(command("/my $5/100%"), r#""/my \\$5/100%%" --in-tray"#);
    }
}
