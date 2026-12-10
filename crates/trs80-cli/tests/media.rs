//! The media library, from the command line and through the agent.
//!
//! The library is one audited seam — `trs80_file kind:"media"` — that the window and the
//! browser view both call, so the interesting assertions are about what it *refuses*.
//! Selection is by a label the library's own scan produced, so a path in the request is
//! not a thing that exists; these pin that, and that a library nobody named is absent
//! rather than empty.

use std::path::Path;
use std::process::Command;

mod common;
use common::{binary, cmd_file, hermetic, Scratch};

/// Run with the media search path pointed somewhere known, so nothing on the
/// developer's machine can make a test pass.
fn trs80(dir: Option<&Path>, args: &[&str]) -> (String, bool) {
    let mut cmd = Command::new(binary());
    cmd.args(hermetic(args));
    match dir {
        Some(d) => {
            cmd.env("TRS80_MEDIA_DIR", d);
        }
        // Not merely unset: a `media` directory beside the test runner would otherwise
        // decide the answer.
        None => {
            cmd.env_remove("TRS80_MEDIA_DIR");
        }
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

/// A folder laid out the way a games repository is: containers two levels down.
fn games() -> Scratch {
    let s = Scratch::new("medialib", "games");
    s.write("pong/dist/pong.cmd", &cmd_file(0x7000, &[0xC9], 0x7000));
    s.write(
        "pong/src/pong.asm",
        b"    org 7000h\n    ret\n    end 7000h\n",
    );
    s.write("pong/dist/pong.bin", &[0xC9]);
    let mut cas = vec![0u8; 256];
    cas.push(0xA5);
    s.write("pong/dist/pong.cas", &cas);
    s
}

// ---- the command line ------------------------------------------------------------

#[test]
fn list_finds_the_containers_two_levels_down() {
    let g = games();
    let (text, ok) = trs80(Some(g.path()), &["media", "list"]);
    assert!(ok, "{text}");
    for name in [
        "pong/dist/pong.cmd",
        "pong/src/pong.asm",
        "pong/dist/pong.cas",
    ] {
        assert!(text.contains(name), "{name} missing from:\n{text}");
    }
}

/// A `.bin` is shown and refused rather than hidden, so the list matches the folder.
#[test]
fn a_raw_image_is_listed_with_the_reason_it_cannot_load() {
    let g = games();
    let (text, _) = trs80(Some(g.path()), &["media", "list"]);
    assert!(text.contains("pong/dist/pong.bin"), "{text}");
    assert!(text.contains("no load address"), "{text}");
}

/// The answer to "it found nothing" is the list of places it looked.
#[test]
fn where_names_every_directory_searched() {
    let g = games();
    let (text, ok) = trs80(Some(g.path()), &["media", "where"]);
    assert!(ok, "{text}");
    assert!(text.contains(g.path().to_str().unwrap()), "{text}");
    assert!(text.contains("4 file(s)"), "{text}");
    // And it distinguishes the other search path, which is the thing people confuse.
    assert!(text.contains("TRS80_DISK_DIR"), "{text}");
}

/// The flag reads the same on either side of the subcommand.
#[test]
fn the_directory_flag_works_in_both_positions() {
    let g = games();
    let dir = g.path().to_str().unwrap();
    let (before, ok1) = trs80(None, &["media", "--media-dir", dir, "list"]);
    let (after, ok2) = trs80(None, &["media", "list", "--media-dir", dir]);
    assert!(ok1 && ok2, "{before}\n{after}");
    assert_eq!(before, after);
}

// ---- the agent seam --------------------------------------------------------------

fn tool(dir: Option<&Path>, call: &str) -> (String, bool) {
    trs80(dir, &["tool", call])
}

/// With no library named, the op is absent — and says which flag would give it one.
///
/// This is the rule that keeps the sandbox honest: a stray `./media` in a working
/// directory must not silently become a folder a model can read files out of, so the
/// agent's library comes only from `--media-dir` or the environment variable.
#[test]
fn an_agent_with_no_library_named_is_told_how_to_get_one() {
    let (text, ok) = tool(None, r#"{"tool":"trs80_file","op":"list","kind":"media"}"#);
    assert!(!ok, "{text}");
    assert!(text.contains("--media-dir"), "{text}");
    assert!(text.contains("TRS80_MEDIA_DIR"), "{text}");
}

#[test]
fn an_agent_can_list_the_library() {
    let g = games();
    let (text, ok) = tool(
        Some(g.path()),
        r#"{"tool":"trs80_file","op":"list","kind":"media"}"#,
    );
    assert!(ok, "{text}");
    assert!(text.contains("pong/dist/pong.cas"), "{text}");
    assert!(text.contains("tape"), "{text}");
}

/// A tape reaches the deck, named only by its label.
#[test]
fn an_agent_can_load_a_tape_by_name() {
    let g = games();
    let (text, ok) = tool(
        Some(g.path()),
        r#"{"tool":"trs80_file","op":"load","kind":"media","name":"pong/dist/pong.cas"}"#,
    );
    assert!(ok, "{text}");
    assert!(text.contains("deck0"), "{text}");
    // One header, not two: the inner reply's body is used, not its whole text.
    assert_eq!(text.matches("ok t=").count(), 1, "{text}");
}

/// And a program reaches memory, with its entry point reported.
#[test]
fn an_agent_can_load_a_program_by_name() {
    let g = games();
    let (text, ok) = tool(
        Some(g.path()),
        r#"{"tool":"trs80_file","op":"load","kind":"media","name":"pong/dist/pong.cmd"}"#,
    );
    assert!(ok, "{text}");
    assert!(text.contains("entry=7000"), "{text}");
}

/// A path is not a label, however it is spelled.
///
/// `MediaLibrary::resolve` only answers for names its own scan produced, so there is
/// nothing to traverse out of — the refusal is "not in the library", not "denied".
#[test]
fn a_path_is_not_a_name_the_library_answers_to() {
    let g = games();
    for name in [
        "../../../etc/passwd",
        "/etc/passwd",
        "pong/dist/../../../../etc/passwd",
    ] {
        let call = format!(r#"{{"tool":"trs80_file","op":"load","kind":"media","name":"{name}"}}"#);
        let (text, ok) = tool(Some(g.path()), &call);
        assert!(!ok, "{name} was accepted:\n{text}");
        assert!(text.contains("not in the library"), "{name}: {text}");
    }
}

/// The one file in the folder that cannot be loaded says why, rather than failing oddly
/// somewhere deeper.
#[test]
fn a_raw_image_is_refused_with_its_reason() {
    let g = games();
    let (text, ok) = tool(
        Some(g.path()),
        r#"{"tool":"trs80_file","op":"load","kind":"media","name":"pong/dist/pong.bin"}"#,
    );
    assert!(!ok, "{text}");
    assert!(text.contains("no load address"), "{text}");
}

/// Loading by name needs a name.
#[test]
fn loading_without_a_name_says_where_to_get_one() {
    let g = games();
    let (text, ok) = tool(
        Some(g.path()),
        r#"{"tool":"trs80_file","op":"load","kind":"media"}"#,
    );
    assert!(!ok, "{text}");
    assert!(text.contains("list"), "{text}");
}

/// A `/CMD` segment with no RAM under it is reported, not silently dropped.
///
/// `write_bytes` goes through `poke`, which discards a write to absent RAM and says
/// nothing — so this used to report "loaded N bytes" for a program that was half
/// missing.
#[test]
fn a_segment_with_no_ram_under_it_is_reported() {
    let s = Scratch::new("medialib", "noram");
    // One segment inside 16K, one that needs 32K or more.
    let mut img = vec![0x01, 3, 0x00, 0x70, 0xC9];
    img.extend_from_slice(&[0x01, 5, 0x00, 0x90, 0x11, 0x22, 0x33]);
    img.extend_from_slice(&[0x02, 0x02, 0x00, 0x70]);
    s.write("split.cmd", &img);
    // By its full path: a relative `--load` means the working directory, not the file root.
    let split = s.path().join("split.cmd");
    let split = split.to_str().unwrap();

    let (text, ok) = trs80(
        Some(s.path()),
        &[
            "run",
            "--file-root",
            s.path().to_str().unwrap(),
            "--load",
            split,
            "--no-screen",
        ],
    );
    assert!(ok, "{text}");
    assert!(text.contains("9000-9002"), "{text}");
    assert!(text.contains("did not store"), "{text}");

    // And with the RAM fitted, it is quiet.
    let (text, ok) = trs80(
        Some(s.path()),
        &[
            "run",
            "--preset",
            "ei-48k",
            "--file-root",
            s.path().to_str().unwrap(),
            "--load",
            split,
            "--no-screen",
        ],
    );
    assert!(ok, "{text}");
    assert!(!text.contains("did not store"), "{text}");
}

/// A media folder saved in a settings file is the window's, so `media list` finds what is in
/// it and `media where` names it with the file. Neither read the settings at all.
#[test]
fn a_saved_media_folder_is_searched_and_named() {
    let s = Scratch::new("media", "saved");
    let saved = s.join("saved");
    s.write("saved/game.cmd", &cmd_file(0x7000, &[0xC9], 0x7000));
    let config = s.write(
        "trs80.toml",
        format!("[folders]\nmedia_dir = '{}'\n", saved.display()).as_bytes(),
    );
    let config = config.to_str().unwrap();
    let (out, ok) = trs80(None, &["media", "where", "--config", config]);
    assert!(ok, "{out}");
    assert!(out.contains(&saved.display().to_string()), "{out}");
    assert!(out.contains("saved in"), "{out}");
    let (out, ok) = trs80(None, &["media", "list", "--config", config]);
    assert!(ok, "{out}");
    assert!(out.contains("game.cmd"), "{out}");
}

/// `--media-dir` offers a library to the window, `serve`, `mcp` and `tool`. `run` shows none,
/// so it says the flag did nothing rather than taking it in silence.
#[test]
fn media_dir_on_run_says_it_does_nothing() {
    let (out, ok) = trs80(None, &["run", "--no-boot", "--media-dir", "/nowhere"]);
    assert!(ok, "{out}");
    assert!(out.contains("--media-dir does nothing"), "{out}");
}

/// A folder named with `--media-dir` that is not there is said, once: the library left it out
/// in silence, and a mistyped path gave an empty list.
#[test]
fn a_media_dir_that_is_not_there_is_said() {
    let (said, _) = trs80(
        None,
        &["media", "list", "--media-dir", "/no/such/folder/here"],
    );
    assert_eq!(
        said.matches("trs80: --media-dir /no/such/folder/here is not a folder")
            .count(),
        1,
        "{said}"
    );
}
