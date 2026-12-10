//! `TRS80_LOG`: the debug lines it turns on go to stderr, and stdout does not change by a byte.
//!
//! stdout is the protocol channel of `trs80 mcp`. A debug line that strayed onto it would be
//! read by the client as a malformed message, so the property worth pinning is not that the
//! lines exist but that they cannot reach the one stream a program reads.

use std::io::Write;
use std::process::{Command, Stdio};

mod common;
use common::{binary, Scratch};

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

/// Every line `run` says on stderr starts with `trs80: `, as its warnings always did. The
/// program it loaded, the wait it did and the picture it wrote were said bare, beside lines
/// that were prefixed, so a log could not be read for the emulator's own words.
#[test]
fn every_line_run_says_on_stderr_is_prefixed() {
    let dir = Scratch::new("diag", "said");
    let prog = dir.join("prog.bas");
    std::fs::write(&prog, "10 PRINT 1\n").unwrap();
    let out = Command::new(binary())
        .args([
            "run",
            "--no-config",
            "--no-screen",
            "--until",
            "idle",
            "--load",
        ])
        .arg(&prog)
        .arg("--png")
        .arg(dir.join("shot.png"))
        .env_remove("TRS80_LOG")
        .output()
        .expect("the trs80 binary runs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(stderr.lines().count() >= 3, "{stderr}");
    for line in stderr.lines() {
        assert!(
            line.starts_with("trs80: "),
            "unprefixed {line:?} in\n{stderr}"
        );
    }
}

/// A container is named as a person writes it, `CAS`, not by its Rust variant, `Cas`, in what
/// `asm -o` and `tape info` print.
#[test]
fn a_tape_container_is_named_as_people_write_it() {
    let dir = Scratch::new("diag", "container-name");
    let src = dir.join("tiny.asm");
    std::fs::write(&src, "        ORG 7D00H\nSTART:  RET\n        END START\n").unwrap();
    let tape = dir.join("tiny.cas");
    let made = Command::new(binary())
        .arg("asm")
        .arg(&src)
        .arg("-o")
        .arg(&tape)
        .output()
        .expect("the trs80 binary runs");
    let said = String::from_utf8_lossy(&made.stdout);
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    assert!(said.contains("CAS)") && !said.contains("Cas"), "{said}");
    let info = Command::new(binary())
        .args(["tape", "info"])
        .arg(&tape)
        .output()
        .expect("the trs80 binary runs");
    let said = String::from_utf8_lossy(&info.stdout);
    assert!(said.contains("— CAS,") && !said.contains("Cas"), "{said}");
}

/// A writer that replaces a file says so. `disk` and `dos` refuse without `--force`; the
/// rest overwrite, as they always have, and did it without a word, so
/// `tape convert a.wav game.cas` destroyed game.cas unannounced.
#[test]
fn a_file_that_is_replaced_is_said_to_be() {
    let dir = Scratch::new("diag", "written-twice");
    let src = dir.join("tiny.asm");
    std::fs::write(&src, "        ORG 7D00H\nSTART:  RET\n        END START\n").unwrap();
    let tape = dir.join("tiny.cas");
    let wav = dir.join("tiny.wav");
    let shot = dir.join("shot.png");
    let said = |args: &[&std::ffi::OsStr]| {
        let out = Command::new(binary())
            .args(args)
            .env_remove("TRS80_LOG")
            .output()
            .expect("the trs80 binary runs");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    let asm = [src.as_os_str(), "-o".as_ref(), tape.as_os_str()];
    let asm: Vec<&std::ffi::OsStr> = std::iter::once("asm".as_ref()).chain(asm).collect();
    let convert = [
        "tape".as_ref(),
        "convert".as_ref(),
        tape.as_os_str(),
        wav.as_os_str(),
    ];
    let png = [
        "run".as_ref(),
        "--no-config".as_ref(),
        "--no-screen".as_ref(),
        "--png".as_ref(),
        shot.as_os_str(),
    ];
    for args in [&asm[..], &convert[..], &png[..]] {
        let first = said(args);
        assert!(
            !first.contains("replaced"),
            "nothing was there yet: {first}"
        );
        let again = said(args);
        assert!(again.contains("trs80: replaced "), "{args:?}: {again}");
    }
}

/// Everything one command said, stdout and stderr together, and whether it succeeded.
fn said(args: &[&str]) -> (String, bool) {
    let out = Command::new(binary())
        .args(args)
        .env_remove("TRS80_LOG")
        .output()
        .expect("the trs80 binary runs");
    (
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
        out.status.success(),
    )
}

/// What `run`, `asm --run` and `basic run` print is for a person. The agent's header,
/// `ok t=… v=… cur=… idle`, is written for a model, and only `tool` prints it.
#[test]
fn run_asm_and_basic_print_no_protocol_header() {
    let dir = Scratch::new("diag", "header");
    let bas = dir.join("prog.bas");
    std::fs::write(&bas, "10 PRINT 1\n").unwrap();
    let asm = dir.join("prog.asm");
    std::fs::write(
        &asm,
        "        ORG 7D00H\nSTART:  LD A,42\n        RET\n        END START\n",
    )
    .unwrap();
    let (bas, asm) = (bas.to_str().unwrap(), asm.to_str().unwrap());
    for args in [
        vec![
            "run",
            "--no-config",
            "--no-screen",
            "--until",
            "idle",
            "--load",
            bas,
        ],
        vec!["asm", asm, "--run", "--no-config"],
        vec!["basic", "run", bas, "--no-config"],
    ] {
        let (out, ok) = said(&args);
        assert!(ok, "{args:?}: {out}");
        assert!(
            !out.contains("ok t="),
            "{args:?} printed the header:\n{out}"
        );
    }
}

/// A flag that only shapes what another asks for says so when that other is missing; of two
/// that choose the same thing, the one that wins says so; and `tool` with no calls says it did
/// nothing. All of these were taken in silence, and each still runs as before.
#[test]
fn a_flag_that_does_nothing_says_so() {
    let dir = Scratch::new("diag", "no-effect");
    let asm = dir.join("prog.asm");
    std::fs::write(&asm, "        ORG 7D00H\nSTART:  RET\n        END START\n").unwrap();
    let (out, ok) = said(&[
        "asm",
        asm.to_str().unwrap(),
        "--type",
        "X",
        "--format",
        "cas",
        "--name",
        "PROG",
    ]);
    assert!(ok, "{out}");
    for line in [
        "--type has no effect without --run",
        "--format has no effect without -o",
        "--name has no effect without -o",
    ] {
        assert!(out.contains(line), "no {line:?} in\n{out}");
    }

    let charset = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../roms/char/character_set_16.bin"
    );
    let (out, ok) = said(&[
        "run",
        "--no-config",
        "--no-boot",
        "--no-screen",
        "--charset",
        charset,
        "--charset-set",
        "8",
    ]);
    assert!(ok, "{out}");
    assert!(out.contains("--charset overrides --charset-set"), "{out}");

    let (out, ok) = said(&["tool", "--no-config", "--no-boot"]);
    assert!(ok, "{out}");
    assert!(out.contains("no calls were given"), "{out}");
}

/// A port already taken says to pick another with `--bind`: it said only "binding ADDR:
/// Address already in use".
#[test]
fn a_taken_port_says_to_bind_another() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = taken.local_addr().unwrap().to_string();
    let out = Command::new(binary())
        .args(["serve", "--no-config", "--bind", &addr])
        .output()
        .expect("the trs80 binary runs");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{said}");
    assert!(said.contains("--bind"), "{said}");
    drop(taken);
}

/// `basic tokenize` reports its errors as `asm` does: twenty, how many more, then the file and
/// the count. It joined twenty into one error, with no count and no file.
#[test]
fn a_bad_basic_file_is_reported_as_asm_reports_one() {
    let dir = Scratch::new("tokenize", "errors");
    let src = dir.write("bad.bas", "PRINT\n".repeat(25).as_bytes());
    let out = Command::new(binary())
        .args(["basic", "tokenize"])
        .arg(&src)
        .arg("-o")
        .arg(dir.join("bad.bin"))
        .output()
        .expect("the trs80 binary runs");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{said}");
    assert!(said.contains("... and 5 more"), "{said}");
    assert!(
        said.contains("bad.bas did not tokenize (25 errors)"),
        "{said}"
    );
}
