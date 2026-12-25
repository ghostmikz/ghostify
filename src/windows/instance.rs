//! Lets a second start of Ghostify bring up the window of the first.
use crate::{core::News, platform::Remote};
use windows::{
    Win32::{
        Foundation::WAIT_OBJECT_0,
        System::Threading::{
            CreateEventW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForSingleObject,
        },
        UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow},
    },
    core::{Owned, PCWSTR, w},
};

const RAISE: PCWSTR = w!("Local\\dev.ghostmikz.Ghostify.raise");

pub fn raise_running_instance() -> anyhow::Result<()> {
    unsafe {
        // Only the program the user just started may put a window in front.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let event = Owned::new(OpenEventW(EVENT_MODIFY_STATE, false, RAISE)?);
        SetEvent(*event)?;
    }
    Ok(())
}

pub fn listen(remote: Remote) {
    std::thread::spawn(move || unsafe {
        let event = match CreateEventW(None, false, false, RAISE) {
            Ok(event) => Owned::new(event),
            Err(error) => return log::warn!("Can't hear a second start: {error}"),
        };
        while WaitForSingleObject(*event, INFINITE) == WAIT_OBJECT_0 {
            remote.send_news(News::Raise);
        }
    });
}
