//! `--until` and the ceilings that make a tape finish.
//!
//! The reproducer this file exists for: `trs80 run --tape x.cas --type 'SYSTEM\nNAME\n'`
//! came back with the tape still playing, because `--type` settles to idle with the
//! agent's ten-second default and a side of tape is four times that. `settle_idle`
//! returns `Ok(())` on an exhausted budget, so nothing said so.
//!
//! The tape is assembled here rather than shipped: `media/` is not in the repository,
//! and a fixture big enough to outlast the old ceiling would be a couple of kilobytes
//! of nothing.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A settings file in whatever directory the test runner happens to sit in must not
/// decide the answer — the same reason the media tests clear `TRS80_MEDIA_DIR` rather
/// than merely leaving it unset. Only the five machine-bearing subcommands take the flag.
fn hermetic(args: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    if matches!(
        args.first().copied(),
        Some("run" | "gui" | "mcp" | "serve" | "tool")
    ) {
        out.push("--no-config".into());
    }
    out
}

/// The `trs80` binary this test run built, by the path Cargo gives an integration test.
///
/// Not worked out from where the test binary itself sits, as it was: newer Cargo places a
/// test binary under `target/<profile>/build/…/out/`, not in `deps/`, and the walk from
/// there found nothing. CI's headless job, which runs the newest stable toolchain, failed
/// every test in this folder on it.
fn binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_trs80"))
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let mut p = std::env::temp_dir();
        p.push(format!("trs80-waiting-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("scratch directory");
        Scratch(p)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(args: &[&str]) -> (String, bool) {
    let out = Command::new(binary())
        .args(hermetic(args))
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

/// A SYSTEM tape of about 2.3 KB — roughly thirty-seven seconds at 500 baud, which is
/// comfortably past the ten-second settle and comfortably inside the new minute.
fn long_tape(dir: &Path) -> PathBuf {
    let asm = dir.join("big.asm");
    std::fs::write(
        &asm,
        "        ORG  7000H\n\
         START   LD   A,42H\n\
         \x20       LD   (3C00H),A\n\
         \x20       RET\n\
         \x20       DEFS 2000,0\n\
         \x20       END  START\n",
    )
    .expect("write source");
    let cas = dir.join("big.cas");
    let (out, ok) = run(&[
        "asm",
        asm.to_str().unwrap(),
        "-o",
        cas.to_str().unwrap(),
        "--name",
        "BIG",
    ]);
    assert!(ok, "assembling the fixture failed: {out}");
    cas
}

/// The reported bug: a tape longer than the old ceiling now finishes.
///
/// Both halves matter. The same command with a five-second ceiling must fail, or the
/// test would pass just as well on a build that never waited at all.
#[test]
fn a_tape_longer_than_ten_seconds_finishes() {
    let dir = Scratch::new("tape");
    let cas = long_tape(dir.path());
    let cas = cas.to_str().unwrap();

    let (out, ok) = run(&[
        "run",
        "--tape",
        cas,
        "--type",
        "SYSTEM\\nBIG\\n",
        "--until",
        "idle",
    ]);
    assert!(ok, "a minute should be enough for a 37-second tape: {out}");
    assert!(
        out.matches("*?").count() >= 2,
        "the loader should be back at its prompt, not still reading: {out}"
    );

    let (out, ok) = run(&[
        "run",
        "--tape",
        cas,
        "--type",
        "SYSTEM\\nBIG\\n",
        "--until",
        "idle",
        "--timeout-ms",
        "5000",
    ]);
    assert!(!ok, "five seconds cannot read a 37-second tape: {out}");
}

/// A wait that is satisfied exits zero; one that expires does not.
#[test]
fn an_expired_wait_is_a_failed_command() {
    let (out, ok) = run(&[
        "run",
        "--type",
        "10 PRINT \"HI THERE\"\\n",
        "--type",
        "RUN\\n",
        "--until-text",
        "HI THERE",
        "--no-screen",
    ]);
    assert!(ok, "the text is on screen, so the wait is satisfied: {out}");

    // A program that never returns to the input loop never goes idle.
    let (out, ok) = run(&[
        "run",
        "--type",
        "10 GOTO 10\\n",
        "--type",
        "RUN\\n",
        "--until",
        "idle",
        "--timeout-ms",
        "200",
        "--no-screen",
    ]);
    assert!(!ok, "an expired wait must fail the command: {out}");
    assert!(
        out.contains("timeout"),
        "and must say which way it ended: {out}"
    );
}

/// `--until-pc` waits for an address, and needs no separate `--until pc`.
///
/// `until:"pc"` without an address is an error inside the agent, so the address implies
/// the condition. `002B` is in the ROM's input loop, which a booted machine reaches at
/// once; a program counter it never reaches must time out instead.
#[test]
fn an_address_is_waited_for_and_a_missed_one_times_out() {
    let (out, ok) = run(&[
        "run",
        "--until-pc",
        "0x002B",
        "--timeout-ms",
        "3000",
        "--no-screen",
    ]);
    assert!(ok, "the input loop is reached on any boot: {out}");

    let (out, ok) = run(&[
        "run",
        "--until-pc",
        "0x0000",
        "--timeout-ms",
        "500",
        "--no-screen",
    ]);
    assert!(
        !ok,
        "0000 is only executed at reset, so waiting for it after boot must expire: {out}"
    );
}

/// An unknown condition is rejected by the agent, which owns the list.
///
/// The CLI deliberately keeps no second copy of the accepted words, so this is the
/// guard that passing them straight through still reports something useful.
#[test]
fn an_unknown_until_says_what_is_accepted() {
    let (out, ok) = run(&["run", "--until", "wibble", "--no-screen"]);
    assert!(!ok, "a bad condition is an error: {out}");
    assert!(out.contains("idle"), "and lists the real ones: {out}");
}
