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
        .args(hermetic(args))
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
        stderr.contains("drive 0") && stderr.contains("--save-disks"),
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
        stderr.contains("drive 0 written back"),
        "the write-back went unreported. stderr:\n{stderr}"
    );
}

/// `--record` captures a CSAVE, and the result is a tape the tooling can read.
///
/// The CLI was the only front end with no way to reach the recorder at all: the GUI has
/// an arm button and the agent has `op:"record"`, and `trs80 run` had neither. `--tape`
/// is not the other half of this — a deck holds no path to write back to, so playing and
/// recording are genuinely different things here, as they are on a real machine.
#[test]
fn record_captures_what_the_machine_writes() {
    let s = Scratch::new("record");
    let out = s.path("out.cas");

    let (stderr, ok) = run(&[
        "run",
        "--record",
        out.to_str().unwrap(),
        // `--type` does not add newlines, so the program and the command carry their own.
        "--type",
        "10 X=42\n",
        "--type",
        "CSAVE\"A\"\n",
        "--ms",
        "30000",
        "--no-screen",
    ]);
    assert!(ok, "the run failed. stderr:\n{stderr}");
    assert!(out.exists(), "no recording was written. stderr:\n{stderr}");

    // The strongest check available without decoding it here: hand it back to the tape
    // tooling and see the program come out.
    let info = Command::new(binary())
        .args(["tape", "info", out.to_str().unwrap()])
        .output()
        .expect("tape info runs");
    let text = String::from_utf8_lossy(&info.stdout);
    assert!(
        text.contains("BASIC program \"A\""),
        "the recording is not a readable tape:\n{text}"
    );
}

/// A recording that cannot be written says where it was going and why, and the run still
/// succeeds. It said "nothing recorded" for every failure, though the CSAVE had recorded,
/// which sent people looking for the wrong fault.
#[test]
fn a_recording_that_cannot_be_written_names_its_file() {
    let s = Scratch::new("record-nowhere");
    let out = s.path("no-such-folder").join("out.cas");

    let (stderr, ok) = run(&[
        "run",
        "--record",
        out.to_str().unwrap(),
        "--type",
        "10 X=42\n",
        "--type",
        "CSAVE\"A\"\n",
        "--ms",
        "30000",
        "--no-screen",
    ]);
    assert!(
        ok,
        "a recording that could not be saved failed the run:\n{stderr}"
    );
    assert!(stderr.contains(&out.display().to_string()), "{stderr}");
    assert!(stderr.contains("could not save the recording"), "{stderr}");
    assert!(!stderr.contains("nothing recorded"), "{stderr}");
}

/// A run that records nothing still succeeds.
///
/// `commit` refuses an empty capture, and letting that refusal out as an error would
/// mean `--record` turns any run where the machine happened not to touch the cassette
/// port into a failed command — unusable in a script that cannot know in advance.
#[test]
fn recording_nothing_is_a_warning_not_a_failure() {
    let s = Scratch::new("norecord");
    let out = s.path("empty.cas");

    let (stderr, ok) = run(&[
        "run",
        "--record",
        out.to_str().unwrap(),
        "--type",
        "PRINT 1\n",
        "--ms",
        "3000",
        "--no-screen",
    ]);

    assert!(ok, "an empty recording failed the run. stderr:\n{stderr}");
    assert!(
        stderr.contains("nothing recorded"),
        "the empty recording went unmentioned. stderr:\n{stderr}"
    );
    assert!(!out.exists(), "an empty recording wrote a file");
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

/// `basic run` keeps what `--record` captured.
///
/// It takes every machine flag, `--record` among them, and used to end with a bare
/// shutdown: the program saved itself to tape and the tape was never written.
#[test]
fn basic_run_keeps_its_recording() {
    let s = Scratch::new("basicrec");
    let src = s.path("p.bas");
    let out = s.path("out.cas");
    std::fs::write(&src, "10 X=42\n").unwrap();

    let (stderr, ok) = run(&[
        "basic",
        "run",
        src.to_str().unwrap(),
        "--record",
        out.to_str().unwrap(),
        "--type",
        "CSAVE\"A\"\n",
    ]);

    assert!(ok, "the run failed. stderr:\n{stderr}");
    assert!(out.exists(), "no recording was written. stderr:\n{stderr}");
    let info = Command::new(binary())
        .args(["tape", "info", out.to_str().unwrap()])
        .output()
        .expect("tape info runs");
    let text = String::from_utf8_lossy(&info.stdout);
    assert!(
        text.contains("BASIC program \"A\""),
        "the recording is not a readable tape:\n{text}"
    );
}

/// `asm --run` ends its session like every other subcommand that runs a machine.
///
/// It said nothing about a `--record` that caught nothing, because it never reached the
/// code that looks.
#[test]
fn asm_run_ends_its_session_properly() {
    let s = Scratch::new("asmrec");
    let src = s.path("p.asm");
    let out = s.path("out.cas");
    std::fs::write(
        &src,
        "        ORG  7000H\n        RET\n        END  7000H\n",
    )
    .unwrap();

    let (stderr, ok) = run(&[
        "asm",
        src.to_str().unwrap(),
        "--run",
        "--record",
        out.to_str().unwrap(),
    ]);

    assert!(ok, "the run failed. stderr:\n{stderr}");
    assert!(
        stderr.contains("nothing recorded"),
        "the session ended without its teardown. stderr:\n{stderr}"
    );
}

/// A `run` that fails part-way still keeps what it was asked to keep.
///
/// A failing step returned straight out of the function, past the teardown, so a tape
/// the machine had already written was lost along with the error.
#[test]
fn a_failed_run_still_keeps_its_recording() {
    let s = Scratch::new("failrec");
    let out = s.path("out.cas");

    let (stderr, ok) = run(&[
        "run",
        "--record",
        out.to_str().unwrap(),
        "--type",
        "10 X=42\n",
        "--type",
        "CSAVE\"A\"\n",
        "--ms",
        "30000",
        // Not an address, so this step fails after the tape is written.
        "--call",
        "nowhere",
        "--no-screen",
    ]);

    assert!(!ok, "a call to nowhere succeeded. stderr:\n{stderr}");
    assert!(
        out.exists(),
        "the recording was lost with the error. stderr:\n{stderr}"
    );
}

/// `trs80 serve` writes its disks back when it is stopped with Ctrl-C.
///
/// The server looped for as long as the process lived, and a signal ended the process
/// before the teardown after the loop could run: `--save-disks`, `--record` and
/// `--serial-log` did nothing, and a written-to disk was dropped without a word.
#[cfg(unix)]
#[test]
fn serve_ends_its_session_on_ctrl_c() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::Stdio;

    let s = Scratch::new("serve");
    let (disk, _) = scratch_disk(&s);
    let before = std::fs::read(&disk).unwrap();

    let mut child = Command::new(binary())
        .args(hermetic(&[
            "serve",
            "--bind",
            "127.0.0.1:0",
            "--no-boot",
            "--disk0",
            disk.to_str().unwrap(),
            "--save-disks",
        ]))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the trs80 binary runs");

    // The banner names the port the system picked.
    let mut banner = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut banner)
        .unwrap();
    let addr = banner
        .trim_start_matches("http://")
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_string();

    let post = |body: &str| -> String {
        let mut c = std::net::TcpStream::connect(&addr).expect("the server answers");
        write!(
            c,
            "POST /tool HTTP/1.1\r\nHost: {addr}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut out = String::new();
        let _ = c.read_to_string(&mut out);
        out
    };
    let source = WRITER_ASM.replace('\n', "\\n");
    let loaded = post(&format!(
        r#"{{"tool":"trs80_file","op":"load","kind":"asm","source":"{source}"}}"#
    ));
    assert!(loaded.contains("200 OK"), "the load failed:\n{loaded}");
    let called = post(r#"{"tool":"trs80_run","call":"0x7000"}"#);
    assert!(called.contains("200 OK"), "the call failed:\n{called}");

    let killed = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(killed.success());
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > std::time::Duration::from_secs(30) {
            let _ = child.kill();
            panic!("serve went on running after Ctrl-C");
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    let mut stderr = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut stderr)
        .unwrap();

    assert!(
        status.success(),
        "serve failed on Ctrl-C. stderr:\n{stderr}"
    );
    assert!(
        stderr.contains("drive 0 written back"),
        "the session ended without its teardown. stderr:\n{stderr}"
    );
    assert_ne!(
        std::fs::read(&disk).unwrap(),
        before,
        "the disk was not written back"
    );
}
