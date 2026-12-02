//! `TRS80_LOG`: the debug lines it turns on go to stderr, and stdout does not change by a byte.
//!
//! stdout is the protocol channel of `trs80 mcp`. A debug line that strayed onto it would be
//! read by the client as a malformed message, so the property worth pinning is not that the
//! lines exist but that they cannot reach the one stream a program reads.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// The `trs80` binary this test run built, by the path Cargo gives an integration test.
fn binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_trs80"))
}

/// Two requests whose replies depend on nothing but the build: no machine time in them.
const SESSION: &str = concat!(
    r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#,
    "\n",
    r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
    "\n",
);

/// `trs80 mcp` over [`SESSION`], with `TRS80_LOG` set to `log` or removed: stdout and stderr.
fn mcp(log: Option<&str>) -> (Vec<u8>, String) {
    let mut cmd = Command::new(binary());
    cmd.args(["mcp", "--no-config"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match log {
        Some(v) => cmd.env("TRS80_LOG", v),
        None => cmd.env_remove("TRS80_LOG"),
    };
    let mut child = cmd.spawn().expect("the trs80 binary runs");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(SESSION.as_bytes())
        .expect("write the session");
    let out = child
        .wait_with_output()
        .expect("trs80 mcp finishes at end of input");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    (
        out.stdout,
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn the_debug_switch_writes_to_stderr_and_leaves_stdout_alone() {
    let (quiet_out, quiet_err) = mcp(None);
    let (loud_out, loud_err) = mcp(Some("1"));

    assert_eq!(
        String::from_utf8_lossy(&loud_out),
        String::from_utf8_lossy(&quiet_out),
        "stdout is the protocol, and must be byte-identical either way"
    );
    assert!(
        loud_err.contains("trs80: mcp initialize in ") && loud_err.contains("mcp tools/list in "),
        "each request is named on stderr:\n{loud_err}"
    );
    assert!(
        !quiet_err.contains("mcp initialize"),
        "and nothing is said without the switch:\n{quiet_err}"
    );
}

/// `0` and an empty value are off, so a script can turn the switch off without unsetting it.
#[test]
fn zero_and_empty_leave_the_switch_off() {
    for value in ["0", ""] {
        let (_, err) = mcp(Some(value));
        assert!(
            !err.contains("mcp initialize"),
            "TRS80_LOG={value:?}:\n{err}"
        );
    }
}
