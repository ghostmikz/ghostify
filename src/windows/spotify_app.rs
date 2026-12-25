//! Plays through Spotify's own app when Soloist doesn't work.
use std::path::PathBuf;

pub fn is_installed() -> bool {
    find_program().is_some()
}

/// The normal installer and the Microsoft Store put it in different places.
fn find_program() -> Option<PathBuf> {
    [
        ("APPDATA", r"Spotify\Spotify.exe"),
        ("LOCALAPPDATA", r"Microsoft\WindowsApps\Spotify.exe"),
    ]
    .into_iter()
    .filter_map(|(folder, program)| Some(PathBuf::from(std::env::var_os(folder)?).join(program)))
    // The Store's file is a link that `exists` can't follow.
    .find(|path| path.symlink_metadata().is_ok())
}

pub fn open() -> std::io::Result<()> {
    let program =
        find_program().ok_or_else(|| std::io::Error::other("Spotify's app isn't installed"))?;
    std::process::Command::new(program).spawn().map(drop)
}
