//! Windows 10 (version 2004) and later.
pub mod autostart;
pub mod color_scheme;
mod instance;
pub mod media_keys;
pub mod recorder;
pub mod sign_in;
pub mod spotify_app;
pub mod tray;

use crate::store::Dirs;
use anyhow::{Context, Result, ensure};
pub use instance::raise_running_instance;
use std::{
    io::{Cursor, Read},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::process::{Child, Command};
use windows::{
    Win32::{
        Foundation::HANDLE,
        Graphics::{
            Dwm::{
                DWMWA_CLOAK, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWINDOWATTRIBUTE,
                DwmSetWindowAttribute,
            },
            Gdi::WindowFromDC,
            OpenGL::{wglGetCurrentDC, wglGetProcAddress},
        },
        System::{
            Com::CoTaskMemFree,
            Console::{
                AttachConsole, CTRL_C_EVENT, FreeConsole, GenerateConsoleCtrlEvent, GetStdHandle,
                STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleCtrlHandler,
                SetStdHandle,
            },
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject,
            },
            Threading::CREATE_NO_WINDOW,
        },
        UI::{
            Input::{RAWINPUTDEVICE, RIDEV_REMOVE, RegisterRawInputDevices},
            Shell::{FOLDERID_Pictures, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellExecuteW},
            WindowsAndMessaging::{MB_ICONERROR, MB_SETFOREGROUND, MessageBoxW, SW_SHOWNORMAL},
        },
    },
    core::{BOOL, HSTRING, PCWSTR, s, w},
};

pub const PLAYER_URL: &str =
    "https://soloist-builds.spotifycdn.com/soloist_release_windows_x86_64.zip";
pub const PLAYER_FILE: &str = "soloist.exe";
/// Where the tray icon is, in words.
pub const TRAY_PLACE: &str = "corner of the taskbar";
/// Windows 11 rounds every window itself.
pub const WINDOW_CORNER_RADIUS: u8 = 0;
/// Windows can only move a window between two drawings of any of ours.
pub const DRAWING_HOLDS_UP_DRAGGING: bool = true;
/// Windows can paint the see-through parts of a window black.
pub const MINI_PLAYER_FADES: bool = false;
/// Whether the window can be resized by its edges without our help.
pub const WINDOW_RESIZES_ITSELF: bool = false;
/// The key held for shortcuts.
pub const COMMAND_KEY: &str = "Ctrl";
pub const ALT_KEY: &str = "Alt";
pub const DELETE_KEY: &str = "Delete";
/// Whether a window has to be made before there can be a tray icon.
pub const TRAY_NEEDS_A_WINDOW_FIRST: bool = false;

/// Takes only the player out of Spotify's download and ignores everything else.
pub fn unpack_player(archive: &[u8], max_bytes: u64) -> Result<Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(archive))?;
    let mut program = archive
        .by_name(PLAYER_FILE)
        .context("The player is missing from the download")?;
    ensure!(program.size() <= max_bytes, "The player is far too big");
    let mut content = Vec::new();
    program.by_ref().take(max_bytes).read_to_end(&mut content)?;
    Ok(content)
}

pub fn make_runnable(_: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Windows opens a console for programs like Soloist unless told otherwise.
pub fn hide_console(command: &mut Command) {
    command.creation_flags(CREATE_NO_WINDOW.0);
}

/// Starts the player so that it stops when Ghostify dies, however that happens.
pub fn spawn_player(command: &mut Command) -> std::io::Result<Child> {
    hide_console(command);
    // Programs that ignore Ctrl+C hand that down, and then `ask_to_stop` wouldn't work.
    let _ = unsafe { SetConsoleCtrlHandler(None, false) };
    let child = command.spawn()?;
    if let (Some(job), Some(process)) = (player_job(), child.raw_handle())
        && let Err(error) =
            unsafe { AssignProcessToJobObject(HANDLE(job.as_raw_handle()), HANDLE(process)) }
    {
        log::warn!("The player may outlive Ghostify: {error}");
    }
    Ok(child)
}

/// Windows closes this when Ghostify ends, which stops every process in it.
fn player_job() -> Option<&'static OwnedHandle> {
    static JOB: OnceLock<Option<OwnedHandle>> = OnceLock::new();
    JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(None, PCWSTR::null()).ok()?;
        let owned = OwnedHandle::from_raw_handle(job.0);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )
        .ok()?;
        Some(owned)
    })
    .as_ref()
}

/// Lets the player save its things and sign off from Spotify, unlike killing it. Windows has no
/// signals, so this presses Ctrl+C in the player's hidden console.
pub fn ask_to_stop(player: u32) {
    const EVERYONE_THERE: u32 = 0;
    static ARRIVED: AtomicBool = AtomicBool::new(false);
    /// The key press reaches Ghostify as well, and would close it.
    unsafe extern "system" fn ignore(_: u32) -> BOOL {
        ARRIVED.store(true, Ordering::Release);
        true.into()
    }
    ARRIVED.store(false, Ordering::Release);
    unsafe {
        // A program can only have one console, and Ghostify has its own when started from one.
        // Changing it also replaces where input and output go, so put those back.
        let streams = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE]
            .map(|kind| (kind, GetStdHandle(kind)));
        let _ = FreeConsole();
        let asked = AttachConsole(player)
            .and_then(|()| SetConsoleCtrlHandler(Some(ignore), true))
            .and_then(|()| GenerateConsoleCtrlEvent(CTRL_C_EVENT, EVERYONE_THERE));
        // Leaving the console also removes `ignore`, so the key press must have come by first.
        let asked_at = Instant::now();
        while asked.is_ok()
            && !ARRIVED.load(Ordering::Acquire)
            && asked_at.elapsed() < Duration::from_millis(500)
        {
            std::thread::sleep(Duration::from_millis(1));
        }
        let _ = FreeConsole();
        for (kind, handle) in streams {
            if let Ok(handle) = handle {
                let _ = SetStdHandle(kind, handle);
            }
        }
        if let Err(error) = asked {
            log::debug!("Can't ask the player to stop: {error}");
        }
    }
}

/// The user's own folders are already closed to other people.
pub fn private_dir(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)
}

pub fn dirs() -> Result<Dirs> {
    let folder = |name: &str| {
        std::env::var_os(name)
            .map(|path| PathBuf::from(path).join("Ghostify"))
            .with_context(|| format!("{name} is not set"))
    };
    let local = folder("LOCALAPPDATA")?;
    Ok(Dirs {
        config: folder("APPDATA")?,
        state: local.join("State"),
        cache: local.join("Cache"),
    })
}

/// Windows knows where it is, because OneDrive likes to move it.
pub fn pictures_dir() -> Result<PathBuf> {
    // SAFETY: Windows hands over a text of its own, which is copied before it is freed.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None)?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.as_ptr().cast()));
        Ok(PathBuf::from(text?))
    }
}

/// Waits while there is no window.
pub fn rest(time: Duration) {
    std::thread::sleep(time);
}

/// Sets whether drawings of the current window wait until the screen can show them. Windows can't
/// move or resize the window meanwhile.
pub fn wait_for_screen(waits: bool) {
    type AnyFunction = unsafe extern "system" fn() -> isize;
    type SwapInterval = unsafe extern "system" fn(i32) -> BOOL;
    let Some(function) = (unsafe { wglGetProcAddress(s!("wglSwapIntervalEXT")) }) else {
        return;
    };
    let set_swap_interval = unsafe { std::mem::transmute::<AnyFunction, SwapInterval>(function) };
    let _ = unsafe { set_swap_interval(i32::from(waits)) };
}

/// Windows would play its own animation, with an empty window, when the current one opens or closes.
pub fn skip_window_animations() {
    set_window_option(DWMWA_TRANSITIONS_FORCEDISABLED, true);
}

/// The current window stays open and keeps drawing, but can't be seen.
pub fn keep_off_screen(off: bool) {
    set_window_option(DWMWA_CLOAK, off);
}

fn set_window_option(option: DWMWINDOWATTRIBUTE, on: bool) {
    let window = unsafe { WindowFromDC(wglGetCurrentDC()) };
    let on = BOOL::from(on);
    let result = unsafe {
        DwmSetWindowAttribute(
            window,
            option,
            (&raw const on).cast(),
            size_of::<BOOL>() as u32,
        )
    };
    if let Err(error) = result {
        log::warn!("The mini player may flash when it opens or closes: {error}");
    }
}

/// The window library asks Windows for every movement of the mouse, and draws a frame for each one
/// while a window is dragged. The pointer's position comes separately.
pub fn ignore_raw_mouse_movement() {
    const GENERIC_DESKTOP: u16 = 1;
    const MOUSE: u16 = 2;
    let mouse = RAWINPUTDEVICE {
        usUsagePage: GENERIC_DESKTOP,
        usUsage: MOUSE,
        dwFlags: RIDEV_REMOVE,
        ..Default::default()
    };
    let size = size_of::<RAWINPUTDEVICE>() as u32;
    if let Err(error) = unsafe { RegisterRawInputDevices(&[mouse], size) } {
        log::warn!("Dragging a window may be slow: {error}");
    }
}

/// Whether a minimized window can be brought back.
pub fn can_unminimize() -> bool {
    true
}

pub fn computer_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_default()
}

/// Tells the user why there is no window.
pub fn show_error(text: &str) {
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            w!("Ghostify"),
            MB_ICONERROR | MB_SETFOREGROUND,
        )
    };
}

pub fn open_in_browser(url: &str) -> std::io::Result<()> {
    let nothing = PCWSTR::null();
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(url),
            nothing,
            nothing,
            SW_SHOWNORMAL,
        )
    };
    // The answer is a number above 32 when it worked.
    if result.0 as usize > 32 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_stopped_player_gets_the_time_to_finish() {
        // More than once, because Ghostify must survive it every time.
        for _ in 0..5 {
            let mut command = Command::new("waitfor");
            command
                .args(["/T", "30", "NothingAtAll"])
                .stdin(std::process::Stdio::null());
            let mut child = spawn_player(&mut command).unwrap();
            tokio::time::sleep(Duration::from_millis(500)).await;
            assert!(child.try_wait().unwrap().is_none());
            ask_to_stop(child.id().unwrap());
            let ended = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
            assert!(ended.is_ok(), "it never heard about it");
        }
    }
}
