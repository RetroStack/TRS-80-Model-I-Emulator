//! Level I's tapes from the command line.
//!
//! 250 baud was offered as Level I's speed, but every tape the CLI wrote was framed as Level
//! II frames one, and Level II's frame at Level I's speed loads on neither machine. A Level I
//! tape, which has a frame of its own, was "not a known format". Now the writers refuse what
//! cannot load, and the readers name a Level I tape for what it is.

use std::process::{Command, Output};

mod common;
use common::Scratch;

fn trs80(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_trs80"))
        .args(args)
        .output()
        .expect("the trs80 binary runs")
}

#[test]
fn a_level_two_tape_at_level_one_speed_is_refused() {
    let s = Scratch::new("level1", "refused");
    std::fs::write(s.join("p.bas"), "10 PRINT \"HI\"\n").unwrap();
    std::fs::write(s.join("p.asm"), " ORG 7D00H\nGO RET\n END GO\n").unwrap();

    let basic = trs80(&[
        "basic",
        "tokenize",
        s.join("p.bas").to_str().unwrap(),
        "-o",
        s.join("p.cas").to_str().unwrap(),
        "--baud",
        "250",
    ]);
    let asm = trs80(&[
        "asm",
        s.join("p.asm").to_str().unwrap(),
        "-o",
        s.join("q.cas").to_str().unwrap(),
        "--baud",
        "250",
    ]);
    for (what, out) in [("basic tokenize", &basic), ("asm", &asm)] {
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success(),
            "{what} wrote a tape that loads nowhere"
        );
        assert!(said.contains("Level I"), "{what}: {said}");
    }
    assert!(!std::path::Path::new(s.join("p.cas").to_str().unwrap()).exists());
    assert!(!std::path::Path::new(s.join("q.cas").to_str().unwrap()).exists());

    // A file that is not a tape does not care what speed was said.
    let cmd = trs80(&[
        "asm",
        s.join("p.asm").to_str().unwrap(),
        "-o",
        s.join("p.cmd").to_str().unwrap(),
        "--baud",
        "250",
    ]);
    assert!(
        cmd.status.success(),
        "{}",
        String::from_utf8_lossy(&cmd.stderr)
    );
}

#[test]
fn a_level_one_tape_is_named_and_extracted() {
    let s = Scratch::new("level1", "named");
    let data: Vec<u8> = vec![0x0A, 0x00, b'P', b'R', b'.', b'4', b'2', 0x0D];
    std::fs::write(
        s.join("l1.cas"),
        trs80_tape::level1_tape(0x4200, &data).unwrap(),
    )
    .unwrap();

    let info = trs80(&[
        "tape",
        "info",
        s.join("l1.cas").to_str().unwrap(),
        "--baud",
        "250",
    ]);
    let said = String::from_utf8_lossy(&info.stdout);
    assert!(
        info.status.success(),
        "{}",
        String::from_utf8_lossy(&info.stderr)
    );
    assert!(
        said.contains("Level I program, 8 bytes at 4200-4207"),
        "{said}"
    );

    let out = trs80(&[
        "tape",
        "extract",
        s.join("l1.cas").to_str().unwrap(),
        "-o",
        s.join("l1.bin").to_str().unwrap(),
        "--baud",
        "250",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(std::fs::read(s.join("l1.bin")).unwrap(), data);

    let detok = trs80(&[
        "basic",
        "detokenize",
        s.join("l1.cas").to_str().unwrap(),
        "-o",
        "-",
        "--baud",
        "250",
    ]);
    let said = String::from_utf8_lossy(&detok.stderr);
    assert!(!detok.status.success());
    assert!(said.contains("Level I"), "{said}");
}
