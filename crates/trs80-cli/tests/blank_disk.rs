//! What a freshly formatted disk can and cannot do.
//!
//! A review reported that "SAVE to a mounted disk answers DISK I/O ERROR" and filed it
//! as undiagnosed, guessing at the write-protect flag. These tests are the reproducer
//! that was missing, and what they establish is that the reported symptom cannot come
//! from this configuration at all.
//!
//! `trs80 disk new` writes a formatted *surface*: address marks, gaps and CRCs, and no
//! filesystem. This repository contains no TRSDOS filesystem code anywhere — no GAT, no
//! HIT, no directory entries — by design, because the way you get one is to `FORMAT`
//! from inside the emulated DOS, exactly as on real hardware. A DOS refusing to write
//! to a blank surface is correct behaviour rather than a bug.
//!
//! Reproducing the *reported* error needs a real system disk, which is not
//! redistributable. `crates/trs80-core/tests/real_disks.rs` is the harness for that,
//! gated on `TRS80_TEST_DISKS`:
//!
//! ```sh
//! TRS80_TEST_DISKS=~/disks cargo test -p trs80-core --test real_disks -- --nocapture
//! ```
//!
//! `real_system_disks_take_a_write` in that file boots each image, enters Disk BASIC,
//! saves a program, reloads it and asserts no error — which is the test that would
//! actually catch a broken disk write. It is unset here and in CI.

use std::path::PathBuf;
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

fn scratch(name: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("trs80-blank-{}-{name}.dsk", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p
}

fn trs80(args: &[&str]) -> String {
    let out = Command::new(binary())
        .args(hermetic(args))
        .output()
        .expect("the trs80 binary runs");
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// A blank disk is not bootable, and the machine does not quietly recover.
///
/// The Model I boot ROM reads track 0 sector 0 into `4200h` and jumps to it. There is no
/// signature check and no fallback — whatever is in that sector is executed. On a disk
/// that has been formatted and never had an operating system written to it, that is
/// 256 bytes of format filler, and the machine goes off into the weeds exactly as a real
/// one would.
///
/// This test used to assert the opposite, that the machine reached `MEM SIZE?`. That was
/// an artifact of filling formatted sectors with `00`, which the Z80 executes as 256
/// NOPs and falls out of the far end of. Filling with the byte a real format actually
/// writes removed the accident. `disk new` says "nothing will boot from this", and now
/// it means it.
#[test]
fn a_blank_disk_is_not_bootable() {
    let disk = scratch("boot");
    trs80(&["disk", "new", disk.to_str().unwrap()]);

    let screen = trs80(&["run", "--disk0", disk.to_str().unwrap(), "--ms", "5000"]);

    assert!(
        !screen.contains("MEM SIZE") && !screen.contains("READY"),
        "a blank disk reached BASIC, which means its boot sector was benign:\n{screen}"
    );
    let _ = std::fs::remove_file(&disk);
}

/// `SAVE` on a stock Level II machine is `?L3 ERROR`, not a disk error.
///
/// **This is the answer to the DISK I/O ERROR report.** `SAVE` is a Disk BASIC command.
/// Level II does not have it and says so with "Level 3 required" — a language error,
/// nothing to do with any disk. Only booting a DOS adds the command, and a blank surface
/// has no DOS to boot, so the configuration in the report cannot produce the error it
/// reports.
///
/// No disk is mounted here, because fitting a controller commits the machine to booting
/// from a disk and a blank one is not bootable. That does not weaken the test: the point
/// is that the command does not exist in this BASIC, which is a property of the ROM.
#[test]
fn save_on_level_two_is_a_language_error_not_a_disk_error() {
    let screen = trs80(&[
        "run",
        "--type",
        "10 X=42\n",
        "--type",
        "SAVE\"X\"\n",
        "--ms",
        "20000",
    ]);

    assert!(
        screen.contains("L3 ERROR"),
        "expected the Disk-BASIC-required error:\n{screen}"
    );
    assert!(
        !screen.contains("DISK I/O"),
        "a disk error appeared with no disk in the machine:\n{screen}"
    );
}

/// Every axis of a layout is reachable, and what comes back is what was asked for.
#[test]
fn disk_new_can_name_the_whole_geometry() {
    let disk = scratch("geometry");
    let out = trs80(&[
        "disk",
        "new",
        disk.to_str().unwrap(),
        "--tracks",
        "40",
        "--sides",
        "2",
        "--format",
        "dmk",
    ]);
    assert!(out.contains("40 tracks"), "{out}");
    assert!(out.contains("2 sides"), "{out}");

    let info = trs80(&["disk", "info", disk.to_str().unwrap()]);
    assert!(info.contains("tracks       40"), "{info}");
    assert!(info.contains("sides        2"), "{info}");
    // 40 tracks x 2 sides x 10 sectors, and none of them lost to a short track.
    assert!(info.contains("sectors      800"), "{info}");
    let _ = std::fs::remove_file(&disk);
}

/// A disk that cannot physically exist is refused, and the refusal says what it found.
///
/// `format_track` pads to the track capacity and never checks it, so before this each of
/// these wrote an image with sectors landing on top of one another and every CRC
/// checking out.
#[test]
fn disk_new_refuses_a_geometry_that_cannot_be_written() {
    let disk = scratch("refuse");
    let bad = |extra: &[&str]| -> String {
        let mut args = vec!["disk", "new", disk.to_str().unwrap()];
        args.extend_from_slice(extra);
        trs80(&args)
    };

    assert!(bad(&["--sectors", "11"]).contains("a revolution holds"));
    assert!(bad(&["--sides", "3"]).contains("one head or two"));
    assert!(bad(&["--tracks", "0"]).contains("at least one track"));
    assert!(bad(&["--first-sector", "250", "--sectors", "10"]).contains("runs past 255"));

    assert!(!disk.exists(), "a refused geometry still wrote a file");
}

/// `disk new` says a blank disk has no filesystem, in the terms people hit it in.
///
/// The note used to talk only about booting, while the complaint that brings people
/// here is a DOS refusing to *write*.
#[test]
fn disk_new_says_what_a_blank_disk_cannot_do() {
    let disk = scratch("says");
    let out = trs80(&["disk", "new", disk.to_str().unwrap()]);

    assert!(out.contains("no directory"), "{out}");
    assert!(out.contains("FORMAT"), "{out}");
    let _ = std::fs::remove_file(&disk);
}

/// `disk new` makes the folder the new image goes into, as the window's blank disk does.
///
/// It wrote with `std::fs::write`, which does not, so a plausible path into a folder not
/// made yet came back as `os error 2`.
#[test]
fn disk_new_makes_the_folder_it_is_going_into() {
    let mut root = std::env::temp_dir();
    root.push(format!("trs80-blank-{}-room", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let disk = root.join("a").join("b").join("x.dsk");

    let out = trs80(&["disk", "new", disk.to_str().unwrap()]);
    assert!(disk.is_file(), "{out}");
    let _ = std::fs::remove_dir_all(&root);
}

/// `--force` replaces what is at the path; it does not write through a link to elsewhere.
///
/// `std::fs::write` opens and truncates whatever the name leads to, so a link left where
/// the image goes sent a blank surface over the file it pointed at — and a write that
/// failed half way left a truncated image. The write now goes through
/// `trs80_host::files::replace`, as the host's own image writes do.
#[cfg(unix)]
#[test]
fn disk_new_force_replaces_a_link_instead_of_writing_through_it() {
    let mut root = std::env::temp_dir();
    root.push(format!("trs80-blank-{}-link", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let victim = root.join("victim.txt");
    std::fs::write(&victim, "keep").unwrap();
    let disk = root.join("x.dsk");
    std::os::unix::fs::symlink(&victim, &disk).unwrap();

    let out = trs80(&["disk", "new", disk.to_str().unwrap(), "--force"]);
    assert_eq!(std::fs::read(&victim).unwrap(), b"keep", "{out}");
    let meta = std::fs::symlink_metadata(&disk).unwrap();
    assert!(
        meta.is_file(),
        "the link was not replaced by the image: {out}"
    );
    let _ = std::fs::remove_dir_all(&root);
}
