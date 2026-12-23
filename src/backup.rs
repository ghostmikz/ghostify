//! Plays through Spotify's own app when Soloist doesn't work.
use std::{path::Path, process::Stdio};

pub fn spotify_command() -> Option<Vec<String>> {
    let home = std::env::var("HOME").unwrap_or_default();
    if let Some(found) = [
        "/usr/bin/spotify",
        "/usr/local/bin/spotify",
        "/snap/bin/spotify",
    ]
    .into_iter()
    .find(|p| Path::new(p).exists())
    {
        return Some(vec![found.into()]);
    }
    [
        format!("{home}/.local/share/flatpak/app/com.spotify.Client"),
        "/var/lib/flatpak/app/com.spotify.Client".into(),
    ]
    .iter()
    .any(|p| Path::new(p).exists())
    .then(|| {
        ["flatpak", "run", "com.spotify.Client"]
            .map(str::to_owned)
            .to_vec()
    })
}
pub fn open_spotify() -> std::io::Result<()> {
    let command =
        spotify_command().ok_or_else(|| std::io::Error::other("Spotify's app isn't installed"))?;
    // A separate process group keeps it running when Ghostify closes.
    use std::os::unix::process::CommandExt;
    let mut child = std::process::Command::new(&command[0])
        .args(&command[1..])
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}
/// The name Spotify's app uses for this computer in device lists.
pub fn this_computer() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .unwrap_or_default()
        .trim()
        .to_owned()
}
