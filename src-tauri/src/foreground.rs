//! Raising a session's window.
//!
//! The pid in the registry is the `claude` process, which owns no window: the
//! window belongs to whatever hosts it — Windows Terminal, conhost, VS Code —
//! which is an ancestor. So the search walks the parent chain and takes the
//! first visible, titled top-level window owned by any process on it, nearest
//! relative first.
//!
//! Done with direct user32 calls rather than the `windows` crate: four
//! functions do not justify the dependency.

#[cfg(windows)]
mod sys {
    use std::ffi::c_void;

    pub type Hwnd = *mut c_void;
    pub type Bool = i32;
    pub type Lparam = isize;

    pub const SW_RESTORE: i32 = 9;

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
        pub fn GetWindowTextLengthW(window: Hwnd) -> i32;
    }
}

/// Raises the window hosting the session.
///
/// `chain` is the session pid followed by its ancestors, closest first. The
/// window of the nearest process that has one wins, so a terminal tab's own
/// host is preferred over, say, explorer.exe further up.
#[cfg(windows)]
pub fn bring_to_front(chain: &[u32]) -> Result<(), String> {
    struct Search {
        /// pid -> position in the chain; lower is nearer the session.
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
        // Nothing beats the session's own window, so stop there.
        if rank == 0 {
            return 0;
        }
        1
    }

    if chain.is_empty() {
        return Err("no process to raise".into());
    }

    let mut search = Search {
        wanted: chain.to_vec(),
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
        if sys::SetForegroundWindow(window) == 0 {
            // Windows refuses the call when the caller is not the foreground
            // process. The restore above still left the window visible.
            return Err("Windows declined to activate the window".into());
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn bring_to_front(_chain: &[u32]) -> Result<(), String> {
    Err("bringing a window to the front is only implemented on Windows".into())
}
