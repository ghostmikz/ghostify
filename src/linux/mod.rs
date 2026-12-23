//! Linux, through D-Bus, PipeWire and the usual desktop standards.
pub mod autostart;
pub mod color_scheme;
mod folders;
pub mod media_keys;
pub mod recorder;
pub mod sign_in;
pub mod spotify_app;
pub mod tray;

pub use folders::dirs;
pub use media_keys::raise_running_instance;

use anyhow::{Result, bail, ensure};
use std::{io::Read, os::unix::fs::PermissionsExt, path::Path};
use tokio::process::{Child, Command};

pub const PLAYER_URL: &str = "https://soloist-builds.spotifycdn.com/soloist_release_x86_64.tar.gz";
pub const PLAYER_FILE: &str = "soloist";
/// Where the tray icon is, in words.
pub const TRAY_PLACE: &str = "top bar";
pub const WINDOW_CORNER_RADIUS: u8 = 12;
/// Every window gets its turn to draw.
pub const FRONT_WINDOW_DRAWS_FIRST: bool = false;

/// Takes only the player out of Spotify's download and ignores everything else.
pub fn unpack_player(archive: &[u8], max_bytes: u64) -> Result<Vec<u8>> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(archive));
    for entry in archive.entries()?.take(64) {
        let entry = entry?;
        if entry.header().entry_type().is_file()
            && entry
                .path()?
                .file_name()
                .is_some_and(|name| name == PLAYER_FILE)
        {
            ensure!(entry.size() <= max_bytes, "The player is far too big");
            let mut content = Vec::new();
            entry.take(max_bytes).read_to_end(&mut content)?;
            return Ok(content);
        }
    }
    bail!("The player is missing from the download")
}
pub fn make_runnable(program: &Path) -> std::io::Result<()> {
    std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o700))
}
/// Windows opens a console for programs like Soloist unless told otherwise.
pub fn hide_console(_: &mut Command) {}
/// Starts the player so that it stops when Ghostify dies, however that happens.
pub fn spawn_player(command: &mut Command) -> std::io::Result<Child> {
    unsafe {
        command.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    command.spawn()
}
/// Lets the player save its things, unlike killing it.
pub fn ask_to_stop(player: u32) {
    unsafe { libc::kill(player as i32, libc::SIGTERM) };
}

pub fn private_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
}
/// Whether a minimized window can be brought back. On Wayland only the user can do that.
pub fn can_unminimize() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_none_or(|display| display.is_empty())
}
pub fn computer_name() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .unwrap_or_default()
        .trim()
        .to_owned()
}
/// Doesn't wait, because some desktops keep xdg-open running.
pub fn open_in_browser(url: &str) -> std::io::Result<()> {
    let mut child = std::process::Command::new("xdg-open")
        .arg(url)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}
