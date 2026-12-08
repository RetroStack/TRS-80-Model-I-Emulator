//! What a panic leaves behind on the desktop.
//!
//! Nothing set a panic hook, so a release build printed the panic's one line and nothing
//! else: not which build it was, not how to see more, not where to send it, and a window
//! started from an icon showed it to nobody. [`install`] adds those after the default line,
//! and keeps the whole report in a file in the user's own folder. Nothing is sent anywhere.

use std::panic::PanicHookInfo;
use std::path::PathBuf;

/// What one panic said, for [`report`].
pub struct Crash<'a> {
    pub message: &'a str,
    /// `file:line`, when the panic knew it.
    pub place: Option<&'a str>,
    pub thread: &'a str,
    /// What `--version` says.
    pub version: &'a str,
}

/// The report: the panic, the build, how to see more, and where to send it.
pub fn report(c: &Crash) -> String {
    let at = c.place.map(|p| format!(" at {p}")).unwrap_or_default();
    format!(
        "trs80 panicked on thread {}{at}: {}\n\
         {}\n\
         Running it again with RUST_BACKTRACE=1 shows where the panic came from.\n\
         Please report it, with this file, at {}/issues\n",
        c.thread,
        c.message,
        c.version,
        env!("CARGO_PKG_REPOSITORY"),
    )
}

/// Chain a hook after the default one: it prints the panic as before, then this says what build
/// it was and where the whole report was kept.
pub fn install(version: &'static str) {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        before(info);
        let text = describe(info, version);
        let kept = keep(&text);
        // A closed stderr is not a reason to panic again: there is nobody left to tell.
        let _ = writeln_report(&mut std::io::stderr().lock(), &text, kept);
    }));
}

fn describe(info: &PanicHookInfo, version: &str) -> String {
    let payload = info.payload();
    let message = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("a panic with no message");
    let place = info
        .location()
        .map(|l| format!("{}:{}", l.file(), l.line()));
    let thread = std::thread::current();
    report(&Crash {
        message,
        place: place.as_deref(),
        thread: thread.name().unwrap_or("unnamed"),
        version,
    })
}

/// Keep the report in the user's own folder, as `crash-<seconds since 1970>.txt`. `None` when
/// there is no such folder or it could not be written: the report on stderr stands alone then.
fn keep(text: &str) -> Option<PathBuf> {
    let dir = trs80_host::files::user_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let path = dir.join(format!("crash-{secs}.txt"));
    trs80_host::files::replace(&path, text.as_bytes()).ok()?;
    Some(path)
}

/// The lines after the default hook's: everything but the first line of the report, which
/// says what the default line already said, and where the report was kept.
fn writeln_report(
    out: &mut impl std::io::Write,
    text: &str,
    kept: Option<PathBuf>,
) -> std::io::Result<()> {
    for line in text.lines().skip(1) {
        writeln!(out, "trs80: {line}")?;
    }
    match kept {
        Some(path) => writeln!(out, "trs80: the report is kept in {}", path.display()),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The report names the panic, where it happened and on which thread, the build it came
    /// from, how to see more, and where to send it. A release build left only the panic's one
    /// line, which says nothing about which build or how to report it.
    #[test]
    fn a_crash_report_says_what_build_and_where_to_send_it() {
        let text = report(&Crash {
            message: "index out of bounds",
            place: Some("crates/trs80-core/src/fdc.rs:120"),
            thread: "trs80-machine",
            version: "0.1.0\ncommit abc123\nfeatures gui\ntarget macos-x86_64",
        });
        assert!(text.starts_with(
            "trs80 panicked on thread trs80-machine at crates/trs80-core/src/fdc.rs:120: index out of bounds\n"
        ), "{text}");
        assert!(text.contains("commit abc123"), "{text}");
        assert!(text.contains("RUST_BACKTRACE=1"), "{text}");
        assert!(text.contains("/issues"), "{text}");
    }
}
