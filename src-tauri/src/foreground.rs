//! Raising a session's window.
//!
//! The pid in the registry is the `claude` process, which owns no window: the
//! window belongs to whatever hosts the console it writes to. Which process
//! that is depends on how the terminal was started, and the parent chain alone
//! does not answer it:
//!
//! * Legacy console: the window belongs to a `conhost.exe` that is a *child*
//!   of the shell, not an ancestor of it.
//! * Windows Terminal started by hand: `WindowsTerminal.exe` is an ancestor,
//!   so the chain does find it.
//! * Windows Terminal as the default terminal: the console is handed off, and
//!   `WindowsTerminal.exe` is related to the session by nothing at all. The
//!   chain then runs up through `explorer.exe`, which owns visible titled
//!   windows of its own — so a search over the bare chain raised the desktop
//!   instead of the terminal.
//!
//! So the host is asked for directly: attaching to the session's console and
//! reading `GetConsoleWindow` names the process that owns it, whether that is
//! the visible window (conhost) or the hidden pseudoconsole whose parent is
//! the real terminal (`OpenConsole.exe` under Windows Terminal). The caller
//! walks that process's chain too, and passes both lists, host first.
//!
//! Done with direct user32 and kernel32 calls rather than the `windows` crate:
//! a handful of functions do not justify the dependency.

#[cfg(windows)]
mod sys {
    use std::ffi::c_void;

    pub type Hwnd = *mut c_void;
    pub type Bool = i32;
    pub type Lparam = isize;

    pub const SW_RESTORE: i32 = 9;

    #[link(name = "user32")]
    extern "system" {
        pub fn EnumWindows(
            callback: Option<unsafe extern "system" fn(Hwnd, Lparam) -> Bool>,
            data: Lparam,
        ) -> Bool;
        pub fn GetWindowThreadProcessId(window: Hwnd, pid: *mut u32) -> u32;
        pub fn IsWindowVisible(window: Hwnd) -> Bool;
        pub fn IsIconic(window: Hwnd) -> Bool;
        pub fn ShowWindow(window: Hwnd, command: i32) -> Bool;
        pub fn SetForegroundWindow(window: Hwnd) -> Bool;
        pub fn GetForegroundWindow() -> Hwnd;
        pub fn BringWindowToTop(window: Hwnd) -> Bool;
        pub fn AttachThreadInput(attach: u32, attach_to: u32, join: Bool) -> Bool;
        pub fn GetWindowTextLengthW(window: Hwnd) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        pub fn AttachConsole(pid: u32) -> Bool;
        pub fn FreeConsole() -> Bool;
        pub fn GetConsoleWindow() -> Hwnd;
        pub fn GetCurrentThreadId() -> u32;
    }
}

/// The process owning the console the session writes to, if it can be found.
///
/// Borrowing the session's console for the length of one call is the only way
/// to ask Windows this: there is no "who hosts pid N" API. A FleetView build
/// that has a console of its own — a dev build started from a terminal —
/// cannot attach to a second one, and gets `None` rather than losing the one
/// it has.
#[cfg(windows)]
pub fn console_host(pid: u32) -> Option<u32> {
    use std::sync::Mutex;

    // Attaching is process-wide, so two clicks must not interleave.
    static GUARD: Mutex<()> = Mutex::new(());
    let _held = GUARD
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    // SAFETY: the attach is undone before returning, under the guard above.
    unsafe {
        if !sys::GetConsoleWindow().is_null() {
            return None;
        }
        if sys::AttachConsole(pid) == 0 {
            return None;
        }
        let window = sys::GetConsoleWindow();
        let mut host: u32 = 0;
        if !window.is_null() {
            sys::GetWindowThreadProcessId(window, &mut host);
        }
        sys::FreeConsole();
        (host != 0 && host != pid).then_some(host)
    }
}

#[cfg(not(windows))]
pub fn console_host(_pid: u32) -> Option<u32> {
    None
}

/// Raises the window hosting the session.
///
/// `candidates` is the pids that may own it, nearest first: the console host
/// and its ancestors, then the session and its own. The first one found to
/// have a visible, titled top-level window wins.
#[cfg(windows)]
pub fn bring_to_front(candidates: &[u32]) -> Result<(), String> {
    struct Search {
        /// pid -> position in the list; lower is the better host.
        wanted: Vec<u32>,
        best: Option<(usize, sys::Hwnd)>,
    }

    unsafe extern "system" fn visit(window: sys::Hwnd, data: sys::Lparam) -> sys::Bool {
        let search = &mut *(data as *mut Search);

        if sys::IsWindowVisible(window) == 0 || sys::GetWindowTextLengthW(window) == 0 {
            return 1;
        }

        let mut pid: u32 = 0;
        sys::GetWindowThreadProcessId(window, &mut pid);
        let Some(rank) = search.wanted.iter().position(|&p| p == pid) else {
            return 1;
        };

        let better = match search.best {
            Some((best_rank, _)) => rank < best_rank,
            None => true,
        };
        if better {
            search.best = Some((rank, window));
        }
        // Nothing beats the nearest candidate, so stop there.
        if rank == 0 {
            return 0;
        }
        1
    }

    if candidates.is_empty() {
        return Err("no process to raise".into());
    }

    let mut search = Search {
        wanted: candidates.to_vec(),
        best: None,
    };
    // SAFETY: `search` outlives the enumeration, which is synchronous, and the
    // callback is the only thing that touches the pointer.
    unsafe {
        sys::EnumWindows(Some(visit), &mut search as *mut Search as sys::Lparam);
    }

    let Some((_, window)) = search.best else {
        return Err("no window found for this session".into());
    };

    // SAFETY: the handle came from this enumeration and is used immediately.
    unsafe {
        if sys::IsIconic(window) != 0 {
            sys::ShowWindow(window, sys::SW_RESTORE);
        }
        if sys::SetForegroundWindow(window) != 0 {
            return Ok(());
        }
        // Windows declines the call unless the caller owns the foreground. A
        // click in FleetView normally does, but not when the click landed
        // while something else held focus, or while the shell's activation
        // lock is running. Sharing the foreground thread's input queue for the
        // length of the call lifts the restriction, with no input faked.
        if attached_activate(window) {
            return Ok(());
        }
        Err("Windows declined to activate the window".into())
    }
}

/// Second attempt at activation, with this thread attached to the foreground
/// one. Returns whether the window ended up in front.
#[cfg(windows)]
unsafe fn attached_activate(window: sys::Hwnd) -> bool {
    let foreground = sys::GetForegroundWindow();
    if foreground.is_null() {
        return false;
    }
    let mut ignored: u32 = 0;
    let their_thread = sys::GetWindowThreadProcessId(foreground, &mut ignored);
    let our_thread = sys::GetCurrentThreadId();
    if their_thread == 0 || their_thread == our_thread {
        return false;
    }

    sys::AttachThreadInput(our_thread, their_thread, 1);
    sys::BringWindowToTop(window);
    let raised = sys::SetForegroundWindow(window) != 0;
    sys::AttachThreadInput(our_thread, their_thread, 0);
    raised
}

#[cfg(not(windows))]
pub fn bring_to_front(_candidates: &[u32]) -> Result<(), String> {
    Err("bringing a window to the front is only implemented on Windows".into())
}
