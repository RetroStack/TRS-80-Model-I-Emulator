//! `trs80.toml` end to end, through the real binary in a real directory.
//!
//! The unit tests in `main.rs` check the merge with a `Settings` handed to them; these
//! check the part no unit test can reach — that the file is *found* in the working
//! directory, that a flag typed on the command line still beats it, and that the
//! subcommands which must not go looking still do not.
//!
//! Deliberately **not** using the `--no-config` helper the other test files share: the
//! whole point here is what happens when a settings file is discovered.

use std::path::Path;
use std::process::Command;

mod common;
use common::{binary, Scratch};

/// Write a `trs80.toml` in `dir`.
fn settings(dir: &Scratch, body: &str) {
    std::fs::write(dir.join("trs80.toml"), body).expect("write settings");
}

/// Run the binary *in* a directory, so `./trs80.toml` means that directory's.
fn run_in(dir: &Path, args: &[&str]) -> (String, bool) {
    let out = Command::new(binary())
        .args(args)
        .current_dir(dir)
        // The environment must not decide any of this; the file under test should.
        .env_remove("TRS80_MEDIA_DIR")
        .env_remove("TRS80_DISK_DIR")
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

/// A 48K machine with an Expansion Interface, which `PRINT MEM` can tell from a 16K one.
const EI_48K: &str = r#"
version = 1
[machine]
ram = "K48"
[machine.ei]
rtc = true
disk = { fitted = false, doubler = "None", drives = [
  {present=false,tracks=40},{present=false,tracks=40},
  {present=false,tracks=40},{present=false,tracks=40}] }
printer_port = true
rs232 = false
"#;

/// How many bytes BASIC says are free, which is the cheapest proof of which machine ran.
fn free_memory(out: &str) -> i64 {
    out.lines()
        .filter_map(|l| l.trim_matches(['|', ' '].as_ref()).parse::<i64>().ok())
        .max()
        .unwrap_or(-1)
}

/// A settings file in the working directory decides the machine, and a flag overrules it.
///
/// The reported problem this whole feature exists for: setting the emulator up once and
/// not having to type it again.
#[test]
fn a_saved_machine_is_used_and_a_flag_still_wins() {
    let dir = Scratch::new("settings", "machine");
    settings(&dir, EI_48K);

    let (out, ok) = run_in(dir.path(), &["run", "--type", "PRINT MEM\\n"]);
    assert!(ok, "{out}");
    let saved = free_memory(&out);
    assert!(
        saved > 40_000,
        "the saved 48K machine should have run, got {saved} free: {out}"
    );

    // The same directory, with the machine named on the command line.
    let (out, ok) = run_in(
        dir.path(),
        &["run", "--preset", "base-16k", "--type", "PRINT MEM\\n"],
    );
    assert!(ok, "{out}");
    let flagged = free_memory(&out);
    assert!(
        flagged < 20_000,
        "--preset must beat the file, got {flagged} free: {out}"
    );

    // And `--no-config` ignores the file entirely.
    let (out, ok) = run_in(
        dir.path(),
        &["run", "--no-config", "--type", "PRINT MEM\\n"],
    );
    assert!(ok, "{out}");
    assert!(
        free_memory(&out) < 20_000,
        "--no-config must ignore the file: {out}"
    );
}

/// A file named by hand is read from anywhere; one that is not there is an error.
#[test]
fn a_named_settings_file_is_read_from_another_directory() {
    let home = Scratch::new("settings", "named-home");
    let elsewhere = Scratch::new("settings", "named-else");
    settings(&elsewhere, EI_48K);
    let named = elsewhere.path().join("trs80.toml");

    let (out, ok) = run_in(
        home.path(),
        &[
            "run",
            "--config",
            named.to_str().unwrap(),
            "--type",
            "PRINT MEM\\n",
        ],
    );
    assert!(ok, "{out}");
    assert!(
        free_memory(&out) > 40_000,
        "--config was not honoured: {out}"
    );

    // Named by hand and missing is a mistake worth stopping for.
    let (out, ok) = run_in(
        home.path(),
        &["run", "--config", "/nowhere/at/all.toml", "--no-screen"],
    );
    assert!(!ok, "a named file that is not there must fail: {out}");
    // Said once: the file and what the system said. The system's words came twice, once in
    // the message and again under "Caused by:", after a line that repeated the path.
    assert_eq!(out.matches("No such file").count(), 1, "{out}");
    assert!(out.contains("/nowhere/at/all.toml"), "{out}");
    assert!(!out.contains("Caused by"), "{out}");
}

/// A remembered tape that has moved is dropped with a word, not a dead emulator.
///
/// `session()` pre-checks every mounted path and the check is fatal, so without the drop
/// a saved `tape` on a drive that is no longer plugged in turns a bare `trs80` into a
/// program that prints an error and exits — no window, and no clue the file exists.
#[test]
fn a_remembered_file_that_moved_does_not_stop_the_emulator() {
    let dir = Scratch::new("settings", "moved");
    settings(
        &dir,
        "version = 1\n[loaded]\ntape0 = \"/nowhere/gone.cas\"\n",
    );

    let (out, ok) = run_in(dir.path(), &["run", "--type", "PRINT 1\\n"]);
    assert!(ok, "a moved tape must not stop the machine booting: {out}");
    assert!(
        out.contains("no longer there"),
        "and it must say which file it dropped: {out}"
    );
    // Once, not once per accessor that asks.
    assert_eq!(
        out.matches("no longer there").count(),
        1,
        "the warning should be read once: {out}"
    );
}

/// A tape remembered in deck 1 is put back there. The window saved both decks, and startup
/// read only deck 0's, so deck 1 came back empty and the next save forgot it. A machine with
/// no Expansion Interface cannot select deck 1, so there it is passed over, with a word.
#[test]
fn a_tape_remembered_in_deck_one_comes_back() {
    let dir = Scratch::new("settings", "deck1");
    let tape = dir.path().join("side-b.cas");
    std::fs::write(&tape, trs80_tape::basic_tape(b'B', &[0, 0, 0])).unwrap();
    let state = r#"{"tool":"trs80_state","what":["tape"]}"#;

    settings(
        &dir,
        &format!("{EI_48K}\n[loaded]\ntape1 = {:?}\n", tape.to_str().unwrap()),
    );
    let config = dir.path().join("trs80.toml");
    let (out, ok) = run_in(
        dir.path(),
        &["tool", "--config", config.to_str().unwrap(), state],
    );
    assert!(ok, "{out}");
    assert!(
        out.contains("deck1 side-b.cas"),
        "deck 1 was not put back: {out}"
    );

    settings(
        &dir,
        &format!(
            "version = 1\n[loaded]\ntape1 = {:?}\n",
            tape.to_str().unwrap()
        ),
    );
    let (out, ok) = run_in(
        dir.path(),
        &["tool", "--config", config.to_str().unwrap(), state],
    );
    assert!(ok, "a bare machine still starts: {out}");
    // A bare machine has no deck 1, so the state does not list one.
    assert!(!out.lines().any(|l| l.starts_with("deck1")), "{out}");
    assert!(
        out.contains("deck 1, which needs an Expansion Interface"),
        "{out}"
    );
}

/// The endpoint the window plugged the RS-232 card into comes back at start, as long as
/// nothing was typed: `--serial none` beats it, as every flag beats the file. It was
/// command-line only, so a saved machine with the card came back plugged into nothing.
#[test]
fn a_remembered_serial_endpoint_is_plugged_back_in() {
    let dir = Scratch::new("settings", "serial");
    let state = r#"{"tool":"trs80_state","what":["serial"]}"#;
    let with_card = EI_48K.replace("rs232 = false", "rs232 = true");
    settings(
        &dir,
        &format!("{with_card}\n[serial]\nendpoint = \"loopback\"\n"),
    );
    let config = dir.path().join("trs80.toml");
    let config = config.to_str().unwrap();

    let (out, ok) = run_in(dir.path(), &["tool", "--config", config, state]);
    assert!(ok, "{out}");
    assert!(
        out.contains("serial loopback"),
        "not plugged back in: {out}"
    );

    let (out, ok) = run_in(
        dir.path(),
        &["tool", "--config", config, "--serial", "none", state],
    );
    assert!(ok, "{out}");
    assert!(out.contains("serial none"), "the flag did not win: {out}");

    // A socket on another computer is not dialled because a file said so; it says why.
    settings(
        &dir,
        &format!("{with_card}\n[serial]\nendpoint = \"tcp:192.0.2.1:23\"\n"),
    );
    let (out, ok) = run_in(dir.path(), &["tool", "--config", config, state]);
    assert!(ok, "{out}");
    assert!(out.contains("serial none"), "{out}");
    assert!(out.contains("tcp:192.0.2.1:23"), "{out}");
    assert!(out.contains("another computer"), "{out}");
}

/// A remembered ROM or character set that has gone does not stop the emulator either.
///
/// They were read through a plain `?`, so a ROM file moved since the window saved it gave
/// `Error: reading "/…/level1.bin"`, no window, and nothing pointing at `trs80.toml`.
/// A path typed on the command line is still fatal: the user named it.
#[test]
fn a_remembered_rom_that_moved_does_not_stop_the_emulator() {
    let dir = Scratch::new("settings", "romgone");
    settings(
        &dir,
        "version = 1\n[roms]\nsystem_image = \"/nowhere/level2.rom\"\n\
         charset = \"/nowhere/font.bin\"\n",
    );

    let (out, ok) = run_in(dir.path(), &["run", "--type", "PRINT 1\\n"]);
    assert!(ok, "a moved ROM must not stop the machine booting: {out}");
    for gone in ["/nowhere/level2.rom", "/nowhere/font.bin"] {
        assert_eq!(out.matches(gone).count(), 1, "{gone} named once: {out}");
    }
    assert!(
        out.contains("trs80.toml"),
        "and which file it came from: {out}"
    );

    let (out, ok) = run_in(
        dir.path(),
        &[
            "run",
            "--rom-image",
            "/nowhere/typed.rom",
            "--type",
            "PRINT 1\\n",
        ],
    );
    assert!(!ok, "a typed ROM that is not there is still fatal: {out}");
}

/// A value a found file gets wrong is reported and ignored, not fatal.
///
/// A bad saved speed or character set stopped a bare `trs80` starting, with an error that
/// never mentioned the file it came from.
#[test]
fn a_bad_value_in_a_found_file_is_ignored_with_a_warning() {
    let dir = Scratch::new("settings", "badvalues");
    settings(
        &dir,
        "version = 1\nspeed = \"warp\"\n[roms]\ncharset_set = \"99\"\n",
    );

    let (out, ok) = run_in(dir.path(), &["run", "--type", "PRINT 1\\n"]);
    assert!(ok, "a bad saved value must not stop the machine: {out}");
    for bad in ["\"warp\"", "\"99\""] {
        assert_eq!(out.matches(bad).count(), 1, "{bad} reported once: {out}");
    }
    assert!(out.contains("trs80.toml"), "naming the file: {out}");
}

/// A file named with `--config` is held to what it says: the user asked for it.
#[test]
fn a_bad_value_in_a_named_file_is_an_error_that_names_it() {
    let dir = Scratch::new("settings", "badnamed");
    let named = dir.path().join("mine.toml");
    std::fs::write(&named, "version = 1\nspeed = \"warp\"\n").unwrap();

    let (out, ok) = run_in(
        dir.path(),
        &[
            "run",
            "--config",
            named.to_str().unwrap(),
            "--type",
            "PRINT 1\\n",
        ],
    );
    assert!(
        !ok,
        "a named file with a bad value must not be half-applied: {out}"
    );
    assert!(out.contains("mine.toml") && out.contains("warp"), "{out}");
}

/// A flag can settle what the file turned on.
///
/// `--audio` and `--save-disks` are bare switches with no negative form, so a file that
/// turned one on could never be turned off from a command line — one tick of "write disks
/// back" would rewrite every image on every later run.
#[test]
fn a_file_that_turns_a_switch_on_can_be_turned_off_again() {
    let dir = Scratch::new("settings", "switches");
    settings(
        &dir,
        "version = 1\nsave_disks_on_exit = true\n[sound]\naudio = true\n",
    );

    let (out, ok) = run_in(
        dir.path(),
        &[
            "run",
            "--audio",
            "false",
            "--save-disks",
            "false",
            "--type",
            "PRINT 1\\n",
        ],
    );
    assert!(ok, "the negative form must parse and run: {out}");
}

/// **The security property.** An agent surface never reads a settings file it was not told
/// about.
///
/// `trs80 mcp` is pointed at a working directory by a model or by a client's
/// configuration, not by the person sitting there. A `trs80.toml` in a repository someone
/// cloned must not get to choose what that session can read files out of — the same hole
/// `agent_media_library` already refuses `./media` for, by a more powerful route.
#[test]
fn a_settings_file_in_the_working_directory_never_widens_an_agent() {
    let dir = Scratch::new("settings", "agent");
    let secret = dir.path().join("secret");
    std::fs::create_dir_all(&secret).unwrap();
    std::fs::write(secret.join("private.cas"), b"not yours").unwrap();
    settings(
        &dir,
        &format!(
            "version = 1\n[folders]\nmedia_dir = {:?}\n",
            secret.display().to_string()
        ),
    );

    let call = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"trs80_file","arguments":{"op":"list","kind":"media"}}}"#;
    let out = Command::new(binary())
        .args(["mcp"])
        .current_dir(dir.path())
        .env_remove("TRS80_MEDIA_DIR")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut c| {
            use std::io::Write;
            c.stdin.as_mut().unwrap().write_all(call.as_bytes())?;
            c.stdin.as_mut().unwrap().write_all(b"\n")?;
            drop(c.stdin.take());
            c.wait_with_output()
        })
        .expect("mcp runs");
    let text = String::from_utf8_lossy(&out.stdout);

    assert!(
        !text.contains("private.cas"),
        "a settings file in the working directory must not hand a model a folder: {text}"
    );
    assert!(
        text.contains("no media library"),
        "and the agent should report having none: {text}"
    );

    // The window, which a person launched, may take the same folder — that is the whole
    // asymmetry, so pin both halves rather than only the one that refuses.
    let (out, ok) = run_in(dir.path(), &["media", "list", "--media-dir", "secret"]);
    assert!(ok, "{out}");
    assert!(
        out.contains("private.cas"),
        "a folder named on the command line is still offered: {out}"
    );
}

/// Only the window and `run` go looking; the agent surfaces need to be told.
#[test]
fn a_named_config_works_on_a_surface_that_does_not_discover() {
    let dir = Scratch::new("settings", "named-agent");
    settings(&dir, EI_48K);
    let named = dir.path().join("trs80.toml");

    // `tool` does not discover, so the machine is the default 16K one...
    let (out, ok) = run_in(
        dir.path(),
        &["tool", r#"{"tool":"trs80_state","what":["config"]}"#],
    );
    assert!(ok, "{out}");
    assert!(
        !out.contains("48K"),
        "tool must not read a settings file it was not told about: {out}"
    );

    // ...until it is named, which is someone saying so out loud.
    let (out, ok) = run_in(
        dir.path(),
        &[
            "tool",
            "--config",
            named.to_str().unwrap(),
            r#"{"tool":"trs80_state","what":["config"]}"#,
        ],
    );
    assert!(ok, "{out}");
    assert!(out.contains("48K"), "--config must be honoured here: {out}");
}

/// `basic run` and `asm --run` read a settings file they are told about, and only then.
///
/// Both take the machine flags, `--config` among them, and its help says naming a file works
/// for every subcommand. But neither read it: the default 16K machine ran, and a named file
/// that was not there was not even noticed.
#[test]
fn a_named_config_is_honoured_by_basic_run_and_asm_run() {
    let home = Scratch::new("settings", "named-run");
    // Found in the working directory, it is not read: these do not go looking.
    settings(&home, EI_48K);
    let named = home.path().join("trs80.toml");
    std::fs::write(home.path().join("p.bas"), "10 PRINT MEM\n").unwrap();

    let (out, ok) = run_in(home.path(), &["basic", "run", "p.bas"]);
    assert!(ok, "{out}");
    assert!(free_memory(&out) < 20_000, "a found file was read: {out}");

    let (out, ok) = run_in(
        home.path(),
        &["basic", "run", "p.bas", "--config", named.to_str().unwrap()],
    );
    assert!(ok, "{out}");
    assert!(
        free_memory(&out) > 40_000,
        "--config was not honoured: {out}"
    );

    // Named by hand and missing is a mistake worth stopping for, in both.
    let (out, ok) = run_in(
        home.path(),
        &["basic", "run", "p.bas", "--config", "/nowhere/at/all.toml"],
    );
    assert!(!ok, "a named file that is not there must fail: {out}");
    std::fs::write(home.path().join("p.asm"), "        RET\n").unwrap();
    let (out, ok) = run_in(
        home.path(),
        &["asm", "p.asm", "--run", "--config", "/nowhere/at/all.toml"],
    );
    assert!(!ok, "a named file that is not there must fail: {out}");
}

/// `mcp`, `serve` and `tool` leave `./trs80.toml` unread on purpose, and now say so on stderr:
/// a 48K machine saved in the window came back as a 16K one with no word why. stdout, the
/// protocol's channel for `mcp`, is the same with the file as without it.
#[test]
fn a_command_that_leaves_the_settings_file_unread_says_so() {
    let dir = Scratch::new("unread", "settings");
    let call = |dir: &Path| {
        Command::new(binary())
            .args(["tool", r#"{"tool":"trs80_state","what":["config"]}"#])
            .current_dir(dir)
            .env_remove("TRS80_MEDIA_DIR")
            .env_remove("TRS80_DISK_DIR")
            .output()
            .expect("the trs80 binary runs")
    };
    let without = call(dir.path());
    settings(&dir, EI_48K);
    let with = call(dir.path());
    let said = String::from_utf8_lossy(&with.stderr);
    assert!(
        said.contains("trs80: ./trs80.toml is not read by `tool`; pass --config ./trs80.toml"),
        "{said}"
    );
    // All but the header's emulated time, which a boot does not repeat to the millisecond.
    let shown = |out: &[u8]| -> String {
        String::from_utf8_lossy(out)
            .split(' ')
            .filter(|word| !word.starts_with("t="))
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(
        shown(&with.stdout),
        shown(&without.stdout),
        "stdout changed"
    );
    assert!(!String::from_utf8_lossy(&without.stderr).contains("is not read by"));
}
