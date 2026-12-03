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
//!   time. Never a header, a body, a query string, a URL's user and password, a key or a
//!   prompt: a log is pasted into bug reports. [`place`] and [`scrub`] take those out of a URL
//!   and out of an error that quotes one.
//! - **Nothing a peer can forge a line with.** A method, a path or a tool name came from
//!   whoever sent the request; [`clean`] escapes the control characters that would let one
//!   start a line of its own, and keeps it short.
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

/// The commit this was built from, when the build said: CI and the release workflow set
/// `TRS80_BUILD_COMMIT` from `GITHUB_SHA`. Twelve characters, which is enough to find it and
/// short enough to quote. `None` for a build that did not say, a source build most often.
pub fn build_commit() -> Option<&'static str> {
    commit_of(option_env!("TRS80_BUILD_COMMIT"))
}

fn commit_of(said: Option<&str>) -> Option<&str> {
    let c = said?.trim();
    (!c.is_empty()).then(|| &c[..c.len().min(12)])
}

/// The version to tell a client, `0.1.0+0123456789ab`: the commit as semver build metadata,
/// so a version string that still parses as one says which build it is. Every build since
/// v0.1.0 answered plain "0.1.0", the release and any later source build alike.
pub fn version() -> String {
    version_with(option_env!("TRS80_BUILD_COMMIT"))
}

fn version_with(said: Option<&str>) -> String {
    match commit_of(said) {
        Some(c) => format!("{}+{c}", env!("CARGO_PKG_VERSION")),
        None => env!("CARGO_PKG_VERSION").to_string(),
    }
}

/// A URL as a log line may show it: the scheme, host and path, without a user and password
/// before the host or the query and fragment after the path, where a token or a key could be.
pub fn place(url: &str) -> String {
    let end = url.find(['?', '#']).unwrap_or(url.len());
    let url = &url[..end];
    let Some(scheme) = url.find("://").map(|i| i + 3) else {
        return url.to_string();
    };
    let host_end = url[scheme..].find('/').map_or(url.len(), |i| scheme + i);
    match url[scheme..host_end].rfind('@') {
        Some(at) => format!("{}{}", &url[..scheme], &url[scheme + at + 1..]),
        None => url.to_string(),
    }
}

/// Text that may quote a URL, such as an error from a download, with every URL in it passed
/// through [`place`].
pub fn scrub(text: &str) -> String {
    text.split(' ')
        .map(|word| {
            if word.contains("://") {
                place(word)
            } else {
                word.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Something a peer sent, made safe to put in a line: control characters escaped, so a
/// newline cannot start a forged line of its own, and at most 200 characters of it.
pub fn clean(text: &str) -> String {
    const MOST: usize = 200;
    let mut out: String = text
        .chars()
        .take(MOST)
        .flat_map(char::escape_debug)
        .collect();
    if text.chars().nth(MOST).is_some() {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    /// The version a client is told carries the commit as semver build metadata, so it is
    /// still a version a client can parse, and plain where the build did not say.
    #[test]
    fn the_version_carries_the_commit_when_the_build_named_one() {
        assert_eq!(
            super::version_with(Some(" 0123456789abcdef0123 \n")),
            format!("{}+0123456789ab", env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(super::version_with(None), env!("CARGO_PKG_VERSION"));
        assert_eq!(super::version_with(Some("")), env!("CARGO_PKG_VERSION"));
    }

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

    /// A user and password in a URL are as secret as a key in its query.
    #[test]
    fn a_logged_place_drops_a_user_and_password() {
        assert_eq!(
            place("https://me:hunter2@example.com/a?x=1"),
            "https://example.com/a"
        );
        assert_eq!(place("https://example.com/a@b"), "https://example.com/a@b");
    }

    /// An error that quotes the URL it failed on loses the same parts.
    #[test]
    fn a_scrubbed_error_quotes_its_url_without_the_secret_parts() {
        assert_eq!(
            scrub("could not fetch https://me:pw@x.org/f?key=k: (6) Could not resolve host"),
            "could not fetch https://x.org/f (6) Could not resolve host"
        );
    }

    /// A path sent by a peer cannot start a line of its own, or fill the log.
    #[test]
    fn what_a_peer_sent_is_escaped_and_cut_short() {
        assert_eq!(clean("/a\ntrs80: forged"), "/a\\ntrs80: forged");
        assert_eq!(clean("GET\r\n"), "GET\\r\\n");
        let long = "x".repeat(500);
        assert_eq!(clean(&long).chars().count(), 201);
    }
}
