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

fn binary() -> PathBuf {
    let mut p = std::env::current_exe().expect("test binary path");
    p.pop();
    if p.ends_with("deps") {
        p.pop();
    }
    p.push(if cfg!(windows) { "trs80.exe" } else { "trs80" });
    p
}

fn scratch(name: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("trs80-blank-{}-{name}.dsk", std::process::id()));
    let _ = std::fs::remove_file(&p);
    p
}

fn trs80(args: &[&str]) -> String {
    let out = Command::new(binary())
        .args(args)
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
