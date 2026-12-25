//! Plays through Spotify's own app when Soloist doesn't work.
use std::path::PathBuf;

pub fn is_installed() -> bool {
    find_app().is_some()
}

fn find_app() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    [Some("/".into()), home]
        .into_iter()
        .flatten()
        .map(|folder| folder.join("Applications/Spotify.app"))
        .find(|app| app.exists())
}

pub fn open() -> std::io::Result<()> {
    let app = find_app().ok_or_else(|| std::io::Error::other("Spotify's app isn't installed"))?;
    super::unix::open_with("open", &app.to_string_lossy())
}
