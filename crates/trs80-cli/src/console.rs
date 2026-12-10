//! The console window Windows opens for a double-clicked `trs80.exe`.
//!
//! `trs80` is a console program, because most of what it does is print: `run`, `tool`, `mcp`
//! and the codecs all write to the terminal they were started from. Started from Explorer, a
//! console program gets a console window of its own, so a double-click opened the emulator
//! with an empty black window behind it, and closing that window killed the emulator.
//!
//! A bare `trs80` opens the emulator's window and prints nothing a person needs to see, so it
//! lets go of a console that only it is attached to. Started from a terminal, the terminal is
//! attached too, and the console stays: anything printed still reaches it. The black window
//! still flashes for a moment, because Windows opens it before the program starts.
//!
//! Elsewhere this does nothing.

/// Let go of the console if it was opened for this process alone, as Explorer opens one for a
/// double-click. A console a terminal shares is kept.
pub fn release_own() {
    #[cfg(windows)]
    windows::release_own();
}

#[cfg(windows)]
// The one place the crate allows unsafe code (see its manifest): two calls into kernel32.
#[allow(unsafe_code)]
mod windows {
    // kernel32, which every Windows process has loaded: no crate needed for two calls.
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
        fn FreeConsole() -> i32;
    }

    pub fn release_own() {
        let mut ids = [0u32; 2];
        // SAFETY: `ids` has room for the two entries the count promises; the call writes at
        // most that many and returns how many processes share the console.
        let sharing = unsafe { GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) };
        if sharing == 1 {
            // SAFETY: no arguments; afterwards the standard handles are invalid, which Rust's
            // standard streams treat as a sink, so a later `eprintln!` writes nothing and does
            // not panic.
            unsafe {
                FreeConsole();
            }
        }
    }
}
