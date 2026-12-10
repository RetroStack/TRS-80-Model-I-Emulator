//! Naming an operating system instead of finding a file.
//!
//! No real disk image is used here. Every one of these is about *resolution* — which
//! name maps to which file, what happens when it is not there, and which flag
//! combinations contradict each other — so a few bytes in a correctly-named file is
//! enough, and the suite stays runnable with no third-party software present.
//!
//! Booting a real system by name is checked by hand and recorded in the README; the
//! images are not redistributable and cannot live here.

use std::path::PathBuf;
use std::process::Command;

mod common;
use common::{binary, hermetic, Scratch};

/// Run with the search path pointed somewhere known, so nothing on the developer's
/// machine can make a test pass.
fn trs80(dir: &str, args: &[&str]) -> (String, bool) {
    let out = Command::new(binary())
        .args(hermetic(args))
        .env("TRS80_DISK_DIR", dir)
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

/// A file with the catalogue's name for a system, which is all resolution looks at.
fn place(s: &Scratch, filename: &str) -> PathBuf {
    let p = s.join(filename);
    // A JV1 is bare sector data, so 35 tracks of ten 256-byte sectors of format filler
    // is a real, if empty, disk — enough for `dos add` to parse.
    std::fs::write(&p, vec![0xE5u8; 35 * 10 * 256]).unwrap();
    p
}

/// The listing names every system, and says which are here.
#[test]
fn dos_list_says_what_is_here_and_what_is_not() {
    let s = Scratch::new("dos", "list");
    let (before, ok) = trs80(s.path().to_str().unwrap(), &["dos", "list"]);
    assert!(ok, "{before}");
    for name in ["ldos", "trsdos23", "newdos80"] {
        assert!(
            before.contains(name),
            "{name} missing from the listing:\n{before}"
        );
    }
    assert!(before.contains("missing"), "{before}");
    // A missing entry has to say where to get it, or the listing is a dead end.
    assert!(before.contains("https://"), "{before}");

    place(&s, "ldos-5.3.1.dsk");
    let (after, _) = trs80(s.path().to_str().unwrap(), &["dos", "list"]);
    assert!(after.contains("here"), "{after}");
}

/// `dos where` names the directories, in the order they are tried.
#[test]
fn dos_where_names_the_search_path() {
    let s = Scratch::new("dos", "where");
    place(&s, "trsdos-2.3.dsk");

    let (out, ok) = trs80(s.path().to_str().unwrap(), &["dos", "where"]);
    assert!(ok, "{out}");
    assert!(out.contains(s.path().to_str().unwrap()), "{out}");
    // `./disks` is always the last resort, so the feature works unconfigured.
    assert!(out.contains("disks"), "{out}");
    assert!(out.contains("trsdos23"), "{out}");
    assert!(out.contains("TRS80_DISK_DIR"), "{out}");
}

/// `dos add` renames an image to the catalogue's name, so resolution can find it.
///
/// The archives disagree about what these files are called — one TRSDOS image travels as
/// `XENOS_trsdos-drive0.DSK` — so the catalogue fixes one name and this is what puts a
/// file under it.
#[test]
fn dos_add_takes_an_image_under_whatever_name_it_arrived_with() {
    let s = Scratch::new("dos", "add");
    let odd = s.join("XENOS_trsdos-drive0.DSK");
    std::fs::write(&odd, vec![0xE5u8; 35 * 10 * 256]).unwrap();

    let (out, ok) = trs80(
        s.path().to_str().unwrap(),
        &["dos", "add", "trsdos23", odd.to_str().unwrap()],
    );
    assert!(ok, "{out}");
    assert!(s.join("trsdos-2.3.dsk").is_file(), "{out}");
    // It reports what it parsed, so a file that is not a disk is caught now.
    assert!(out.contains("JV1"), "{out}");

    // And it will not silently replace one.
    let (again, ok) = trs80(
        s.path().to_str().unwrap(),
        &["dos", "add", "trsdos23", odd.to_str().unwrap()],
    );
    assert!(!ok, "a second add overwrote without asking:\n{again}");
    assert!(again.contains("--force"), "{again}");
}

/// Something that is not a disk is refused when it is added, not when it fails to boot.
#[test]
fn dos_add_refuses_a_file_that_is_not_a_disk() {
    let s = Scratch::new("dos", "notadisk");
    let junk = s.join("junk.bin");
    std::fs::write(&junk, b"this is not a floppy").unwrap();

    let (out, ok) = trs80(
        s.path().to_str().unwrap(),
        &["dos", "add", "ldos", junk.to_str().unwrap()],
    );
    assert!(!ok, "{out}");
    assert!(!s.join("ldos-5.3.1.dsk").exists(), "{out}");
}

/// A name this build does not know lists the ones it does.
#[test]
fn an_unknown_system_lists_the_known_ones() {
    let s = Scratch::new("dos", "unknown");
    let (out, ok) = trs80(
        s.path().to_str().unwrap(),
        &["run", "--dos", "cpm", "--ms", "100"],
    );
    assert!(!ok, "{out}");
    assert!(out.contains("unknown operating system"), "{out}");
    assert!(out.contains("ldos"), "{out}");
}

/// A known system with no image says how to get one, and where to put it.
///
/// A refusal that does not name the directory it searched leaves nowhere to put the
/// file, which is the whole difference between a dead end and an instruction.
#[test]
fn a_missing_image_says_how_to_get_it() {
    let s = Scratch::new("dos", "missing");
    let (out, ok) = trs80(
        s.path().to_str().unwrap(),
        &["run", "--dos", "ldos", "--ms", "100"],
    );
    assert!(!ok, "{out}");
    assert!(out.contains("dos fetch ldos"), "{out}");
    assert!(out.contains("ldos-5.3.1.dsk"), "{out}");
    assert!(out.contains(s.path().to_str().unwrap()), "{out}");
}

/// `--dos` and `--disk0` are the same slot, so asking for both is a question, not a
/// preference to resolve silently.
#[test]
fn naming_a_system_and_a_path_for_drive_zero_is_refused() {
    let s = Scratch::new("dos", "conflict");
    let img = place(&s, "ldos-5.3.1.dsk");

    let (out, ok) = trs80(
        s.path().to_str().unwrap(),
        &[
            "run",
            "--dos",
            "ldos",
            "--disk0",
            img.to_str().unwrap(),
            "--ms",
            "100",
        ],
    );
    assert!(!ok, "{out}");
    assert!(out.contains("both fill drive 0"), "{out}");
}

/// `--ei false` contradicts `--dos`, and the refusal names the flag that was typed.
#[test]
fn a_system_needs_somewhere_to_put_the_controller() {
    let s = Scratch::new("dos", "noei");
    place(&s, "ldos-5.3.1.dsk");

    let (out, ok) = trs80(
        s.path().to_str().unwrap(),
        &["run", "--dos", "ldos", "--ei", "false", "--ms", "100"],
    );
    assert!(!ok, "{out}");
    // Not `--disk0..3`: the user never typed that, and sending them to look for it
    // would be worse than saying nothing.
    assert!(out.contains("--dos"), "{out}");
    assert!(out.contains("Expansion Interface"), "{out}");
}

/// With no downloader on PATH, `dos fetch` becomes the instructions for doing it by hand.
///
/// This is also how the test suite stays offline: CI never reaches the network, and the
/// interesting behaviour — that a machine without curl is redirected rather than left
/// with an error — is the one worth pinning anyway.
///
/// Not on Windows, where an empty `PATH` hides nothing: a program is looked for in the
/// system directory before `PATH` is consulted, and `curl.exe` and `powershell.exe` both
/// live there. The test ran there anyway, found curl, downloaded LDOS from the network
/// and failed on the first assertion. Nothing a test can set makes Windows forget where
/// its own tools are, and the redirect itself is the same code on every platform.
#[cfg(not(windows))]
#[test]
fn fetch_without_a_downloader_says_how_to_do_it_by_hand() {
    let s = Scratch::new("dos", "nofetch");
    let out = Command::new(binary())
        .args(["dos", "fetch", "ldos"])
        .env("TRS80_DISK_DIR", s.path().to_str().unwrap())
        // Nothing findable, so curl, wget and PowerShell are all absent.
        .env("PATH", "")
        .output()
        .expect("the trs80 binary runs");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    assert!(!out.status.success(), "{text}");
    // The URL, the digest and the command that finishes the job.
    assert!(text.contains("tim-mann.org"), "{text}");
    assert!(text.contains("89600"), "{text}");
    assert!(text.contains("dos add ldos"), "{text}");
    // And it says which member to take out, because this one arrives zipped.
    assert!(text.contains("ld1-531.dsk"), "{text}");
}

/// An unknown name is refused before anything is downloaded.
#[test]
fn fetch_refuses_a_name_it_does_not_know() {
    let s = Scratch::new("dos", "fetchunknown");
    let (out, ok) = trs80(s.path().to_str().unwrap(), &["dos", "fetch", "cpm"]);
    assert!(!ok, "{out}");
    assert!(out.contains("unknown operating system"), "{out}");
}

/// `dos fetch` will not quietly replace an image that is already there.
#[test]
fn fetch_refuses_to_replace_an_image_without_being_told() {
    let s = Scratch::new("dos", "fetchexists");
    place(&s, "ldos-5.3.1.dsk");
    let (out, ok) = trs80(s.path().to_str().unwrap(), &["dos", "fetch", "ldos"]);
    assert!(!ok, "{out}");
    assert!(out.contains("--force"), "{out}");
}

/// `--disk-dir` is tried before the environment, so a one-off run can point elsewhere.
#[test]
fn an_explicit_directory_comes_first() {
    let env_dir = Scratch::new("dos", "envdir");
    let flag_dir = Scratch::new("dos", "flagdir");
    place(&flag_dir, "ldos-5.3.1.dsk");

    // The image is only in the flag's directory, so resolution can only succeed if the
    // flag is searched at all.
    let (out, ok) = trs80(
        env_dir.path().to_str().unwrap(),
        &[
            "dos",
            "where",
            "--disk-dir",
            flag_dir.path().to_str().unwrap(),
        ],
    );
    assert!(ok, "{out}");
    let first = out
        .find(flag_dir.path().to_str().unwrap())
        .expect("flag dir listed");
    let second = out
        .find(env_dir.path().to_str().unwrap())
        .expect("env dir listed");
    assert!(
        first < second,
        "the flag's directory is not searched first:\n{out}"
    );
}

/// A disk folder saved in a settings file is searched, as `--dos` and the window search it,
/// and `where` says which file it came from. `dos` read only the flag and the environment,
/// so `dos where` could not explain what `--dos` found.
#[test]
fn a_saved_disk_folder_is_searched_and_named() {
    let s = Scratch::new("dos", "saved");
    let saved = s.join("saved");
    let elsewhere = s.join("env");
    std::fs::create_dir_all(&saved).unwrap();
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(saved.join("ldos-5.3.1.dsk"), vec![0xE5u8; 35 * 10 * 256]).unwrap();
    let config = s.write(
        "trs80.toml",
        format!("[folders]\ndisk_dir = '{}'\n", saved.display()).as_bytes(),
    );
    let config = config.to_str().unwrap();
    let env = elsewhere.to_str().unwrap();

    let (out, ok) = trs80(env, &["dos", "where", "--config", config]);
    assert!(ok, "{out}");
    assert!(out.contains(&saved.display().to_string()), "{out}");
    assert!(out.contains("saved in"), "{out}");
    assert!(out.contains("--disk-dir"), "{out}");

    let ldos = |out: &str| {
        out.lines()
            .find(|l| l.trim_start().starts_with("ldos"))
            .unwrap_or_default()
            .to_string()
    };
    let (out, ok) = trs80(env, &["dos", "list", "--config", config]);
    assert!(ok, "{out}");
    assert!(ldos(&out).contains("here"), "{out}");
    let (out, ok) = trs80(env, &["dos", "list"]);
    assert!(ok, "{out}");
    assert!(
        ldos(&out).contains("missing"),
        "--no-config still searched it:\n{out}"
    );
}

/// An image that is not the catalogued one is still copied, and said to be different:
/// `--dos` boots it with what is known about the catalogued one.
#[test]
fn adding_an_image_that_is_not_the_catalogued_one_says_so() {
    let s = Scratch::new("dos", "add-other");
    let image = place(&s, "other.dsk");
    let disks = s.join("disks");
    std::fs::create_dir_all(&disks).unwrap();
    let (out, ok) = trs80(
        disks.to_str().unwrap(),
        &["dos", "add", "ldos", image.to_str().unwrap()],
    );
    assert!(ok, "{out}");
    assert!(out.contains("not the catalogued image"), "{out}");
    assert!(out.contains("expected") && out.contains("got"), "{out}");
    assert!(disks.join("ldos-5.3.1.dsk").is_file(), "not copied:\n{out}");
}
