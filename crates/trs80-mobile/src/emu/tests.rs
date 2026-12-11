use super::debug::groups_json;
use super::*;

fn temp_root(name: &str) -> PathBuf {
    crate::testutil::scratch("mobile", name)
}

/// With the printer capturing, what LPRINT printed can be read and cleared on a phone. The
/// phones could fit the printer and set it to capture, and then nothing showed what it
/// printed.
#[test]
fn what_the_printer_printed_can_be_read_and_cleared() {
    use crate::abi::{OP_CLEAR_PRINTOUT, TEXT_PRINTOUT};
    let mut cfg = MachineConfig::ei_48k();
    cfg.printer = trs80_core::PrinterConfig::Capture;
    if let Some(ei) = cfg.ei.as_mut() {
        ei.printer_port = true;
    }
    let mut e = Emu::new(cfg, temp_root("printout"), Look::default()).unwrap();
    for call in [
        r#"{"tool":"trs80_run","reset":"hard","until_text":"MEM SIZE"}"#,
        r#"{"tool":"trs80_key","text":"\n","until_text":"READY"}"#,
        r#"{"tool":"trs80_key","text":"LPRINT \"HELLO PRINTER\"\n","until_text":"READY"}"#,
    ] {
        e.ask(serde_json::from_str(call).unwrap());
    }
    let printout = |e: &Emu| -> serde_json::Value {
        serde_json::from_str::<serde_json::Value>(&e.details()).unwrap()["printout"].clone()
    };
    let mut held = 0;
    for _ in 0..200 {
        held = printout(&e)["held"].as_u64().unwrap_or(0);
        if held > 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(held > 0, "{}", printout(&e));
    assert_eq!(printout(&e)["capturing"], true);
    assert!(printout(&e)["line"].as_str().unwrap().contains("printed"));
    let text = e.readout(TEXT_PRINTOUT, 0, 0).unwrap();
    assert!(text.contains("HELLO PRINTER"), "{text}");
    assert_eq!(
        e.file_op(OP_CLEAR_PRINTOUT, 0, "").unwrap(),
        "printout cleared"
    );
    assert_eq!(e.readout(TEXT_PRINTOUT, 0, 0).unwrap(), "");
}

/// The debugger says when the processor is halted and how many audio frames were dropped,
/// and the diagnostics count them: both apps read the two every frame and showed neither,
/// so a halted program looked like a hung emulator and crackling had no number.
#[test]
fn the_debugger_says_halted_and_dropped_audio() {
    assert_eq!(Emu::condition(false, 0), None);
    let halted = Emu::condition(true, 0).unwrap();
    assert!(halted.starts_with("HALTED"), "{halted}");
    let dropped = Emu::condition(false, 3).unwrap();
    assert!(dropped.contains("3 audio frames dropped"), "{dropped}");
    assert!(Emu::condition(true, 1)
        .unwrap()
        .contains("; 1 audio frame dropped"));
    let e = emu("condition");
    let debug: serde_json::Value = serde_json::from_str(&e.debug_json()).unwrap();
    assert!(debug.get("condition").is_some(), "{debug}");
    assert!(
        e.diagnostics().contains("frames dropped"),
        "{}",
        e.diagnostics()
    );
}

/// A quick save an older build kept as `quick.snap` is moved to the name the apps now use,
/// `.state` as the desktop names one, when a machine starts. One already there is left alone.
#[test]
fn an_older_quick_save_is_moved_to_its_new_name() {
    let root = temp_root("quick-slot");
    std::fs::create_dir_all(root.join("saves")).unwrap();
    std::fs::write(root.join("saves/quick.snap"), b"older").unwrap();
    let emu = Emu::new(MachineConfig::base_16k(), root.clone(), Look::default()).unwrap();
    assert_eq!(std::fs::read(root.join(QUICK_SLOT)).unwrap(), b"older");
    assert!(!root.join("saves/quick.snap").exists());
    drop(emu);

    std::fs::write(root.join("saves/quick.snap"), b"stray").unwrap();
    let emu = Emu::new(MachineConfig::base_16k(), root.clone(), Look::default()).unwrap();
    assert_eq!(std::fs::read(root.join(QUICK_SLOT)).unwrap(), b"older");
    assert_eq!(
        std::fs::read(root.join("saves/quick.snap")).unwrap(),
        b"stray"
    );
    drop(emu);
    let _ = std::fs::remove_dir_all(&root);
}

/// A storage folder that cannot be read is not named by its sandbox path, which is no help
/// to anyone reading the message on a phone.
#[test]
fn unreadable_storage_is_not_named_by_its_path() {
    let gone = temp_root("storage-gone");
    let _ = std::fs::remove_dir_all(&gone);
    let emu = Emu::new(MachineConfig::base_16k(), gone.clone(), Look::default()).unwrap();
    let why = emu.resolve("game.dsk").unwrap_err();
    assert!(!why.contains(&*gone.to_string_lossy()), "{why}");
    assert!(
        why.starts_with("this app's storage could not be read"),
        "{why}"
    );
}

/// Each cell the readout sends says what a screen reader should, from the core: the apps
/// built it themselves, each in its own language.
#[test]
fn each_register_cell_comes_with_its_words() {
    let groups = groups_json(&trs80_core::Registers::default());
    let cells: Vec<&serde_json::Value> = groups
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|g| g["cells"].as_array().unwrap())
        .collect();
    assert!(!cells.is_empty());
    for c in cells {
        assert!(c["spoken"].as_str().is_some_and(|s| !s.is_empty()), "{c}");
    }
}

fn emu(name: &str) -> Emu {
    Emu::new(MachineConfig::base_16k(), temp_root(name), Look::default())
        .expect("a machine starts")
}

/// The tape in a deck says how the machine loads it. Both apps said SYSTEM for every
/// tape, which a BASIC program saved with CSAVE does not answer to.
#[test]
fn a_tape_in_a_deck_says_how_it_loads() {
    let root = temp_root("tape-hint");
    std::fs::create_dir_all(root.join("media")).unwrap();
    std::fs::write(
        root.join("media/prog.cas"),
        trs80_tape::basic_tape(b'A', &[0x00, 0x00]),
    )
    .unwrap();
    let emu = Emu::new(MachineConfig::base_16k(), root, Look::default()).unwrap();
    assert_eq!(emu.tape_hint(0), "", "an empty deck has nothing to say");
    emu.insert_tape(0, "media/prog.cas").unwrap();
    assert!(emu.tape_hint(0).contains("CLOAD"), "{}", emu.tape_hint(0));
}

/// A machine rebuilt by Apply, a preset or a store switch keeps the game pad and the
/// editor's breakpoint marks.
///
/// `reconfigure` built the new machine with a default pad and no marks, while the apps kept
/// drawing the old ones: a button labelled Z posted SPACE, and the breakpoint dots vanished,
/// though they are meant to outlast everything but opening another file.
#[test]
fn a_rebuilt_machine_keeps_the_pad_and_the_marks() {
    let mut emu = emu("rebuild-keeps");
    let pad = pad::Pad {
        on: true,
        opacity: 40,
        ..Default::default()
    };
    emu.set_pad(&pad.to_json());
    let before = emu.pad().to_json();
    emu.toggle_break(4);

    emu.reconfigure(MachineConfig::base_16k())
        .expect("it rebuilds");

    assert_eq!(
        emu.pad().to_json(),
        before,
        "the pad went back to its defaults"
    );
    let debug: serde_json::Value = serde_json::from_str(&emu.debug_json()).unwrap();
    assert_eq!(debug["breaks"], serde_json::json!([4]), "the marks went");
    assert_eq!(
        debug["live"], false,
        "nothing is armed in a machine just built"
    );
}

/// The media table the apps classify files by says what the host says.
///
/// Each app kept its own extension lists. They had drifted: a `.z80`, which the host loads
/// as assembly, showed "not a tape, disk or program", and a `.bas` offered "Load and start"
/// though BASIC only loads.
/// The phones' editors start where the assembler does: its default origin and the agent's
/// template, from here. Both apps hard-coded 0x7D00 and a copy of the template, and neither
/// could say where a source with no ORG would go.
#[test]
fn the_editor_starts_where_the_assembler_does() {
    let v: serde_json::Value = serde_json::from_str(&Emu::editor_json()).unwrap();
    assert_eq!(
        v["origin"].as_u64(),
        Some(u64::from(trs80_asm::Options::default().origin))
    );
    assert_eq!(v["template"].as_str(), Some(trs80_agent::asm::TEMPLATE));
    // What a source can be called, and what the template is called until it is saved: both
    // apps kept their own copies.
    let exts: Vec<&str> = v["extensions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e.as_str())
        .collect();
    assert_eq!(exts, trs80_host::media::SOURCE_EXTENSIONS);
    assert_eq!(v["name"].as_str(), Some("src/program.asm"));
}

#[test]
fn the_media_table_says_what_the_host_says() {
    let table: serde_json::Value =
        serde_json::from_str(&Emu::media_json()).expect("the table is JSON");
    assert_eq!(table["z80"]["kind"], "program");
    assert_eq!(table["z80"]["button"], "Load and start");
    assert_eq!(table["bas"]["button"], "Load");
    assert!(table["bas"]["hint"].as_str().unwrap().contains("RUN"));
    assert_eq!(table["jv3"]["kind"], "disk");
    assert_eq!(table["wav"]["kind"], "tape");
    assert_eq!(table["bin"]["kind"], "raw");
    assert!(table["bin"]["why_not"]
        .as_str()
        .unwrap()
        .contains("load address"));
    assert!(table.get("txt").is_none(), "only what the host reads");
}

/// What Setup inserts when the Expansion Interface or the controller is switched on makes
/// a machine the core accepts.
///
/// Both sheets built the interface by hand with `drives: []`, and a disk configuration has
/// exactly four drives with no default, so Apply was refused ("invalid length 0") from any
/// machine without an interface: 32K, 48K and every card were out of reach. Switching the
/// controller on fitted one with nowhere to put a disk.
#[test]
fn the_fittings_make_machines_the_core_accepts() {
    let fittings: serde_json::Value =
        serde_json::from_str(&Emu::fittings_json()).expect("the fittings are JSON");
    let mut machine = serde_json::to_value(MachineConfig::base_16k()).unwrap();

    machine["ei"] = fittings["ei"].clone();
    let with_ei = Emu::config_of_json(&machine.to_string()).expect("the interface fits");
    assert!(with_ei.has_ei());

    machine["ei"]["disk"]["fitted"] = true.into();
    machine["ei"]["disk"]["drives"] = fittings["drives"].clone();
    let with_disk = Emu::config_of_json(&machine.to_string()).expect("the controller fits");
    let drives = with_disk.ei.unwrap().disk.drives;
    assert_eq!(
        drives.iter().filter(|d| d.present).count(),
        2,
        "two drives to use"
    );
}

/// Starting a program jumps there and lets the machine go, and returns at once.
///
/// `start_at` went through the agent's `start` with no time limit, so the agent ran its
/// default ten emulated seconds flat out, on the calling thread (the phone's main one), even
/// with the machine paused: a game's first ten seconds flew by under a frozen screen, and a
/// paused machine stayed paused afterwards.
#[test]
fn starting_a_program_jumps_and_lets_go_at_once() {
    let mut emu = emu("start-at");
    emu.pause();
    emu.session
        .with(|c| c.machine.write_bytes(0x5200, &[0x18, 0xFE])); // JR $
    let cycles = emu.status().cycles;

    let started = std::time::Instant::now();
    emu.start_at(0x5200).expect("it starts");
    assert!(
        started.elapsed() < std::time::Duration::from_millis(500),
        "start_at ran the machine on the calling thread for {:?}",
        started.elapsed()
    );
    let ran = emu.status().cycles - cycles;
    assert!(
        ran < trs80_core::Machine::ms_to_cycles(1000.0),
        "{ran} cycles went by inside start_at"
    );
    assert!(
        !emu.session.with(|c| c.pacer.is_paused()),
        "a started program is running"
    );
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(
        emu.status().pc,
        0x5200,
        "and running the loop it was started at"
    );
}

/// The sandbox holds: a name that tries to walk out is refused, by this code rather
/// than by the operating system.
///
/// **The security property of the whole port.** Both platforms hand this object names
/// that came from a document picker, and the app's storage is the only place it has
/// any business reading. Relying on the sandbox to refuse would mean a permission
/// error that says nothing about what went wrong, and on a rooted or jailbroken device
/// would mean no refusal at all.
#[test]
fn a_name_cannot_walk_out_of_the_apps_storage() {
    let e = emu("sandbox");
    assert!(e.resolve("game.cas").is_ok(), "an ordinary name is fine");
    assert!(
        e.resolve("saves/../game.cas").is_ok(),
        "and one that walks out and back again still lands inside"
    );

    for bad in ["../secret.cas", "../../etc/passwd", "/etc/passwd"] {
        let got = e.resolve(bad);
        assert!(got.is_err(), "{bad} was allowed: {got:?}");
        assert!(
            got.unwrap_err().contains("outside") || bad.starts_with('/'),
            "{bad} should say why it was refused"
        );
    }
}

/// A fresh machine draws a picture, and the same picture twice costs nothing.
#[test]
fn a_frame_is_built_once_and_reused_until_something_moves() {
    let mut e = emu("frame");
    assert_eq!(e.frame().len(), FRAME_BYTES);
    let first = e.drawn;
    assert!(
        first.is_some(),
        "the first draw should have keyed the cache"
    );
    e.frame();
    assert_eq!(e.drawn, first, "nothing moved, so nothing was rebuilt");

    // A display toggle *must* invalidate it. The desktop window had this wrong: with
    // the cache keyed on video RAM alone, both toggles were dead at a READY prompt,
    // which is exactly where someone would be standing when they tried them.
    e.set_look(Look {
        green: true,
        scanlines: false,
    });
    e.frame();
    assert_ne!(e.drawn, first, "the tint did not rebuild the picture");
}

/// A key code that names nothing is refused rather than folded onto a neighbour.
#[test]
fn an_unknown_key_is_refused() {
    let e = emu("keys");
    assert!(
        e.key(0, true, keys::Source::Keyboard).is_ok(),
        "@ is a real key"
    );
    // Rows 3 and 7 are short on the real machine.
    assert!(e.key(30, true, keys::Source::Keyboard).is_err());
    assert!(e.key(200, true, keys::Source::Keyboard).is_err());
}

/// Pausing does not lose the speed the machine will come back at.
///
/// The slider and the pause button are separate controls, and a pause that dragged
/// the slider to zero would make resuming a two-step operation — which on a phone,
/// where the slider is small, is a real annoyance.
#[test]
fn a_pause_keeps_the_speed_it_will_resume_at() {
    let mut e = emu("speed");
    e.set_speed(4.0);
    e.pause();
    assert!(e.status().paused);
    e.resume();
    assert_eq!(e.status().speed, 4.0, "the pause ate the speed");

    // Max is expressed as zero, and is not remembered as a resume speed — resuming
    // from Max goes back to Max because the session keeps it, and the slider has its
    // own detent.
    e.set_speed(0.0);
    assert_eq!(e.status().speed, 0.0);
}

/// A recording is saved into the library under a name no file has, and never over one.
/// The recorder had no screen at all on either phone, and its save wrote over whatever
/// already had the name.
#[test]
fn a_recording_is_saved_into_the_library_and_never_over_a_file() {
    use trs80_core::CasEvent;
    let e = emu("record");
    let media = e.root.join("media");
    std::fs::create_dir_all(&media).unwrap();
    let cassette = |e: &Emu| -> serde_json::Value {
        serde_json::from_str::<serde_json::Value>(&e.details()).unwrap()["cassette"].clone()
    };
    let settled = |e: &Emu, ok: &dyn Fn(&serde_json::Value) -> bool| {
        for _ in 0..200 {
            if ok(&cassette(e)) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the details never got there: {}", cassette(e));
    };

    e.record(0);
    // What a CSAVE of a one-line BASIC program puts on the cassette port, as levels.
    let tape = trs80_tape::basic_tape(b'A', &[0x00, 0x1A, 0x2B, 0x00, 0x00, 0x00]);
    let g = trs80_tape::Geometry::BAUD_500;
    let pulses = trs80_tape::pulse::encode_bytes(&tape, &g, 10_000);
    let half = g.pulse_width / 2;
    let events: Vec<CasEvent> = pulses
        .instants
        .iter()
        .flat_map(|&t| {
            [
                CasEvent::Level {
                    cycle: t - half,
                    level: 1,
                },
                CasEvent::Level { cycle: t, level: 2 },
                CasEvent::Level {
                    cycle: t + half,
                    level: 0,
                },
            ]
        })
        .collect();
    e.session.with(move |c| c.tape.feed(&events, 0));
    settled(&e, &|c| c["unsavedTake"] == true);
    let c = cassette(&e);
    assert!(
        c["recordingLine"]
            .as_str()
            .unwrap()
            .contains("recording on deck 0"),
        "{c}"
    );
    assert_eq!(c["takeName"], "recording.cas");

    e.stop_recording();
    std::fs::write(media.join("recording.cas"), b"kept").unwrap();
    settled(&e, &|c| c["takeName"] == "recording 2.cas");
    let refused = e.save_tape("media/recording").unwrap_err();
    assert!(refused.contains("already there"), "{refused}");
    assert_eq!(std::fs::read(media.join("recording.cas")).unwrap(), b"kept");

    e.save_tape("media/prog").expect("saved");
    let saved = std::fs::read(media.join("prog.cas")).unwrap();
    assert!(
        matches!(
            trs80_tape::parse_tape(&saved),
            Some(trs80_tape::TapeFile::Basic { .. })
        ),
        "the take decodes as the program CSAVEd"
    );
    settled(&e, &|c| c["unsavedTake"] == false);
}

/// The media sheet can fill every drive the machine has and only those, write-protect a
/// disk, rewind a tape and make a blank disk. Its rows went into drive 0 and deck 0 alone,
/// it listed four drives on a two-drive machine, and none of the rest was offered.
#[test]
fn every_drive_there_is_can_be_filled_protected_and_blanked() {
    let e = Emu::new(
        MachineConfig::ei_48k_disk(),
        temp_root("drives"),
        Look::default(),
    )
    .unwrap();
    let media = e.root.join("media");
    std::fs::create_dir_all(&media).unwrap();
    let details =
        |e: &Emu| -> serde_json::Value { serde_json::from_str(&e.details()).unwrap() };
    let settled = |e: &Emu, ok: &dyn Fn(&serde_json::Value) -> bool| {
        for _ in 0..200 {
            if ok(&details(e)) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the details never got there: {}", details(e));
    };

    let d = details(&e);
    let present: Vec<bool> = d["disk"]["drives"]
        .as_array()
        .unwrap()
        .iter()
        .map(|drive| drive["present"] == true)
        .collect();
    assert_eq!(present, [true, true, false, false]);
    assert_eq!(d["disk"]["targets"].as_array().unwrap().len(), 2);
    assert_eq!(d["disk"]["insertSays"], "Insert in drive 0");
    assert_eq!(d["disk"]["blankName"], "blank.dsk");
    assert_eq!(
        d["cassette"]["targets"].as_array().unwrap().len(),
        2,
        "an EI selects deck 1"
    );

    e.new_blank_disk(0, "media/blank.dsk")
        .expect("a blank disk");
    assert!(media.join("blank.dsk").exists());
    let refused = e.new_blank_disk(1, "media/blank.dsk").unwrap_err();
    assert!(
        refused.contains("blank.dsk"),
        "never over a file already there: {refused}"
    );
    settled(&e, &|d| d["disk"]["insertSays"] == "Insert in drive 1");
    let d = details(&e);
    assert_eq!(
        d["disk"]["targets"][0]["says"],
        "Drive 0 — blank.dsk (swap)"
    );
    assert_eq!(d["disk"]["blankName"], "blank 2.dsk");

    e.protect_disk(0, true).unwrap();
    settled(&e, &|d| d["disk"]["drives"][0]["writeProtect"] == true);
    assert!(
        e.protect_disk(1, true).is_err(),
        "an empty drive has nothing to protect"
    );
    e.rewind_tape(0);

    let bare = emu("bare-decks");
    let d = details(&bare);
    assert_eq!(d["cassette"]["targets"].as_array().unwrap().len(), 1);
    assert_eq!(d["cassette"]["decks"][1]["usable"], false);
}

/// A disk whose file cannot be written stays write-protected. The protection could be taken
/// off, and the drive then took writes that could never be put back: the eject that tried
/// failed.
#[test]
fn a_read_only_disk_cannot_be_unprotected() {
    let e = Emu::new(
        MachineConfig::ei_48k_disk(),
        temp_root("read-only"),
        Look::default(),
    )
    .unwrap();
    std::fs::create_dir_all(e.root.join("media")).unwrap();
    e.new_blank_disk(0, "media/fixed.dsk")
        .expect("a blank disk");
    let file = e.root.join("media/fixed.dsk");
    let mut perms = std::fs::metadata(&file).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&file, perms).unwrap();
    let said = e
        .protect_disk(0, false)
        .expect_err("the protection came off a read-only file");
    assert!(said.contains("fixed.dsk"), "{said}");
    e.shutdown();
}

/// A paste says what it typed and what it left out, in the desktop's words, and nothing
/// typeable is refused rather than doing nothing without a word.
#[test]
fn a_paste_says_what_it_typed() {
    let e = emu("paste");
    assert_eq!(e.type_text("PRINT 1\r\n").unwrap(), "typing 8 characters");
    assert!(e
        .type_text("PRINT \u{20AC}")
        .unwrap()
        .contains("1 character has no key"));
    assert!(e.type_text("\u{20AC}").is_err());
}

/// The engine says which it is, and the diagnostics carry what a maintainer asks for
/// first, under a heading each, the same on both phones.
#[test]
fn the_engine_and_the_diagnostics_say_what_a_report_needs() {
    let about: serde_json::Value = serde_json::from_str(&Emu::about_json()).unwrap();
    for key in ["engine", "commit", "snapshot", "target", "report"] {
        assert!(about.get(key).is_some(), "{key} missing: {about}");
    }
    assert_eq!(about["engine"], env!("CARGO_PKG_VERSION"));
    assert!(
        about["report"].as_str().unwrap().ends_with("/issues"),
        "{about}"
    );
    let e = emu("diagnostics");
    let text = e.diagnostics();
    for heading in [
        "## engine",
        "## machine",
        "## media",
        "## running",
        "## sound",
    ] {
        assert!(text.contains(heading), "{heading} missing: {text}");
    }
    assert!(text.contains("16K"), "{text}");
    assert!(text.contains("drive 0: empty"), "{text}");
    assert!(text.contains("deck 0: empty"), "{text}");
    e.shutdown();
}

/// A state file that will not load says why in the agent's words: a newer build's by its
/// version, a tape as not a saved state. The phones decoded the whole file first, so both
/// came back as the codec's own text.
#[test]
fn a_state_file_that_will_not_load_says_why() {
    let mut e = emu("state-why");
    let root = e.root.clone();
    let mut newer = postcard::to_allocvec(&99u16).unwrap();
    newer.extend([0u8; 64]);
    std::fs::write(root.join("newer.snap"), newer).unwrap();
    let said = e.load_state("newer.snap").unwrap_err();
    assert!(said.contains("newer"), "{said}");
    assert!(said.contains("newer.snap"), "{said}");
    std::fs::write(root.join("tape.snap"), [0u8; 256]).unwrap();
    let said = e.load_state("tape.snap").unwrap_err();
    assert!(said.contains("not a saved state"), "{said}");
    e.shutdown();
}

/// Power and a load can be undone, once: both throw away what is in memory, and on a phone
/// Power is one tap on the toolbar. Nothing kept, nothing to undo.
#[test]
fn a_power_cycle_or_a_load_can_be_undone_once() {
    use crate::abi::*;
    let root = temp_root("undo");
    std::fs::create_dir_all(root.join("saves")).unwrap();
    let mut e = Emu::new(MachineConfig::base_16k(), root, Look::default()).unwrap();
    assert!(e.file_op(OP_UNDO, 0, "").is_err(), "nothing to undo yet");
    e.session.with(|c| c.machine.poke(0x7000, 0xA5));
    e.reset(true);
    assert_ne!(e.session.with(|c| c.machine.peek(0x7000)), 0xA5);
    assert_eq!(e.file_op(OP_UNDO, 0, "").unwrap(), "undid the power cycle");
    assert_eq!(e.session.with(|c| c.machine.peek(0x7000)), 0xA5);
    assert!(e.file_op(OP_UNDO, 0, "").is_err(), "once");

    e.file_op(OP_SAVE_STATE, 0, "saves/quick.snap").unwrap();
    e.session.with(|c| c.machine.poke(0x7000, 0x5A));
    e.file_op(OP_LOAD_STATE, 0, "saves/quick.snap").unwrap();
    assert_eq!(e.session.with(|c| c.machine.peek(0x7000)), 0xA5);
    assert_eq!(e.file_op(OP_UNDO, 0, "").unwrap(), "undid the load");
    assert_eq!(e.session.with(|c| c.machine.peek(0x7000)), 0x5A);
    e.shutdown();
}

/// A state loaded on another machine says which machine it was saved on. The one slot
/// serves every machine, and after Apply or a store switch Load said only that the machine
/// differed: the fingerprint is a hash, so nobody could tell which one to go back to.
#[test]
fn a_state_loaded_on_another_machine_names_the_one_it_was_saved_on() {
    use crate::abi::*;
    let root = temp_root("saved-on");
    std::fs::create_dir_all(root.join("saves")).unwrap();
    let mut e = Emu::new(MachineConfig::base_16k(), root, Look::default()).unwrap();
    e.file_op(OP_SAVE_STATE, 0, "saves/quick.snap").unwrap();
    e.reconfigure_spec("ei-48k").unwrap();
    let said = e.file_op(OP_LOAD_STATE, 0, "saves/quick.snap").unwrap_err();
    let was = MachineConfig::base_16k().describe();
    assert!(said.contains(&format!("saved on {was}")), "{said}");
    assert!(said.contains("Settings"), "{said}");
    e.shutdown();
}

/// A file operation answers with the sentence to show, in the desktop's words and with the
/// bare file name. Both apps wrote their own: "disks written back" after every flush, with
/// no disk in at all, and "drive 0 emptied" when its changes had just been written back.
#[test]
fn a_file_operation_says_what_it_did() {
    use crate::abi::*;
    let root = temp_root("said");
    std::fs::create_dir_all(root.join("media")).unwrap();
    let mut e = Emu::new(MachineConfig::ei_48k_disk(), root, Look::default()).unwrap();
    let scribble = |e: &Emu| {
        e.session.with(|c| {
            let fdc = c.machine.hw.fdc.as_mut().unwrap();
            fdc.drives[1].track_mut(0).unwrap().bytes[100] ^= 0xFF;
        })
    };
    assert_eq!(
        e.file_op(OP_FLUSH_DISKS, 0, "").unwrap(),
        "nothing to write back"
    );
    assert_eq!(
        e.file_op(OP_NEW_BLANK_DISK, 1, "media/blank.dsk").unwrap(),
        "drive 1: a blank disk, blank.dsk"
    );
    scribble(&e);
    assert_eq!(
        e.file_op(OP_FLUSH_DISKS, 0, "").unwrap(),
        "1 disk written back"
    );
    scribble(&e);
    assert_eq!(
        e.file_op(OP_EJECT_DISK, 1, "").unwrap(),
        "drive 1 ejected, changes written back"
    );
    assert_eq!(
        e.file_op(OP_INSERT_DISK, 1, "media/blank.dsk").unwrap(),
        "drive 1: blank.dsk"
    );
    assert_eq!(e.file_op(OP_EJECT_DISK, 1, "").unwrap(), "drive 1 ejected");
    assert_eq!(e.file_op(OP_EJECT_TAPE, 0, "").unwrap(), "deck 0 ejected");
    e.shutdown();
}

/// The details blob names the things a panel has to show.
///
/// A shape test, not a value test: the app decodes this into a data class, and a
/// renamed field is a silently empty panel rather than a compile error.
#[test]
fn the_details_carry_what_the_panels_read() {
    let e = emu("details");
    let json: serde_json::Value =
        serde_json::from_str(&e.details()).expect("details must be valid JSON");
    for path in ["machine", "disk", "cassette", "display", "audio"] {
        assert!(json.get(path).is_some(), "{path} is missing");
    }
    assert_eq!(json["machine"]["ram"], "K16");
    assert_eq!(json["machine"]["ei"], false);
    assert_eq!(json["disk"]["drives"].as_array().unwrap().len(), 4);
    assert_eq!(json["cassette"]["decks"].as_array().unwrap().len(), 2);
    assert_eq!(json["audio"]["on"], false, "sound starts off");
}

/// Sound opens and closes, and the lamp follows it.
#[test]
fn the_sound_lamp_follows_the_audio_path() {
    let mut e = emu("audio");
    // `Sound` is the last lamp; `Idle` is 1 and `Live` is 2.
    assert_eq!(e.lamps()[6] & 0b11, 1, "sound starts off");
    e.set_audio(true).unwrap();
    assert!(e.audio_on());
    assert_eq!(e.lamps()[6] & 0b11, 2);
    e.set_audio(false).unwrap();
    assert_eq!(e.lamps()[6] & 0b11, 1);

    // And with no device open, a pull is silence rather than stale frames.
    let mut buf = [1.0f32; 16];
    assert_eq!(e.pull_audio(&mut buf), 0);
    assert_eq!(buf, [0.0; 16]);
}

/// The audio thread's port is the same one through rebuilds, and pulling from it while the
/// machine is replaced is safe.
///
/// The audio thread pulled through the machine itself, which a rebuild replaces whole while
/// it runs: two threads on one `&mut`, and the old ring dropped under a pull in flight.
#[test]
fn the_audio_port_outlives_a_rebuild() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let mut e = emu("audio-port");
    e.set_audio(true).unwrap();
    let port = e.audio_port();
    let stop = Arc::new(AtomicBool::new(false));
    let pulling = {
        let (port, stop) = (Arc::clone(&port), Arc::clone(&stop));
        std::thread::spawn(move || {
            let mut buf = [0.0f32; 256];
            let mut pulls = 0u64;
            while !stop.load(Ordering::Relaxed) {
                port.pull(&mut buf);
                pulls += 1;
            }
            pulls
        })
    };
    for _ in 0..20 {
        e.reconfigure(MachineConfig::base_16k()).unwrap();
    }
    stop.store(true, Ordering::Relaxed);
    assert!(pulling.join().unwrap() > 0);
    assert!(
        Arc::ptr_eq(&port, &e.audio_port()),
        "a new port after a rebuild"
    );
    assert!(port.on() && e.audio_on(), "and sound still on");

    e.set_audio(false).unwrap();
    let mut buf = [1.0f32; 16];
    assert_eq!(port.pull(&mut buf), 0);
    assert_eq!(buf, [0.0; 16], "silence once sound is off");
}

/// **Compile changes nothing in the machine.** That is what makes it the button you can
/// lean on while fixing errors.
#[test]
fn compiling_does_not_touch_the_machine_and_injecting_does() {
    let mut e = emu("compile");
    let src = "\tORG\t7D00h\nGO:\tDEFB\t0C9h\n\tEND\tGO\n";

    let report: serde_json::Value =
        serde_json::from_str(&e.assemble(src, 0x7D00, false, false)).expect("json");
    assert_eq!(report["report"]["ok"], true, "{report}");
    assert!(report.get("loaded").is_none(), "compile must not load");
    assert_ne!(
        e.session.with(|c| c.machine.peek(0x7D00)),
        0xC9,
        "compile must not write"
    );

    let done: serde_json::Value =
        serde_json::from_str(&e.assemble(src, 0x7D00, true, false)).expect("json");
    assert_eq!(done["loaded"]["wrote"], 1, "{done}");
    assert_eq!(e.session.with(|c| c.machine.peek(0x7D00)), 0xC9);
}

/// A program with nowhere to go is refused whole, and says why.
///
/// Half-loading turns a readable message into a hung machine.
#[test]
fn a_program_that_would_not_fit_is_refused_and_says_why() {
    let mut e = emu("nofit");
    // The test machine is 16K, so RAM stops at 7FFF.
    let out: serde_json::Value =
        serde_json::from_str(&e.assemble("\tORG\t9000h\n\tDEFB\t1,2,3\n", 0x7D00, true, true))
            .expect("json");
    assert_eq!(out["report"]["ok"], true, "it assembles perfectly well");
    assert!(out.get("loaded").is_none(), "but nothing was loaded");
    assert!(
        out["refused"]
            .as_str()
            .unwrap_or("")
            .contains("past the top"),
        "{out}"
    );
    assert_ne!(e.session.with(|c| c.machine.peek(0x9000)), 1);
}

/// Every error comes back separately, with somewhere to put the caret.
#[test]
fn errors_come_back_one_by_one() {
    let mut e = emu("errors");
    let out: serde_json::Value = serde_json::from_str(&e.assemble(
        "\tLD\tA,MISSA\n\tLD\tB,MISSB\n\tLD\tC,MISSC\n",
        0x7D00,
        false,
        false,
    ))
    .expect("json");
    assert_eq!(out["report"]["ok"], false);
    let problems = out["report"]["problems"].as_array().expect("a list");
    assert_eq!(problems.len(), 3, "{out}");
    assert_eq!(problems[0]["line"], 1);
    assert_eq!(problems[2]["line"], 3);
    assert!(problems[0]["col"].is_number(), "each one can be jumped to");
}

/// The editor opens assembly and nothing else, inside the sandbox.
#[test]
fn the_editor_only_opens_assembly_and_only_inside_the_sandbox() {
    let e = emu("sources");
    assert!(e.write_source("src/hello.asm", "\tRET\n").is_ok());
    assert_eq!(e.read_source("src/hello.asm").unwrap(), "\tRET\n");

    // Not a source file.
    let refused = e.write_source("notes.txt", "hello").unwrap_err();
    assert!(refused.contains("only opens assembly"), "{refused}");
    assert!(e.read_source("media/disk.dsk").is_err());

    // And the sandbox rule still applies, extension or not.
    assert!(e.read_source("../escape.asm").is_err());
    assert!(e.write_source("/tmp/escape.asm", "x").is_err());
}

/// 1 ORG, 2 `DI` at 7D00, 3 `LD` at 7D01, 4 `INC` at 7D03, 5 `JR` at 7D04, 6 END.
const LOOP: &str =
    "\tORG\t7D00h\nSTART:\tDI\n\tLD\tA,1\nLOOP:\tINC\tA\n\tJR\tLOOP\n\tEND\tSTART\n";

/// The debug readout, once `ok` says it shows what the test is waiting for.
///
/// Waited for rather than read once: the machine publishes at the end of a slice, and every
/// verb here is posted to it rather than run in place.
fn until(e: &Emu, what: &str, ok: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let json: serde_json::Value =
            serde_json::from_str(&e.debug_json()).expect("the readout is JSON");
        if ok(&json) {
            return json;
        }
        assert!(Instant::now() < deadline, "never saw {what}: {json}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The readout carries the registers as the groups every front end draws, and what each step
/// changed — never R, which every step changes — with the same stop read again keeping its
/// list, as a readout polled twice a stop must.
#[test]
fn the_readout_says_what_a_step_changed() {
    let mut e = emu("flash");
    e.assemble(LOOP, 0x7D00, true, false);
    let at_entry = until(&e, "the machine at the entry", |j| {
        j["paused"] == true && j["pc"] == 0x7D00
    });
    let titles: Vec<&str> = at_entry["groups"]
        .as_array()
        .expect("groups")
        .iter()
        .map(|g| g["title"].as_str().unwrap())
        .collect();
    assert_eq!(
        titles,
        [
            "Program",
            "Main",
            "Index",
            "Flags",
            "Shadow",
            "Interrupts",
            "Stack"
        ]
    );
    assert_eq!(at_entry["flash"]["ms"], 1500);
    let changed = |j: &serde_json::Value| -> Vec<String> {
        j["flash"]["changed"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k.as_str().unwrap().to_owned())
            .collect()
    };

    // `DI`, then `LD A,1`.
    e.step();
    until(&e, "the DI done", |j| j["pc"] == 0x7D01);
    e.step();
    let stepped = until(&e, "A loaded", |j| j["pc"] == 0x7D03);
    let lit = changed(&stepped);
    assert!(lit.contains(&"pc".to_owned()), "{lit:?}");
    assert!(lit.contains(&"af".to_owned()), "{lit:?}");
    assert!(!lit.contains(&"r".to_owned()), "R is never lit: {lit:?}");
    assert!(!lit.contains(&"ix".to_owned()), "{lit:?}");

    let again: serde_json::Value = serde_json::from_str(&e.debug_json()).unwrap();
    assert_eq!(
        again["flash"], stepped["flash"],
        "the same stop, read again"
    );
}

/// A tap on a word says what it holds, its place counted the way both phones count, in UTF-16
/// units — so an emoji in a comment above, two units and four bytes, moves nothing.
#[test]
fn a_tap_on_a_word_says_what_it_holds() {
    let mut e = emu("inspect");
    let src =
        "; \u{1F600} a face\n\tORG\t7D00h\nSTART:\tLD\tHL,START\n\tJP\tSTART\n\tEND\tSTART\n";
    // Compile, nothing more: the names are the build's whether or not it was loaded.
    e.assemble(src, 0x7D00, false, false);
    let units = |s: &str| s.encode_utf16().count();
    let target = src.find("\tJP\tSTART").unwrap() + "\tJP\t".len();
    let at = units(&src[..target]);

    let tip: serde_json::Value = serde_json::from_str(&e.inspect(src, at)).unwrap();
    assert_eq!(tip["start"], at, "{tip}");
    assert_eq!(tip["len"], 5, "{tip}");
    let text = tip["text"].as_str().unwrap();
    assert!(
        text.starts_with("START = 7D00 (32000)\nat 7D00: "),
        "{text}"
    );

    let hl = units(&src[..src.find("HL,").unwrap()]);
    let tip: serde_json::Value = serde_json::from_str(&e.inspect(src, hl)).unwrap();
    assert!(tip["text"].as_str().unwrap().starts_with("HL = "), "{tip}");

    // The J of JP, and the middle of the emoji, say nothing.
    assert_eq!(e.inspect(src, at - 3), "null");
    assert_eq!(e.inspect(src, units("; ") + 1), "null");
}

/// **The debugger's whole promise, end to end:** a tap on a line, Load, Run — and the
/// machine stops on that line, says why, and the editor knows which line to highlight.
#[test]
fn a_breakpoint_on_a_line_stops_the_machine_there_and_says_so() {
    let mut e = emu("breakpoint");
    assert_eq!(e.toggle_break(4), 4, "no build yet, so the mark stays put");

    // Load: the bytes go in and the machine waits at the entry, on line 2.
    let out: serde_json::Value =
        serde_json::from_str(&e.assemble(LOOP, 0x7D00, true, false)).expect("json");
    assert_eq!(out["loaded"]["started"], 0x7D00, "{out}");
    let at_entry = until(&e, "the machine waiting at the entry", |j| {
        j["paused"] == true && j["line"] == 2
    });
    assert_eq!(at_entry["live"], true, "{at_entry}");
    assert!(
        at_entry["sp"].is_number() && at_entry["hl"].is_number(),
        "{at_entry}"
    );
    assert_eq!(at_entry["breaks"], serde_json::json!([4]));
    assert!(at_entry["stopped"].is_null(), "waiting is not a stop");

    e.resume();
    let stopped = until(&e, "the stop at line 4", |j| {
        j["paused"] == true && j["line"] == 4
    });
    assert!(
        stopped["stopped"]
            .as_str()
            .unwrap_or("")
            .contains("breakpoint"),
        "it should say why it stopped: {stopped}"
    );
    assert!(e.status().paused, "and the status row agrees");
    // The registers the pills draw, stopped at the line's address.
    let pc = stopped["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|g| g["cells"].as_array().into_iter().flatten())
        .find(|c| c["key"] == "pc");
    assert_eq!(
        pc.and_then(|c| c["value"].as_str()),
        Some("7D03"),
        "{stopped}"
    );
}

/// Step moves one instruction and the highlighted line moves with it — through the
/// breakpoint the machine is sitting on, rather than stopping on it again.
#[test]
fn stepping_follows_the_source_line_by_line() {
    let mut e = emu("step");
    e.toggle_break(4);
    e.assemble(LOOP, 0x7D00, true, false);
    e.resume();
    until(&e, "the stop at line 4", |j| {
        j["line"] == 4 && j["paused"] == true
    });

    e.step();
    let next = until(&e, "line 5", |j| j["line"] == 5);
    assert!(
        next["stopped"].is_null(),
        "a step is not a breakpoint: {next}"
    );
    e.step();
    until(&e, "back round to line 4", |j| j["line"] == 4);
    e.step();
    until(&e, "and on past it", |j| j["line"] == 5);
}

/// Every build says what it did in the words every front end uses, and carries the report's
/// one-line summary — so a phone's status bar and report read like the desktop's.
#[test]
fn a_build_says_what_it_did_in_the_shared_words() {
    let mut e = emu("said");
    let json = |s: String| -> serde_json::Value { serde_json::from_str(&s).expect("json") };

    let broken = json(e.assemble("\tLD\tA,MISSA\n", 0x7D00, false, false));
    assert_eq!(broken["said"], "1 error", "{broken}");
    assert_eq!(broken["failed"], true);

    let compiled = json(e.assemble(LOOP, 0x7D00, false, false));
    assert!(
        compiled["said"]
            .as_str()
            .unwrap_or("")
            .starts_with("assembled 6 bytes — "),
        "{compiled}"
    );
    assert_eq!(compiled["failed"], false);
    assert!(
        compiled["summary"]
            .as_str()
            .unwrap_or("")
            .ends_with("origin 7D00, entry 7D00, 6 bytes"),
        "{compiled}"
    );

    let loaded = json(e.assemble(LOOP, 0x7D00, true, false));
    assert_eq!(
        loaded["said"], "loaded 6 bytes, stopped at 7D00 — Step or Resume",
        "{loaded}"
    );

    let refused = json(e.assemble("\tORG\t0C000h\n\tRET\n\tEND\t0C000h\n", 0x7D00, true, true));
    assert_eq!(refused["failed"], true, "{refused}");
    assert!(
        refused["said"]
            .as_str()
            .unwrap_or("")
            .starts_with("not loaded: "),
        "{refused}"
    );
}

/// A view that follows each stop once can tell one from the next, even at the same address,
/// and the readout says where the machine stopped in words.
#[test]
fn the_readout_tells_one_stop_from_the_next() {
    let mut e = emu("rests");
    e.toggle_break(4);
    e.assemble(LOOP, 0x7D00, true, false);
    let entry = until(&e, "the machine waiting at the entry", |j| {
        j["paused"] == true && j["line"] == 2
    });
    assert_eq!(entry["place"], "paused at 7D00 (line 2)", "{entry}");
    let first = entry["rest"]
        .as_str()
        .expect("a stop has a rest")
        .to_owned();

    // Loaded again onto the entry it is already standing on: the same place, a new stop.
    e.assemble(LOOP, 0x7D00, true, false);
    until(&e, "a second Load", |j| {
        j["line"] == 2 && j["rest"].as_str().is_some_and(|r| r != first)
    });

    e.resume();
    let running: serde_json::Value = serde_json::from_str(&e.debug_json()).unwrap();
    assert_eq!(running["place"], "running", "{running}");
    assert!(
        running["line"].is_null() && running["rest"].is_null() && running["stopped"].is_null(),
        "a running machine has no line, no stop and no reason: {running}"
    );

    let hit = until(&e, "the stop at line 4", |j| {
        j["paused"] == true && j["line"] == 4
    });
    let hit_rest = hit["rest"].as_str().expect("a rest").to_owned();
    // Round the loop and onto the same breakpoint again.
    e.resume();
    let again = until(&e, "line 4 a second time", |j| {
        j["paused"] == true
            && j["line"] == 4
            && j["rest"].as_str().is_some_and(|r| r != hit_rest)
    });
    assert_eq!(
        again["place"], "stopped at breakpoint 7D03 (line 4)",
        "{again}"
    );
}

/// Outside the source there is no line to mark, and the readout says where the processor went.
#[test]
fn outside_the_source_the_readout_says_where_it_went() {
    let mut e = emu("outside");
    e.assemble(
        "\tORG\t7D00h\n\tCALL\t0049h\n\tEND\t7D00h\n",
        0x7D00,
        true,
        false,
    );
    until(&e, "the entry", |j| j["paused"] == true && j["line"] == 2);

    e.step();
    let rom = until(&e, "inside the ROM", |j| j["pc"] == 0x0049);
    assert!(rom["line"].is_null(), "{rom}");
    assert_eq!(
        rom["place"], "paused at 0049 — in the ROM, not in this source",
        "{rom}"
    );
}

/// Taking a mark away takes the breakpoint away: the program runs through the line.
#[test]
fn a_mark_taken_away_stops_nothing() {
    let mut e = emu("unmark");
    e.toggle_break(4);
    e.assemble(LOOP, 0x7D00, true, false);
    e.resume();
    until(&e, "the stop at line 4", |j| {
        j["line"] == 4 && j["paused"] == true
    });

    assert_eq!(e.toggle_break(4), 4);
    e.resume();
    std::thread::sleep(ANSWER + Duration::from_millis(100));
    let j: serde_json::Value = serde_json::from_str(&e.debug_json()).unwrap();
    assert_eq!(j["paused"], false, "nothing should have stopped it: {j}");
    assert_eq!(j["breaks"], serde_json::json!([]));
}

/// Another document forgets the marks; an edit makes them untrustworthy and says so.
#[test]
fn the_editor_says_when_its_marks_cannot_be_trusted() {
    let mut e = emu("stale");
    e.toggle_break(4);
    e.assemble(LOOP, 0x7D00, true, false);
    let live = until(&e, "a live map", |j| j["live"] == true);
    assert_eq!(live["note"], "");

    e.edited(false);
    let stale: serde_json::Value = serde_json::from_str(&e.debug_json()).unwrap();
    assert_eq!(stale["live"], false);
    assert!(
        stale["note"].as_str().unwrap_or("").contains("edited"),
        "{stale}"
    );
    assert!(stale["line"].is_null(), "no highlight from a stale map");
    assert_eq!(stale["breaks"], serde_json::json!([4]), "the mark stands");

    e.edited(true);
    let fresh: serde_json::Value = serde_json::from_str(&e.debug_json()).unwrap();
    assert_eq!(
        fresh["breaks"],
        serde_json::json!([]),
        "a new file has no marks"
    );
}

/// A stopped machine still loads a program from the library; only BASIC needs it running.
///
/// Refusing every load while paused made any breakpoint break the media sheet.
#[test]
fn a_stopped_machine_loads_a_program_but_not_basic() {
    let mut e = emu("loadpaused");
    let media = e.root.join("media");
    std::fs::create_dir_all(&media).unwrap();
    std::fs::write(media.join("go.asm"), "\tORG\t7D00h\nGO:\tRET\n\tEND\tGO\n").unwrap();
    std::fs::write(media.join("hello.bas"), "10 PRINT 1\n").unwrap();

    e.pause();
    std::thread::sleep(ANSWER + Duration::from_millis(50));
    assert!(e.status().paused);

    let (said, entry) = e
        .load_program("media/go.asm")
        .expect("assembly loads while stopped");
    assert_eq!(entry, Some(0x7D00));
    // For a person: the header line is the model's, and a one-line status bar showed only it.
    assert!(
        !said.starts_with("ok t="),
        "the agent's header reached the status bar: {said}"
    );
    assert!(said.contains("assembled"), "{said}");
    assert_eq!(e.session.with(|c| c.machine.peek(0x7D00)), 0xC9);

    let refused = e.load_program("media/hello.bas").unwrap_err();
    assert!(refused.contains("paused"), "{refused}");
}

/// The browser's page is the machine's bytes, and Find finds them.
#[test]
fn the_memory_page_shows_what_is_there_and_find_finds_it() {
    let e = emu("memory");
    e.session
        .with(|c| c.machine.write_bytes(0x7D00, &[0x3E, 0x05, 0x34, 0x12]));

    let page: serde_json::Value =
        serde_json::from_str(&e.memory(0x7D00, 2, 8, 0x7D02)).expect("json");
    assert_eq!(page["rows"].as_array().unwrap().len(), 2);
    assert_eq!(page["rows"][0]["addr"], 0x7D00);
    assert_eq!(page["rows"][0]["bytes"][0], 0x3E);
    assert_eq!(page["rows"][1]["addr"], 0x7D08, "eight to a row, as asked");
    // The values are the cursor's, not the page's first byte.
    assert_eq!(page["values"]["addr"], 0x7D02);
    assert_eq!(page["values"]["word_le"], 0x1234);

    assert_eq!(e.find("3E 05", 0x7000), Ok(Some(0x7D00)));
    assert_eq!(e.find("=1234", 0x7000), Ok(Some(0x7D02)));
    let unreadable = e.find("not hex", 0).unwrap_err();
    assert!(
        unreadable.contains("3E 05"),
        "it should say how: {unreadable}"
    );
}
