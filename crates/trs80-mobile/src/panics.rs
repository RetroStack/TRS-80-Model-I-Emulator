//! What a panic said, kept for the app to read.
//!
//! Both bindings catch a panic at every entry point and say [`SAID`], which is all a person
//! can act on. The rest of it, the thread, the place and the message, is what a bug report
//! needs, and it went nowhere: iOS kept no panic hook, so the default one wrote it to a stderr
//! a phone does not keep, and Android's hook put it in logcat only. Panics on the machine
//! thread or the chat's worker never reach an entry point at all. [`install`] keeps the last
//! one from any thread, for the app to read once with [`take`].

use std::panic::PanicHookInfo;
use std::sync::{Mutex, Once};

/// What an entry point says when the emulator panicked inside it, on both phones.
pub const SAID: &str = "the emulator hit an internal error; the machine may need a restart";

/// The last panic's line, until it is taken.
static DETAIL: Mutex<Option<String>> = Mutex::new(None);

static INSTALLED: Once = Once::new();

/// Keep every panic's thread, place and message for [`take`], from now on. Only the first call
/// installs anything.
///
/// `also` is handed the same line as it is kept: Android writes it to logcat. The hook that was
/// in place before still runs after.
pub fn install(also: fn(&str)) {
    INSTALLED.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let line = describe(info);
            also(&line);
            // Never itself a reason to panic: a poisoned slot is still a slot.
            *DETAIL.lock().unwrap_or_else(|e| e.into_inner()) = Some(line);
            before(info);
        }));
    });
}

/// The last panic's thread, place and message, once: reading it clears it. `None` when there
/// has been none since, or before [`install`].
pub fn take() -> Option<String> {
    DETAIL.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// `panic on thread machine at src/emu/mod.rs:120: the message`.
fn describe(info: &PanicHookInfo) -> String {
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("unnamed");
    let payload = info.payload();
    // A panic's payload is a `&str` or a `String` unless something panicked with a value of
    // its own, which nothing here does.
    let message = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("no message");
    match info.location() {
        Some(at) => format!(
            "panic on thread {name} at {}:{}: {message}",
            at.file(),
            at.line()
        ),
        None => format!("panic on thread {name}: {message}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::catch_unwind;

    /// A panic leaves its thread, its place and its message to be read, once.
    #[test]
    fn a_panic_is_kept_to_be_read_once() {
        install(|_| {});
        let thread = std::thread::Builder::new()
            .name("kept".into())
            .spawn(|| catch_unwind(|| panic!("a panic on purpose, {}", 7)).is_err())
            .unwrap();
        assert!(thread.join().unwrap(), "it panicked");
        let line = take().expect("it was kept");
        assert!(line.starts_with("panic on thread kept at "), "{line}");
        assert!(line.contains("panics.rs:"), "it names the place: {line}");
        assert!(
            line.ends_with(": a panic on purpose, 7"),
            "and the message: {line}"
        );
        assert_eq!(take(), None, "reading it cleared it");
    }
}
