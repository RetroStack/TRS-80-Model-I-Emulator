//! `trs80 doctor`: one read-only report of what this computer gives the emulator.
//!
//! "Which settings file? Which downloader? Can the chat keep a key?" had no single answer;
//! the probes existed, but only inside the features that used them.

use std::process::Command;

mod common;
use common::Scratch;

fn doctor_in(dir: &std::path::Path, args: &[&str]) -> (String, bool) {
    let out = Command::new(env!("CARGO_BIN_EXE_trs80"))
        .arg("doctor")
        .args(args)
        .current_dir(dir)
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

#[test]
fn every_section_is_reported_and_nothing_is_written() {
    let dir = Scratch::new("doctor", "sections");
    let (out, ok) = doctor_in(dir.path(), &["--no-config"]);
    assert!(ok, "{out}");
    for heading in [
        "version",
        "settings",
        "folders",
        "downloads",
        "keys",
        "sound",
        "ROM",
    ] {
        assert!(
            out.lines().any(|l| l == heading),
            "no {heading} section:\n{out}"
        );
    }
    assert_eq!(
        std::fs::read_dir(dir.path()).unwrap().count(),
        0,
        "it wrote something here"
    );
}

/// A settings file that does not read is a finding, not a failure.
#[test]
fn a_broken_settings_file_is_reported_not_fatal() {
    let dir = Scratch::new("doctor", "broken");
    std::fs::write(dir.join("trs80.toml"), "version = 1\n[machine\n").unwrap();
    let (out, ok) = doctor_in(dir.path(), &[]);
    assert!(ok, "{out}");
    assert!(out.contains("trs80.toml could not be read"), "{out}");
}
