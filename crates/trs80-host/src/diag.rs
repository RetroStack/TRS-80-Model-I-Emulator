//! What the program says about itself on stderr, and the switch that makes it say more.
//!
//! Most of what happens here leaves no trace on purpose. The MCP server owns stdout, the
//! window has a status bar, and a person running `trs80 run` wants the screen and nothing else.
//! But "the agent hangs" or "the store never answers" is then a report with nothing attached to
//! it: no request, no reply, no timing. `TRS80_LOG` turns on a line for each of those, written to
//! stderr, which every MCP client already keeps a log of and every terminal shows.
//!
//! # The rules
//!
//! - **stderr only.** stdout is a protocol channel in `trs80 mcp` and a data channel in `trs80
//!   tool` and `basic tokenize -o -`, so a debug line there would corrupt what a program reads.
//! - **No secrets and no contents.** A line names a method, a host, a path, a status and a
//!   time. Never a header, a body, a query string, a key or a prompt: a log is pasted into bug
//!   reports.
//! - **Not in a hot path.** Code that runs every slice or every frame logs only when something
//!   changes, never on every pass.
//! - **Desktop only.** The pure crates and `trs80-chat` report through their return values; they
//!   also run inside the phone apps, where stderr goes nowhere.
//!
//! `TRS80_LOG` set to anything but an empty string or `0` turns the debug lines on. It is read
//! once, the first time anything asks.

use std::fmt::Display;
use std::io::Write;
use std::sync::OnceLock;

/// Whether `TRS80_LOG` asked for the debug lines.
pub fn verbose() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| asks(std::env::var_os("TRS80_LOG").as_deref()))
}

/// What a value of `TRS80_LOG` means: on, unless it is missing, empty or `0`.
fn asks(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| !v.is_empty() && v != "0")
}

/// Something worth saying however quiet the run: `trs80: <msg>` on stderr.
pub fn warn(msg: impl Display) {
    // A closed stderr is not a reason to stop: there is nobody left to tell.
    let _ = writeln!(std::io::stderr().lock(), "trs80: {msg}");
}

/// Something worth saying only when `TRS80_LOG` asked for it. The message is built only then,
/// so a call costs one check of a flag when the switch is off.
pub fn debug<D: Display>(msg: impl FnOnce() -> D) {
    say_if(verbose(), msg);
}

fn say_if<D: Display>(on: bool, msg: impl FnOnce() -> D) {
    if on {
        warn(msg());
    }
}

/// A URL as a log line may show it: the scheme, host and path, without the query or fragment,
/// where a token or a key could be.
pub fn place(url: &str) -> &str {
    let end = url.find(['?', '#']).unwrap_or(url.len());
    &url[..end]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    /// With the switch off, a debug line is not even built. That is what makes it free to leave
    /// one in a path that runs often.
    #[test]
    fn a_debug_line_is_not_built_when_the_switch_is_off() {
        say_if(false, || -> String {
            panic!("built a line nobody asked for")
        });
    }

    #[test]
    fn the_switch_is_on_for_any_value_but_empty_or_zero() {
        assert!(!asks(None));
        assert!(!asks(Some(OsStr::new(""))));
        assert!(!asks(Some(OsStr::new("0"))));
        assert!(asks(Some(OsStr::new("1"))));
        assert!(asks(Some(OsStr::new("debug"))));
    }

    /// A query string is where a run token or an API key would ride, so it never reaches a log.
    #[test]
    fn a_logged_place_drops_the_query_and_fragment() {
        assert_eq!(
            place("https://retrostore.org/api/listApps?key=sk-123"),
            "https://retrostore.org/api/listApps"
        );
        assert_eq!(
            place("http://127.0.0.1:8080/#top"),
            "http://127.0.0.1:8080/"
        );
        assert_eq!(place("https://example.com/a/b"), "https://example.com/a/b");
    }
}
