//! Linux, through D-Bus, PipeWire and the usual desktop standards.
pub mod autostart;
pub mod color_scheme;
mod folders;
pub mod media_keys;
mod notification;
pub mod recorder;
pub mod sign_in;
pub mod spotify_app;
pub mod tray;

use super::unix;
pub use super::unix::{
    PLAYER_FILE, ask_to_stop, hide_console, make_runnable, private_dir, unpack_player,
};
pub use folders::{dirs, pictures_dir};
pub use media_keys::raise_running_instance;
pub use notification::show_error;
use tokio::process::{Child, Command};

pub const PLAYER_URL: &str = "https://soloist-builds.spotifycdn.com/soloist_release_x86_64.tar.gz";
/// Where the tray icon is, in words.
pub const TRAY_PLACE: &str = "top bar";
pub const WINDOW_CORNER_RADIUS: u8 = 12;
/// The desktop moves windows by itself.
pub const DRAWING_HOLDS_UP_DRAGGING: bool = false;
pub const MINI_PLAYER_FADES: bool = true;
/// Whether the window can be resized by its edges without our help.
pub const WINDOW_RESIZES_ITSELF: bool = false;
/// The key held for shortcuts.
pub const COMMAND_KEY: &str = "Ctrl";
pub const ALT_KEY: &str = "Alt";
pub const DELETE_KEY: &str = "Delete";
/// Whether a window has to be made before there can be a tray icon.
pub const TRAY_NEEDS_A_WINDOW_FIRST: bool = false;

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

/// The desktop does that by itself.
pub fn share_turns_to_draw(_: &mut eframe::NativeOptions) {}

pub fn skip_window_animations() {}

pub fn keep_off_screen(_: bool) {}

pub fn ignore_raw_mouse_movement() {}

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

pub fn open_in_browser(url: &str) -> std::io::Result<()> {
    unix::open_with("xdg-open", url)
}

/// Waits while there is no window.
pub fn rest(time: std::time::Duration) {
    std::thread::sleep(time);
}
