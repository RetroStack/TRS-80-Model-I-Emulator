//! `--load` and the path you typed.
//!
//! Four of the six loadable kinds are opened by the agent rather than read by the CLI,
//! and the agent's `Root` refuses absolute paths — so `--load /somewhere/game.cas` used
//! to fail, and failed even when `--file-root` named that very directory. These are the
//! reproducers for that, and the guard that fixing it did not change what a relative
//! path means.
//!
//! Real files, because the point is that the loader opens them: a `/CMD` is assembled
//! here from its own two record types rather than shipped as a fixture.

use std::path::Path;
use std::process::Command;

mod common;
use common::{binary, cmd_file, hermetic, Scratch};

fn run(dir: Option<&Path>, args: &[&str]) -> (String, bool) {
    let mut cmd = Command::new(binary());
    cmd.args(hermetic(args));
    if let Some(d) = dir {
        cmd.current_dir(d);
    }
    let out = cmd.output().expect("the trs80 binary runs");
    (
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
        out.status.success(),
    )
}

/// The reproducer: a `/CMD` named by its full path.
///
/// This is the arm that goes to the agent as `req.path`, so it is the one `Root` used
/// to refuse. `RET` at the entry so `--call` returns rather than running away.
#[test]
fn a_cmd_loads_from_an_absolute_path() {
    let scratch = Scratch::new("loadpath", "cmd-abs");
    let file = scratch.path().join("prog.cmd");
    std::fs::write(&file, cmd_file(0x7000, &[0xC9], 0x7000)).unwrap();

    let (text, ok) = run(
        None,
        &["run", "--load", file.to_str().unwrap(), "--no-screen"],
    );
    assert!(ok, "{text}");
    assert!(text.contains("loaded"), "{text}");
    assert!(!text.contains("absolute paths are refused"), "{text}");
}

/// And a tape, which is the other path-based family.
#[test]
fn a_tape_loads_from_an_absolute_path() {
    let scratch = Scratch::new("loadpath", "cas-abs");
    let file = scratch.path().join("game.cas");
    // A leader and a sync byte is enough for the deck; nothing here plays it.
    let mut cas = vec![0u8; 256];
    cas.push(0xA5);
    std::fs::write(&file, cas).unwrap();

    let (text, ok) = run(
        None,
        &["run", "--load", file.to_str().unwrap(), "--no-screen"],
    );
    assert!(ok, "{text}");
    assert!(text.contains("deck0"), "{text}");
}

/// `--file-root` naming the file's own directory used to fail too, which is what made
/// the old behaviour indefensible rather than merely strict.
#[test]
fn an_absolute_path_works_even_with_a_file_root_set() {
    let scratch = Scratch::new("loadpath", "cmd-root");
    let file = scratch.path().join("prog.cmd");
    std::fs::write(&file, cmd_file(0x7000, &[0xC9], 0x7000)).unwrap();

    let (text, ok) = run(
        None,
        &[
            "run",
            "--file-root",
            scratch.path().to_str().unwrap(),
            "--load",
            file.to_str().unwrap(),
            "--no-screen",
        ],
    );
    assert!(ok, "{text}");
    assert!(text.contains("loaded"), "{text}");
}

/// A relative path still means what the shell meant by it.
///
/// The fix moves the agent's root to the file's own directory for an *absolute* path
/// only; a relative one must keep resolving against the working directory, or every
/// existing script changes meaning.
#[test]
fn a_relative_path_still_resolves_against_the_working_directory() {
    let scratch = Scratch::new("loadpath", "cmd-rel");
    std::fs::write(
        scratch.path().join("prog.cmd"),
        cmd_file(0x7000, &[0xC9], 0x7000),
    )
    .unwrap();

    let (text, ok) = run(
        Some(scratch.path()),
        &["run", "--load", "prog.cmd", "--no-screen"],
    );
    assert!(ok, "{text}");
    assert!(text.contains("loaded"), "{text}");
}

/// A relative path means the working directory whatever `--file-root` says.
///
/// `.asm` and `.bas` are read here, against the working directory, but the other kinds
/// went to the agent as they were typed and were looked up under `--file-root`. So with
/// a file root set, `prog.asm` and `prog.cmd` side by side were found in two different
/// places. `--file-root` is the model's reach; what the shell typed is the shell's.
#[test]
fn a_relative_path_ignores_the_file_root() {
    let scratch = Scratch::new("loadpath", "cmd-rel-root");
    let elsewhere = scratch.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(
        scratch.path().join("prog.cmd"),
        cmd_file(0x7000, &[0xC9], 0x7000),
    )
    .unwrap();

    let (text, ok) = run(
        Some(scratch.path()),
        &[
            "run",
            "--file-root",
            elsewhere.to_str().unwrap(),
            "--load",
            "prog.cmd",
            "--no-screen",
        ],
    );
    assert!(ok, "{text}");
    assert!(text.contains("loaded"), "{text}");
}

/// And `..` is the shell's to use too.
///
/// It reached the agent's `Root`, which refuses any path that climbs out of it, so
/// `--load ../game.cas` failed while `--tape ../game.cas` worked.
#[test]
fn a_relative_path_may_climb_out_of_the_working_directory() {
    let scratch = Scratch::new("loadpath", "cmd-rel-up");
    let below = scratch.path().join("below");
    std::fs::create_dir_all(&below).unwrap();
    std::fs::write(
        scratch.path().join("prog.cmd"),
        cmd_file(0x7000, &[0xC9], 0x7000),
    )
    .unwrap();

    let (text, ok) = run(
        Some(&below),
        &["run", "--load", "../prog.cmd", "--no-screen"],
    );
    assert!(ok, "{text}");
    assert!(text.contains("loaded"), "{text}");
}

/// The agent's own confinement is untouched: `trs80_file` still refuses a path outside
/// the root, because that is the model's reach and this changed only what the command
/// line can name.
#[test]
fn the_file_tool_still_refuses_an_absolute_path() {
    let scratch = Scratch::new("loadpath", "tool-refuses");
    let file = scratch.path().join("prog.cmd");
    std::fs::write(&file, cmd_file(0x7000, &[0xC9], 0x7000)).unwrap();

    // A Windows path is full of backslashes, and a backslash inside a JSON string starts
    // an escape. Left as they were, the request was refused as malformed before the file
    // tool ever saw the path, and this test failed on Windows without testing anything.
    let call = format!(
        r#"{{"tool":"trs80_file","op":"load","kind":"cmd","path":"{}"}}"#,
        file.to_str().unwrap().replace('\\', r"\\")
    );
    let (text, _) = run(None, &["tool", &call]);
    assert!(text.contains("absolute paths are refused"), "{text}");
}

/// A file that cannot be read is named. `--load` of source and `--type-basic` read with a
/// bare `?`, and `--png` wrote with one, so the whole message was "No such file or directory
/// (os error 2)", with nothing to say which of the paths on the line it meant.
#[test]
fn a_file_that_cannot_be_read_or_written_is_named() {
    let dir = Scratch::new("loadpath", "named");
    let missing = dir.path().join("nope.asm");
    let (text, ok) = run(
        None,
        &["run", "--no-boot", "--load", missing.to_str().unwrap()],
    );
    assert!(!ok);
    assert!(text.contains("nope.asm"), "{text}");

    let basic = dir.path().join("typed.bas");
    let (text, ok) = run(
        None,
        &["run", "--no-boot", "--type-basic", basic.to_str().unwrap()],
    );
    assert!(!ok);
    assert!(text.contains("typed.bas"), "{text}");

    let png = dir.path().join("no-such-folder").join("shot.png");
    let (text, ok) = run(None, &["run", "--no-boot", "--png", png.to_str().unwrap()]);
    assert!(!ok);
    assert!(text.contains("shot.png"), "{text}");
}

/// A ROM or disk that is not there is named the way every other unreadable file is,
/// `reading <path>`, not as a quoted Rust string: `reading "/…/rom.bin"` was the only place
/// a path came out with quotes, and with backslashes doubled on Windows.
#[test]
fn a_missing_rom_or_disk_is_named_as_typed() {
    let dir = Scratch::new("loadpath", "unquoted");
    for (flag, name) in [("--rom-image", "rom.bin"), ("--disk0", "drive.dsk")] {
        let missing = dir.path().join(name);
        let (text, ok) = run(None, &["run", "--no-boot", flag, missing.to_str().unwrap()]);
        assert!(!ok, "{flag}: {text}");
        assert!(
            text.contains(&format!("reading {}", missing.display())),
            "{flag}: {text}"
        );
    }
}
