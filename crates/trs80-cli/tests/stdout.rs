//! When stdout carries data, it carries nothing else.
//!
//! `-` as an output path writes the bytes to stdout, and the subcommands printed their
//! summaries there first: `basic tokenize p.bas -o - > p.bin` produced a file that began
//! with English, and `asm x.asm --symbols -` printed a summary above the table.

use std::path::PathBuf;
use std::process::Command;

fn binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_trs80"))
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let mut p = std::env::temp_dir();
        p.push(format!("trs80-stdout-{}-{name}", std::process::id()));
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

/// Run the binary and return its stdout, failing the test if the command fails.
fn stdout_of(args: &[&str]) -> Vec<u8> {
    let out = Command::new(binary())
        .args(args)
        .output()
        .expect("the trs80 binary runs");
    assert!(
        out.status.success(),
        "{args:?} failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

#[test]
fn a_tokenised_program_on_stdout_is_only_the_program() {
    let s = Scratch::new("tokenize");
    let src = s.path("p.bas");
    let file = s.path("p.bin");
    std::fs::write(&src, "10 PRINT \"HI\"\n20 GOTO 10\n").unwrap();

    stdout_of(&[
        "basic",
        "tokenize",
        src.to_str().unwrap(),
        "-o",
        file.to_str().unwrap(),
    ]);
    let piped = stdout_of(&["basic", "tokenize", src.to_str().unwrap(), "-o", "-"]);

    assert_eq!(piped, std::fs::read(&file).unwrap());
}

#[test]
fn a_symbol_table_on_stdout_is_only_the_table() {
    let s = Scratch::new("symbols");
    let src = s.path("p.asm");
    let file = s.path("p.sym");
    std::fs::write(
        &src,
        "        ORG  7000H\nSTART   LD   A,1\n        RET\n        END  START\n",
    )
    .unwrap();

    stdout_of(&[
        "asm",
        src.to_str().unwrap(),
        "--symbols",
        file.to_str().unwrap(),
    ]);
    // With a file output beside it, whose "wrote" line must not land in the table either.
    let piped = stdout_of(&[
        "asm",
        src.to_str().unwrap(),
        "--symbols",
        "-",
        "--list",
        s.path("p.lst").to_str().unwrap(),
    ]);

    assert_eq!(piped, std::fs::read(&file).unwrap());
}

#[test]
fn a_screenshot_does_not_announce_itself_on_stdout() {
    let s = Scratch::new("png");
    let png = s.path("shot.png");

    let out = stdout_of(&[
        "run",
        "--no-config",
        "--no-screen",
        "--png",
        png.to_str().unwrap(),
    ]);

    assert!(png.exists(), "no screenshot was written");
    assert_eq!(String::from_utf8_lossy(&out), "", "stdout was not empty");
}

/// An address above FFFF is refused, not cut down to sixteen bits.
///
/// `--org 0x17D00` assembled at 7D00 and said nothing.
#[test]
fn an_origin_above_ffff_is_refused() {
    let s = Scratch::new("org");
    let src = s.path("p.asm");
    std::fs::write(&src, "        RET\n").unwrap();
    let out = Command::new(binary())
        .args(["asm", src.to_str().unwrap(), "--org", "0x17D00"])
        .output()
        .expect("the trs80 binary runs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "it assembled anyway: {stderr}");
    assert!(
        stderr.contains("0x17D00") && stderr.contains("FFFF"),
        "{stderr}"
    );
}

/// A tape name the machine cannot type is refused, not cut down to its low byte.
#[test]
fn a_tape_name_outside_ascii_is_refused() {
    let s = Scratch::new("name");
    let src = s.path("p.bas");
    std::fs::write(&src, "10 PRINT 1\n").unwrap();
    let out = Command::new(binary())
        .args([
            "basic",
            "tokenize",
            src.to_str().unwrap(),
            "-o",
            s.path("p.cas").to_str().unwrap(),
            "--name",
            "é",
        ])
        .output()
        .expect("the trs80 binary runs");
    assert!(
        !out.status.success(),
        "it wrote a tape named E9h: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// An `INCLUDE` that is not there says where `trs80 asm` looked and what the system said. Every
/// failure (missing, unreadable, a folder, not UTF-8) was one "cannot resolve INCLUDE".
#[test]
fn a_missing_include_says_where_it_looked_and_why() {
    let s = Scratch::new("include-missing");
    let src = s.path("main.asm");
    std::fs::write(&src, "        INCLUDE \"gone.asm\"\n").unwrap();
    let out = Command::new(binary())
        .args(["asm", src.to_str().unwrap()])
        .output()
        .expect("the trs80 binary runs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(
        stderr.contains("cannot resolve INCLUDE \"gone.asm\""),
        "{stderr}"
    );
    assert!(
        stderr.contains(&s.path("gone.asm").display().to_string()),
        "{stderr}"
    );
}

/// `trs80 asm` resolves `INCLUDE` beside the source, and its errors name the line as the
/// file has it: the source's own number after an include, and the included file's name and
/// number for a line in it. They were numbered by position in the spliced stream, so a
/// two-line include put every later error two lines too far down.
#[test]
fn errors_after_and_inside_an_include_name_the_right_line() {
    let s = Scratch::new("include");
    std::fs::write(s.path("lib.asm"), "        NOP\n        LD A,BAR\n").unwrap();
    let src = s.path("main.asm");
    std::fs::write(&src, "        INCLUDE \"lib.asm\"\n        LD A,FOO\n").unwrap();
    let out = Command::new(binary())
        .args(["asm", src.to_str().unwrap()])
        .output()
        .expect("the trs80 binary runs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(stderr.contains("lib.asm line 2, column"), "{stderr}");
    assert!(
        stderr
            .lines()
            .any(|l| l.starts_with("line 2, column") && l.contains("FOO")),
        "{stderr}"
    );
}
