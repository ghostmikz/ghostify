//! Settings files. They are replaced atomically, so a crash can't leave half a
//! file.
use crate::platform::{self, private_dir};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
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
        let dirs = platform::dirs()?;
        for dir in [&dirs.config, &dirs.state, &dirs.cache] {
            private_dir(dir)?;
        }
        Ok(dirs)
    }

    /// Two instances would fight over one player.
    pub fn lock_instance(&self) -> Option<std::fs::File> {
        let file = std::fs::File::create(self.state.join("running.lock")).ok()?;
        file.try_lock().is_ok().then_some(file)
    }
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
    pub const MIN_MAIN: [f32; 2] = [560.0, 560.0];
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
    /// Added to that for songs whose lyrics have the wrong times, by the song's URI.
    pub song_lyrics_offsets_ms: BTreeMap<String, i64>,
    /// The player shows how much of the song is left instead of its length.
    pub shows_time_left: bool,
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
    pub look_for_updates: bool,
    /// The user doesn't want to hear about this one again.
    pub skipped_update: String,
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
            song_lyrics_offsets_ms: BTreeMap::new(),
            shows_time_left: false,
            player_key_saved: false,
            look: Look::Cover,
            wax_color: WaxColor::Black,
            finish: Finish::Plain,
            tray: true,
            theme: Theme::System,
            sizes: Sizes::default(),
            recent_searches: vec![],
            look_for_updates: true,
            skipped_update: String::new(),
        }
    }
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
                main: [Sizes::MIN_MAIN[0], 900.0],
                maximized: true,
                mini: [340.0, 452.0]
            }
        );
        assert_eq!(Sizes::default().sanitized(), Sizes::default());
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
