//! Gives every window one turn to draw for each picture its screen shows.
//!
//! Windows always lets the topmost window draw first. That is the mini player, so while something
//! moved in it, the big window hardly got to draw at all.
use crate::lock::lock;
use std::{
    cell::RefCell,
    collections::HashMap,
    ffi::c_void,
    sync::{Arc, LazyLock, Mutex, mpsc},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    Graphics::{
        Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput},
        Gdi::{
            HMONITOR, MONITOR_DEFAULTTONEAREST, MonitorFromWindow, RDW_INTERNALPAINT, RedrawWindow,
            ValidateRect,
        },
    },
    System::Threading::GetCurrentThreadId,
    UI::WindowsAndMessaging::{
        CallNextHookEx, GWL_EXSTYLE, GetWindowLongPtrW, HC_ACTION, IsWindow, MSG, PM_REMOVE,
        SetWindowsHookExW, WH_GETMESSAGE, WM_NULL, WM_PAINT, WS_EX_TOOLWINDOW,
    },
};

/// A screen that is switched off says at once that it shows a new picture.
const SHORTEST_PICTURE: Duration = Duration::from_millis(1);
const PICTURE_WITHOUT_SCREEN: Duration = Duration::from_micros(1_000_000 / 60);

thread_local! {
    static TURNS: RefCell<Turns> = RefCell::default();
}

#[derive(Default, PartialEq)]
enum Turn {
    #[default]
    Free,
    Used,
    /// The window already wants its next turn.
    Awaited,
}

struct Place {
    turn: Arc<Mutex<Turn>>,
    used: mpsc::Sender<()>,
}

impl Place {
    /// Waits on a thread of its own, because the other windows draw meanwhile.
    fn new(window: isize) -> Self {
        let turn = Arc::new(Mutex::new(Turn::Free));
        let (used, uses) = mpsc::channel();
        let shared = turn.clone();
        std::thread::spawn(move || {
            let window = HWND(window as *mut c_void);
            let mut screen = Screen::default();
            for () in uses {
                screen.wait_for_next_picture(window);
                if std::mem::take(&mut *lock(&shared)) == Turn::Awaited {
                    let _ = unsafe { RedrawWindow(Some(window), None, None, RDW_INTERNALPAINT) };
                }
            }
        });
        Self { turn, used }
    }
}

#[derive(Default)]
struct Turns(HashMap<isize, Place>);

impl Turns {
    /// Returns whether the window has to wait for its next turn instead of getting this message.
    fn hold_back(&mut self, message: &MSG) -> bool {
        if message.message != WM_PAINT || is_helper(message.hwnd) {
            return false;
        }
        let window = message.hwnd.0 as isize;
        if !self.0.contains_key(&window) {
            self.0.retain(|other, _| is_open(*other));
        }
        let place = self.0.entry(window).or_insert_with(|| Place::new(window));
        let mut turn = lock(&place.turn);
        if *turn == Turn::Free {
            if place.used.send(()).is_ok() {
                *turn = Turn::Used;
            }
            return false;
        }
        *turn = Turn::Awaited;
        // Windows would send the same message again right away.
        let _ = unsafe { ValidateRect(Some(message.hwnd), None) };
        true
    }
}

#[derive(Default)]
struct Screen {
    monitor: HMONITOR,
    /// `None` when Windows can't tell when it shows a picture, as over a remote connection.
    output: Option<IDXGIOutput>,
}

impl Screen {
    fn wait_for_next_picture(&mut self, window: HWND) {
        let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
        if monitor != self.monitor {
            let output = find_output(monitor);
            *self = Self { monitor, output };
        }
        // The first wait is also short when the next picture was almost due.
        for _ in 0..2 {
            let asked_at = Instant::now();
            let output = self.output.as_ref();
            let has_waited = output.is_some_and(|o| unsafe { o.WaitForVBlank() }.is_ok());
            if has_waited && asked_at.elapsed() > SHORTEST_PICTURE {
                return;
            }
        }
        std::thread::sleep(PICTURE_WITHOUT_SCREEN);
    }
}

pub fn share_turns_to_draw(options: &mut eframe::NativeOptions) {
    static WATCHES: LazyLock<bool> = LazyLock::new(|| {
        watch_messages()
            .inspect_err(|error| log::warn!("The windows can't take turns to draw: {error}"))
            .is_ok()
    });
    // The graphics driver keeps the processor busy while it waits for the screen, and holds up the
    // other window as well.
    options.glow_options.vsync = !*WATCHES;
}

/// Sees all messages of this thread. The window library sees none while a window is dragged, because
/// Windows handles them in a loop of its own then.
fn watch_messages() -> windows::core::Result<()> {
    let thread = unsafe { GetCurrentThreadId() };
    unsafe { SetWindowsHookExW(WH_GETMESSAGE, Some(check_message), None, thread) }?;
    Ok(())
}

unsafe extern "system" fn check_message(code: i32, removal: WPARAM, message: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && removal.0 as u32 & PM_REMOVE.0 != 0 {
        // SAFETY: Windows passes the message it is about to hand out.
        let message = unsafe { &mut *(message.0 as *mut MSG) };
        if TURNS.with_borrow_mut(|turns| turns.hold_back(message)) {
            message.message = WM_NULL;
        }
    }
    unsafe { CallNextHookEx(None, code, removal, message) }
}

/// The libraries keep invisible windows for messages.
fn is_helper(window: HWND) -> bool {
    let style = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) };
    style as u32 & WS_EX_TOOLWINDOW.0 != 0
}

fn is_open(window: isize) -> bool {
    unsafe { IsWindow(Some(HWND(window as *mut c_void))) }.as_bool()
}

fn find_output(monitor: HMONITOR) -> Option<IDXGIOutput> {
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    (0..)
        .map_while(|i| unsafe { factory.EnumAdapters(i) }.ok())
        .flat_map(|card| (0..).map_while(move |i| unsafe { card.EnumOutputs(i) }.ok()))
        .find(|output| unsafe { output.GetDesc() }.is_ok_and(|about| about.Monitor == monitor))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::{
        Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, WINDOW_EX_STYLE,
            WS_EX_NOACTIVATE, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
        },
        core::w,
    };

    /// A tiny window outside every screen.
    fn open_window(place: WINDOW_EX_STYLE) -> HWND {
        let style = WS_POPUP | WS_VISIBLE;
        let (class, name) = (w!("Static"), w!("Ghostify test"));
        let nobody = (None, None, None, None);
        unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | place,
                class,
                name,
                style,
                -30_000,
                -30_000,
                1,
                1,
                nobody.0,
                nobody.1,
                nobody.2,
                nobody.3,
            )
        }
        .unwrap()
    }

    #[test]
    fn a_window_on_top_that_always_moves_leaves_turns_for_the_one_below() {
        const LASTS: Duration = Duration::from_millis(600);
        let windows = [open_window(WS_EX_TOPMOST), open_window(Default::default())];
        let ask = |window| {
            let _ = unsafe { RedrawWindow(Some(window), None, None, RDW_INTERNALPAINT) };
        };
        windows.into_iter().for_each(ask);
        watch_messages().unwrap();
        let mut drawn = [0_u32; 2];
        let started_at = Instant::now();
        while started_at.elapsed() < LASTS {
            let mut message = MSG::default();
            let _ = unsafe { GetMessageW(&mut message, None, 0, 0) };
            unsafe { DispatchMessageW(&message) };
            if let Some(i) = windows.iter().position(|w| *w == message.hwnd)
                && message.message == WM_PAINT
            {
                drawn[i] += 1;
                ask(message.hwnd);
            }
        }
        for window in windows {
            let _ = unsafe { DestroyWindow(window) };
        }
        let [above, below] = drawn;
        assert!(below > 10, "{drawn:?}");
        assert!(above.abs_diff(below) <= 3, "{drawn:?}");
        assert!(above < 300, "{drawn:?} in {LASTS:?}");
    }
}
