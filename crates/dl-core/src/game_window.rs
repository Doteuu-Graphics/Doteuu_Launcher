//! When a started game shows its window. With many mods that takes most of a minute after the
//! process starts, and until then the launcher is the only thing the player can see.

use std::{
    process::Child,
    thread,
    time::{Duration, Instant},
};

/// How often the wait looks for the window (and whether the game is still there)
const LOOK_EVERY: Duration = Duration::from_millis(250);
/// How often a running game is asked whether it is in front (its end is noticed at once)
const LOOK_AGAIN: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opening {
    Shown(GameWindow),
    /// The game closed before it had a window
    Ended,
    /// Still running without a window after the whole wait
    NotSeen,
}

/// Waits until `game` has a window the player can see. Blocks, so not on the UI thread.
pub fn wait(game: &mut Child, limit: Duration) -> Opening {
    let start = Instant::now();
    loop {
        if !matches!(game.try_wait(), Ok(None)) {
            return Opening::Ended;
        }
        if let Some(window) = GameWindow::of(game.id()) {
            return Opening::Shown(window);
        }
        if start.elapsed() >= limit {
            return Opening::NotSeen;
        }
        thread::sleep(LOOK_EVERY);
    }
}

/// Waits for the game to end. `true`: the player was looking at it until its window closed, and not
/// at another program. Blocks, so not on the UI thread.
pub fn wait_for_end(game: &mut Child) -> bool {
    let mut looking = true;
    while !ended_within(game, LOOK_AGAIN) {
        // without its window the game is closing: what is in front now came up by itself
        if GameWindow::of(game.id()).is_some() {
            looking = in_front(game.id());
        }
    }
    looking
}

/// A window of the game (its handle as a number, so it can go between threads)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameWindow(#[cfg_attr(not(windows), allow(dead_code))] isize);

#[cfg(windows)]
impl GameWindow {
    /// Smaller ones are helpers of graphics drivers and toolkits, not something to look at
    const SMALLEST: i32 = 100;

    fn of(process: u32) -> Option<Self> {
        use windows_sys::{
            Win32::{
                Foundation::{HWND, LPARAM, RECT},
                UI::WindowsAndMessaging::{EnumWindows, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible},
            },
            core::BOOL,
        };
        struct Search {
            process: u32,
            found: Option<isize>,
        }
        unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
            // SAFETY: `search` is the live local below, used only during EnumWindows.
            let search = unsafe { &mut *(search as *mut Search) };
            let mut process = 0;
            let mut area = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            // SAFETY: a window that is gone by now makes these calls fail, and the pointers are to live locals.
            let shown = unsafe {
                GetWindowThreadProcessId(window, &mut process);
                process == search.process && IsWindowVisible(window) != 0 && GetWindowRect(window, &mut area) != 0
            };
            if shown && area.right - area.left >= GameWindow::SMALLEST && area.bottom - area.top >= GameWindow::SMALLEST {
                search.found = Some(window as isize);
                return 0; // found: no need to go on
            }
            1
        }
        let mut search = Search { process, found: None };
        // SAFETY: the callback matches the type EnumWindows wants and `search` outlives the call.
        unsafe { EnumWindows(Some(look), &raw mut search as LPARAM) };
        search.found.map(Self)
    }

    /// Hands the keyboard to the game when this program has it, so that hiding the launcher does
    /// not bring some other window up. A player who went on to another program is left alone.
    pub fn to_front(self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
        if in_front(std::process::id()) {
            // SAFETY: a plain call on a window handle; one that is gone makes it fail.
            unsafe { SetForegroundWindow(self.0 as _) };
        }
    }
}

/// Puts this program's own window above the others without taking the keyboard.
#[cfg(windows)]
pub fn raise_launcher() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos};
    if let Some(GameWindow(window)) = GameWindow::of(std::process::id()) {
        // above everything and then an ordinary window again: it keeps its place at the top
        for place in [HWND_TOPMOST, HWND_NOTOPMOST] {
            // SAFETY: a plain call on our own window.
            unsafe { SetWindowPos(window as _, place, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        }
    }
}

/// The window the player works with belongs to this process
#[cfg(windows)]
fn in_front(process: u32) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut owner = 0;
    // SAFETY: no window in front gives a null handle, which makes the second call fail.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut owner) };
    owner == process
}

#[cfg(windows)]
fn ended_within(game: &mut Child, time: Duration) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{Foundation::WAIT_TIMEOUT, System::Threading::WaitForSingleObject};
    // SAFETY: the handle belongs to `game`, which is borrowed for the whole call.
    unsafe { WaitForSingleObject(game.as_raw_handle(), time.as_millis() as u32) != WAIT_TIMEOUT }
}

/// Other systems do not say which windows a process has: the game counts as shown right away.
#[cfg(not(windows))]
impl GameWindow {
    fn of(_process: u32) -> Option<Self> {
        Some(Self(0))
    }

    pub fn to_front(self) {}
}

#[cfg(not(windows))]
pub fn raise_launcher() {}

#[cfg(not(windows))]
fn in_front(_process: u32) -> bool {
    true
}

#[cfg(not(windows))]
fn ended_within(game: &mut Child, _time: Duration) -> bool {
    let _ = game.wait();
    true
}

#[cfg(all(test, windows))]
mod tests {
    use std::{os::windows::process::CommandExt, process::Command, ptr::null, ptr::null_mut};

    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WS_EX_NOACTIVATE, WS_POPUP, WS_VISIBLE};

    use super::*;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// Runs for about `seconds` and never has a window
    fn without_window(seconds: u32) -> Child {
        let count = (seconds + 1).to_string();
        Command::new("ping").args(["-n", &count, "127.0.0.1"]).stdout(std::process::Stdio::null()).creation_flags(CREATE_NO_WINDOW).spawn().unwrap()
    }

    #[test]
    fn a_game_that_closes_first_and_one_that_never_shows_anything() {
        let mut quick = without_window(0);
        assert_eq!(wait(&mut quick, Duration::from_secs(20)), Opening::Ended);
        let mut slow = without_window(20);
        assert_eq!(wait(&mut slow, Duration::from_millis(600)), Opening::NotSeen);
        slow.kill().unwrap();
        slow.wait().unwrap();
    }

    #[test]
    fn the_end_of_the_game_is_noticed_at_once() {
        let start = Instant::now();
        wait_for_end(&mut without_window(2));
        assert!((1..8).contains(&start.elapsed().as_secs()), "{:?}", start.elapsed());
    }

    #[test]
    fn only_a_visible_window_of_a_real_size_counts() {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // far off the screen, and it never takes the keyboard
        let open = |style, size| {
            // SAFETY: the class name is a live, terminated string and the rest may be null.
            unsafe { CreateWindowExW(WS_EX_NOACTIVATE, class.as_ptr(), null(), WS_POPUP | style, -9000, -9000, size, size, null_mut(), null_mut(), null_mut(), null()) }
        };
        let me = std::process::id();
        let hidden = open(0, 400);
        let helper = open(WS_VISIBLE, 16);
        assert!(!hidden.is_null() && !helper.is_null());
        assert_eq!(GameWindow::of(me), None);
        let game = open(WS_VISIBLE, 400);
        assert_eq!(GameWindow::of(me), Some(GameWindow(game as isize)));
        for window in [hidden, helper, game] {
            // SAFETY: made above by this same thread.
            unsafe { DestroyWindow(window) };
        }
        assert_eq!(GameWindow::of(me), None);
    }
}
