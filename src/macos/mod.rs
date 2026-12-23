//! macOS, through AppKit, Core Audio and the Keychain.
pub mod autostart;
pub mod color_scheme;
mod instance;
mod main_thread;
pub mod media_keys;
pub mod recorder;
pub mod sign_in;
pub mod spotify_app;
pub mod tray;

pub use super::unix::{
    PLAYER_FILE, ask_to_stop, hide_console, make_runnable, private_dir, unpack_player,
};
pub use instance::raise_running_instance;
pub use main_thread::rest;

use super::unix;
use crate::store::Dirs;
use anyhow::Context;
use std::{
    path::PathBuf,
    process::Stdio,
    sync::{Mutex, PoisonError},
};
use tokio::process::{Child, Command};

/// Spotify makes it only for Macs with an Apple chip.
pub const PLAYER_URL: &str =
    "https://soloist-builds.spotifycdn.com/soloist_release_osx_arm64.tar.gz";
/// Where the tray icon is, in words.
pub const TRAY_PLACE: &str = "menu bar";
pub const WINDOW_CORNER_RADIUS: u8 = 12;
/// Every window gets its turn to draw.
pub const FRONT_WINDOW_DRAWS_FIRST: bool = false;
/// Whether the window can be resized by its edges without our help.
pub const WINDOW_RESIZES_ITSELF: bool = true;
/// The key held for shortcuts.
pub const COMMAND_KEY: &str = "Cmd";
/// Whether a window has to be made before there can be a tray icon. The window library insists on
/// starting the app itself.
pub const TRAY_NEEDS_A_WINDOW_FIRST: bool = true;

/// Starts the player so that it stops when Ghostify dies, however that happens.
pub fn spawn_player(command: &mut Command) -> std::io::Result<Child> {
    let child = command.spawn()?;
    if let Some(player) = child.id()
        && let Err(error) = guard(player)
    {
        log::warn!("The player may outlive Ghostify: {error}");
    }
    Ok(child)
}
/// macOS doesn't tell programs that their parent died, so a tiny script waits for it: its input ends
/// when Ghostify does.
fn guard(player: u32) -> std::io::Result<()> {
    const SCRIPT: &str = "read _; ps -o comm= -p $0 | grep -q \"$1\" && kill $0";
    static GUARD: Mutex<Option<std::process::Child>> = Mutex::new(None);
    let guard = std::process::Command::new("/bin/sh")
        .args(["-c", SCRIPT, &player.to_string(), PLAYER_FILE])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let before = GUARD
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .replace(guard);
    if let Some(mut before) = before {
        before.kill()?;
        before.wait()?;
    }
    Ok(())
}

pub fn dirs() -> anyhow::Result<Dirs> {
    let library =
        PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?).join("Library");
    let config = library.join("Application Support/Ghostify");
    Ok(Dirs {
        state: config.join("State"),
        config,
        cache: library.join("Caches/Ghostify"),
    })
}
pub fn computer_name() -> String {
    let mut name = [0u8; 256];
    unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len() - 1) };
    let name = String::from_utf8_lossy(&name);
    name.trim_end_matches('\0')
        .trim_end_matches(".local")
        .to_owned()
}
pub fn open_in_browser(url: &str) -> std::io::Result<()> {
    unix::open_with("open", url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_player_stops_when_ghostify_is_gone() {
        let root = std::env::temp_dir().join(format!("ghostify-guard-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let pretend = root.join(PLAYER_FILE);
        std::fs::copy("/bin/sleep", &pretend).unwrap();
        let start = || std::process::Command::new(&pretend).arg("30").spawn();
        let (mut old, mut player) = (start().unwrap(), start().unwrap());
        guard(old.id()).unwrap();
        // The second one also lets go of the first player.
        guard(player.id()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(old.try_wait().unwrap().is_none());
        assert!(player.try_wait().unwrap().is_none());
        // What happens to the script's input when Ghostify dies.
        let mut script = std::process::Command::new("/bin/sh")
            .args([
                "-c",
                "read _; ps -o comm= -p $0 | grep -q \"$1\" && kill $0",
            ])
            .args([&player.id().to_string(), PLAYER_FILE])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        drop(script.stdin.take());
        script.wait().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(player.try_wait().unwrap().is_some());
        old.kill().unwrap();
        old.wait().unwrap();
        std::fs::remove_dir_all(&root).unwrap();
    }
}
