//! What survives the end of a session, driven through the real binary.
//!
//! This is the first test directory this crate has had. Its absence is why
//! `trs80 run --disk0 d.dsk` discarded every sector the machine wrote for as long as it
//! did: the in-file tests here are all clap argument-shape checks, and nothing anywhere
//! asserted that a subcommand persists anything.
//!
//! These run the compiled binary rather than calling into a library, because the bug
//! was never in the library — `DiskHost::flush` always worked. It was that no front end
//! called it, which only an end-to-end test can see.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Drive the FD1771 directly and write one sector.
///
/// A blank image has no operating system, so there is no `SAVE` to reach from BASIC —
/// the only way to dirty a mounted disk from the command line is to drive the
/// controller. Restore, set track and sector, Write Sector, then feed 256 bytes to the
/// data register as each DRQ comes up.
const WRITER_ASM: &str = "\
        ORG  7000H
        LD   A,1
        LD   (37E1H),A      ; select drive 0, which also starts the motor
        LD   BC,0
SPIN    DEC  BC             ; let the one-shot settle before talking to the chip
        LD   A,B
        OR   C
        JR   NZ,SPIN
        LD   A,03H          ; Restore
        LD   (37ECH),A
BUSY1   LD   A,(37ECH)
        AND  1              ; BUSY
        JR   NZ,BUSY1
        XOR  A
        LD   (37EDH),A      ; track 0
        LD   (37EEH),A      ; sector 0
        LD   A,0A0H         ; Write Sector
        LD   (37ECH),A
        LD   HL,8000H
        LD   B,0            ; 256 bytes
WR      LD   A,(37ECH)
        AND  2              ; DRQ
        JR   Z,WR
        LD   A,(HL)
        LD   (37EFH),A
        INC  HL
        DJNZ WR
BUSY2   LD   A,(37ECH)
        AND  1
        JR   NZ,BUSY2
        RET
";

fn binary() -> PathBuf {
    // The integration test binary lives in target/<profile>/deps.
    let mut p = std::env::current_exe().expect("test binary path");
    p.pop();
    if p.ends_with("deps") {
        p.pop();
    }
    p.push(if cfg!(windows) { "trs80.exe" } else { "trs80" });
    p
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let mut p = std::env::temp_dir();
        p.push(format!("trs80-persist-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("scratch directory");
        Scratch(p)
    }
    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(args: &[&str]) -> (String, bool) {
    let out = Command::new(binary())
        .args(args)
        .output()
        .expect("the trs80 binary runs");
    (
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.success(),
    )
}

/// Format a blank disk and an assembler source beside it, and return both paths.
fn scratch_disk(s: &Scratch) -> (PathBuf, PathBuf) {
    let disk = s.path("d.dsk");
    let asm = s.path("writer.asm");
    std::fs::write(&asm, WRITER_ASM).unwrap();
    let (_, ok) = run(&["disk", "new", disk.to_str().unwrap()]);
    assert!(ok, "disk new failed");
    (disk, asm)
}

fn dirty_it(disk: &Path, asm: &Path, extra: &[&str]) -> String {
    let mut args = vec![
        "run",
        "--disk0",
        disk.to_str().unwrap(),
        "--no-boot",
        "--load",
        asm.to_str().unwrap(),
        "--call",
        "0x7000",
        "--no-screen",
    ];
    args.extend_from_slice(extra);
    run(&args).0
}

/// Without the flag, the machine's writes are dropped — and the user is told.
///
/// The dropping is deliberate: the write overlay is what checkpoint restore relies on,
/// and a mounted image is not modified behind the user's back. The *silence* was the
/// bug. Being told is what turns lost work into a decision.
#[test]
fn writes_are_discarded_without_the_flag_but_not_silently() {
    let s = Scratch::new("warn");
    let (disk, asm) = scratch_disk(&s);
    let before = std::fs::read(&disk).unwrap();

    let stderr = dirty_it(&disk, &asm, &[]);

    assert_eq!(
        std::fs::read(&disk).unwrap(),
        before,
        "the image was written back without --save-disks"
    );
    assert!(
        stderr.contains("drive0") && stderr.contains("--save-disks"),
        "no warning named the drive and the flag. stderr:\n{stderr}"
    );
}

/// With the flag, the sector reaches the file.
#[test]
fn save_disks_writes_the_image_back() {
    let s = Scratch::new("save");
    let (disk, asm) = scratch_disk(&s);
    let before = std::fs::read(&disk).unwrap();

    let stderr = dirty_it(&disk, &asm, &["--save-disks"]);

    assert_ne!(
        std::fs::read(&disk).unwrap(),
        before,
        "--save-disks wrote nothing. stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("drive0 written back"),
        "the write-back went unreported. stderr:\n{stderr}"
    );
}

/// A disk nobody wrote to is neither rewritten nor complained about.
///
/// Re-encoding an untouched image would change its timestamp, and for a container that
/// can hold more than the source did it could change its bytes.
#[test]
fn a_clean_disk_is_left_alone_and_unremarked() {
    let s = Scratch::new("clean");
    let (disk, _) = scratch_disk(&s);
    let before = std::fs::read(&disk).unwrap();

    let (stderr, _) = run(&[
        "run",
        "--disk0",
        disk.to_str().unwrap(),
        "--save-disks",
        "--no-boot",
        "--no-screen",
    ]);

    assert_eq!(
        std::fs::read(&disk).unwrap(),
        before,
        "a clean disk changed"
    );
    assert!(
        !stderr.contains("written back") && !stderr.contains("discarded"),
        "a clean disk was remarked on. stderr:\n{stderr}"
    );
}
