//! Settings files and the keyring. Files are replaced atomically, so a crash can't leave half a
//! file.
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    io::Write,
    path::{Path, PathBuf},
};

/// What the app was called before, which its saved data and sign-in may still be filed under.
const OLD_NAME: &str = "ghostly-desktop";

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
        };
        let parents = Self {
            config: at("XDG_CONFIG_HOME", ".config"),
            state: at("XDG_STATE_HOME", ".local/state"),
            cache: at("XDG_CACHE_HOME", ".cache"),
        };
        let dirs = parents.join("ghostify");
        dirs.adopt(&parents.join(OLD_NAME))?;
        for dir in [&dirs.config, &dirs.state, &dirs.cache] {
            private_dir(dir)?;
        }
        Ok(dirs)
    }
    fn join(&self, name: &str) -> Self {
        Self {
            config: self.config.join(name),
            state: self.state.join(name),
            cache: self.cache.join(name),
        }
    }
    /// Takes over what the app saved under its old name.
    fn adopt(&self, old: &Self) -> anyhow::Result<()> {
        if self.state.exists() || !old.state.exists() {
            return Ok(());
        }
        let Some(_lock) = old.lock_instance() else {
            anyhow::bail!("Ghostly, the old version, is still running. Quit it first.");
        };
        // The state folder goes last, so an interrupted move is picked up again next time.
        for (from, to) in [
            (&old.config, &self.config),
            (&old.cache, &self.cache),
            (&old.state, &self.state),
        ] {
            if from.exists() && !to.exists() {
                std::fs::rename(from, to)?;
            }
        }
        Ok(())
    }
    /// Two instances would fight over one player.
    pub fn lock_instance(&self) -> Option<std::fs::File> {
        use std::os::fd::AsRawFd;
        let file = std::fs::File::create(self.state.join("running.lock")).ok()?;
        (unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0)
            .then_some(file)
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WaxColor {
    #[default]
    Black,
    Cover,
}
impl WaxColor {
    pub const ALL: [Self; 2] = [Self::Black, Self::Cover];
    pub fn name(self) -> &'static str {
        match self {
            Self::Black => "Black",
            Self::Cover => "From the cover",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Finish {
    #[default]
    Plain,
    Translucent,
    Smoked,
    Marbled,
    Swirl,
    Galaxy,
    Splatter,
    Split,
    ColorInColor,
    Shimmer,
    Metallic,
    Glitter,
    Picture,
    Pinwheel,
    ThreeColors,
    Gold,
}
impl Finish {
    pub const ALL: [Self; 16] = [
        Self::Plain,
        Self::Translucent,
        Self::Smoked,
        Self::Marbled,
        Self::Swirl,
        Self::Galaxy,
        Self::Splatter,
        Self::Split,
        Self::ColorInColor,
        Self::Shimmer,
        Self::Metallic,
        Self::Glitter,
        Self::Picture,
        Self::Pinwheel,
        Self::ThreeColors,
        Self::Gold,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Plain => "Plain",
            Self::Translucent => "Translucent",
            Self::Smoked => "Smoked",
            Self::Marbled => "Marbled",
            Self::Swirl => "Swirl",
            Self::Galaxy => "Galaxy",
            Self::Splatter => "Splatter",
            Self::Split => "Split",
            Self::ColorInColor => "Colour in colour",
            Self::Shimmer => "Shimmer",
            Self::Metallic => "Metallic",
            Self::Glitter => "Glitter",
            Self::Picture => "Picture disc",
            Self::Pinwheel => "Pinwheel",
            Self::ThreeColors => "Three colours",
            Self::Gold => "Gold record",
        }
    }
    /// Gold is always gold, and a picture disc is covered by the picture.
    pub fn is_tintable(self) -> bool {
        !matches!(self, Self::Gold | Self::Picture)
    }
    /// Metal catches the light from one side, so its shine stays still while the record turns.
    pub fn is_turning(self) -> bool {
        !matches!(self, Self::Metallic | Self::Gold)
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
    pub wax_color: WaxColor,
    pub finish: Finish,
    /// Keep playing in the tray when the window is closed.
    pub tray: bool,
    pub theme: Theme,
    pub sizes: Sizes,
    /// Newest first.
    pub recent_searches: Vec<String>,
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
            wax_color: WaxColor::Black,
            finish: Finish::Plain,
            tray: true,
            theme: Theme::System,
            sizes: Sizes::default(),
            recent_searches: vec![],
        }
    }
}

const ATTRIBUTES: [(&str, &str); 2] = sign_in_attributes("ghostify");

const fn sign_in_attributes(app: &str) -> [(&str, &str); 2] {
    [("app", app), ("kind", "spotify-refresh-token")]
}

pub async fn read_token() -> anyhow::Result<Option<String>> {
    if let Some(token) = find_token(&ATTRIBUTES).await? {
        return Ok(Some(token));
    }
    let old_attributes = sign_in_attributes(OLD_NAME);
    let Some(token) = find_token(&old_attributes).await? else {
        return Ok(None);
    };
    save_token(&token).await?;
    oo7::Keyring::new().await?.delete(&old_attributes).await?;
    Ok(Some(token))
}
async fn find_token(attributes: &[(&str, &str); 2]) -> anyhow::Result<Option<String>> {
    let keyring = oo7::Keyring::new().await?;
    keyring.unlock().await?;
    let Some(item) = keyring.search_items(attributes).await?.into_iter().next() else {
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
        .create_item("Ghostify: Spotify sign-in", &ATTRIBUTES, token, true)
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
    fn data_saved_under_the_old_name_is_taken_over_once() {
        let root = std::env::temp_dir().join(format!("ghostify-adopt-{}", std::process::id()));
        let parents = Dirs {
            config: root.join("config"),
            state: root.join("state"),
            cache: root.join("cache"),
        };
        let (old, new) = (parents.join(OLD_NAME), parents.join("ghostify"));
        new.adopt(&old).unwrap();
        assert!(!new.state.exists());
        for dir in [&old.config, &old.state, &old.cache] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("file"), "kept").unwrap();
        }

        let running = old.lock_instance().unwrap();
        assert!(new.adopt(&old).is_err());
        assert!(old.config.join("file").exists() && !new.config.exists());
        drop(running);

        new.adopt(&old).unwrap();
        for (old, new) in [
            (&old.config, &new.config),
            (&old.state, &new.state),
            (&old.cache, &new.cache),
        ] {
            assert_eq!(std::fs::read_to_string(new.join("file")).unwrap(), "kept");
            assert!(!old.exists());
        }
        std::fs::create_dir_all(&old.state).unwrap();
        new.adopt(&old).unwrap();
        assert!(new.state.join("file").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
    #[tokio::test]
    #[ignore = "needs a throwaway keyring on a bus of its own"]
    async fn a_sign_in_saved_under_the_old_name_still_works() {
        assert_eq!(read_token().await.unwrap(), None);
        let old_attributes = sign_in_attributes(OLD_NAME);
        let keyring = oo7::Keyring::new().await.unwrap();
        keyring.unlock().await.unwrap();
        keyring
            .create_item("old", &old_attributes, "pretend", true)
            .await
            .unwrap();
        for _ in 0..2 {
            assert_eq!(read_token().await.unwrap().as_deref(), Some("pretend"));
            assert_eq!(find_token(&old_attributes).await.unwrap(), None);
        }
        delete_token().await.unwrap();
        assert_eq!(read_token().await.unwrap(), None);
    }
    #[test]
    fn settings_survive_a_round_trip_and_damage_is_set_aside() {
        let dir = std::env::temp_dir().join(format!("ghostify-store-{}", std::process::id()));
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
