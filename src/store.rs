//! Settings files and the keyring. Files are replaced atomically, so a crash can't leave half a
//! file.
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct Dirs {
    pub config: PathBuf,
    pub state: PathBuf,
    pub cache: PathBuf,
}
impl Dirs {
    pub fn new() -> anyhow::Result<Self> {
        let home = PathBuf::from(
            std::env::var_os("HOME").ok_or_else(|| anyhow::anyhow!("HOME is not set"))?,
        );
        let at = |var: &str, fallback: &str| {
            std::env::var_os(var)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(fallback))
                .join("ghostly-desktop")
        };
        let dirs = Self {
            config: at("XDG_CONFIG_HOME", ".config"),
            state: at("XDG_STATE_HOME", ".local/state"),
            cache: at("XDG_CACHE_HOME", ".cache"),
        };
        for dir in [&dirs.config, &dirs.state, &dirs.cache] {
            private_dir(dir)?;
        }
        Ok(dirs)
    }
}

pub fn private_dir(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let staged = path.with_extension(format!(
        "tmp{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let mut file = std::fs::File::create(&staged)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&staged, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    result
}
pub fn save_json<T: Serialize>(path: &Path, value: &T) {
    if let Err(error) = serde_json::to_vec_pretty(value)
        .map_err(std::io::Error::from)
        .and_then(|b| write_atomic(path, &b))
    {
        log::warn!("Couldn't save {}: {error}", path.display());
    }
}
/// Sets an unreadable file aside instead of overwriting it.
pub fn load_json<T: DeserializeOwned + Default>(path: &Path) -> T {
    let Ok(bytes) = std::fs::read(path) else {
        return T::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_else(|error| {
        log::warn!("{} is damaged ({error}); starting fresh", path.display());
        let _ = std::fs::rename(path, path.with_extension("damaged"));
        T::default()
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Visualizer {
    Off,
    #[default]
    Bars,
    Wave,
    Glow,
}
impl Visualizer {
    pub const ALL: [Self; 4] = [Self::Bars, Self::Wave, Self::Glow, Self::Off];
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Bars => "Bars",
            Self::Wave => "Wave",
            Self::Glow => "Glow",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Look {
    #[default]
    Cover,
    Vinyl,
    Poster,
}
impl Look {
    pub const ALL: [Self; 3] = [Self::Cover, Self::Vinyl, Self::Poster];
    pub fn name(self) -> &'static str {
        match self {
            Self::Cover => "Cover",
            Self::Vinyl => "Vinyl",
            Self::Poster => "Poster",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}
impl Theme {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];
    pub fn name(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sizes {
    pub main: [f32; 2],
    pub maximized: bool,
    pub mini: [f32; 2],
}
impl Default for Sizes {
    fn default() -> Self {
        Self {
            main: [1240.0, 800.0],
            maximized: false,
            mini: [340.0, 452.0],
        }
    }
}
impl Sizes {
    pub const MIN_MAIN: [f32; 2] = [780.0, 560.0];
    pub const MIN_MINI: [f32; 2] = [140.0, 72.0];
    /// Replaces impossible sizes with the defaults.
    pub fn sanitized(self) -> Self {
        let fit = |size: [f32; 2], least: [f32; 2], normal: [f32; 2]| {
            if size.iter().all(|v| v.is_finite() && *v < 10_000.0) {
                [size[0].max(least[0]), size[1].max(least[1])]
            } else {
                normal
            }
        };
        let normal = Self::default();
        Self {
            main: fit(self.main, Self::MIN_MAIN, normal.main),
            mini: fit(self.mini, Self::MIN_MINI, normal.mini),
            ..self
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub client_id: String,
    pub volume: u8,
    pub visualizer: Visualizer,
    /// 0 (sharp) to 24, the same scale as Ghostly for Android.
    pub visualizer_blur: u8,
    /// Spotify's quality level from 2 (normal) to 5 (lossless). `None` uses its default.
    pub quality: Option<u8>,
    pub normalize: bool,
    pub keep_playing: bool,
    /// Compensates for Bluetooth speakers with a delay.
    pub lyrics_offset_ms: i64,
    pub player_key_saved: bool,
    pub look: Look,
    /// Keep playing in the tray when the window is closed.
    pub tray: bool,
    pub theme: Theme,
    pub sizes: Sizes,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            client_id: String::new(),
            volume: 50,
            visualizer: Visualizer::Bars,
            visualizer_blur: 4,
            quality: None,
            normalize: true,
            keep_playing: true,
            lyrics_offset_ms: 0,
            player_key_saved: false,
            look: Look::Cover,
            tray: true,
            theme: Theme::System,
            sizes: Sizes::default(),
        }
    }
}

const ATTRIBUTES: [(&str, &str); 2] = [
    ("app", "ghostly-desktop"),
    ("kind", "spotify-refresh-token"),
];

pub async fn read_token() -> anyhow::Result<Option<String>> {
    let keyring = oo7::Keyring::new().await?;
    keyring.unlock().await?;
    let Some(item) = keyring.search_items(&ATTRIBUTES).await?.into_iter().next() else {
        return Ok(None);
    };
    Ok(Some(String::from_utf8(
        item.secret().await?.as_bytes().to_vec(),
    )?))
}
pub async fn save_token(token: &str) -> anyhow::Result<()> {
    let keyring = oo7::Keyring::new().await?;
    keyring.unlock().await?;
    keyring
        .create_item("Ghostly: Spotify sign-in", &ATTRIBUTES, token, true)
        .await?;
    Ok(())
}
pub async fn delete_token() -> anyhow::Result<()> {
    oo7::Keyring::new().await?.delete(&ATTRIBUTES).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn odd_window_sizes_are_put_right() {
        let sizes = Sizes {
            main: [10.0, 900.0],
            maximized: true,
            mini: [f32::MAX, 3.0],
        }
        .sanitized();
        assert_eq!(
            sizes,
            Sizes {
                main: [780.0, 900.0],
                maximized: true,
                mini: [340.0, 452.0]
            }
        );
        assert_eq!(Sizes::default().sanitized(), Sizes::default());
    }
    #[test]
    fn settings_survive_a_round_trip_and_damage_is_set_aside() {
        let dir = std::env::temp_dir().join(format!("ghostly-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        let settings = Settings {
            volume: 7,
            ..Default::default()
        };
        save_json(&path, &settings);
        assert_eq!(load_json::<Settings>(&path), settings);
        std::fs::write(&path, r#"{"volume": 9, "from_the_future": 1}"#).unwrap();
        assert_eq!(load_json::<Settings>(&path).volume, 9);
        std::fs::write(&path, "{half").unwrap();
        assert_eq!(load_json::<Settings>(&path), Settings::default());
        assert!(path.with_extension("damaged").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
