//! What Linux and macOS have in common.
use anyhow::{Result, bail, ensure};
use std::{io::Read, os::unix::fs::PermissionsExt, path::Path};
use tokio::process::Command;

pub const PLAYER_FILE: &str = "soloist";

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

/// Lets the player save its things, unlike killing it.
pub fn ask_to_stop(player: u32) {
    unsafe { libc::kill(player as i32, libc::SIGTERM) };
}

pub fn private_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
}

/// Doesn't wait, because some desktops keep the opener running.
pub fn open_with(opener: &str, url: &str) -> std::io::Result<()> {
    let mut child = std::process::Command::new(opener)
        .arg(url)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}
