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
    Emu::new(MachineConfig::base_16k(), temp_root(name), Look::default()).expect("a machine starts")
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
    let details = |e: &Emu| -> serde_json::Value { serde_json::from_str(&e.details()).unwrap() };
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
            let fdc = c.machine.fdc_mut().unwrap();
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
const LOOP: &str = "\tORG\t7D00h\nSTART:\tDI\n\tLD\tA,1\nLOOP:\tINC\tA\n\tJR\tLOOP\n\tEND\tSTART\n";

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
    let src = "; \u{1F600} a face\n\tORG\t7D00h\nSTART:\tLD\tHL,START\n\tJP\tSTART\n\tEND\tSTART\n";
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
        j["paused"] == true && j["line"] == 4 && j["rest"].as_str().is_some_and(|r| r != hit_rest)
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

/// A watch set here is in the machine, and in the readout the editor draws.
#[test]
fn a_watch_is_listed_where_the_editor_can_show_it() {
    let e = emu("watch");
    e.watch(0x3FFF, 0x3C00, true, true);
    let j = until(&e, "the watch", |j| {
        j["watches"].as_array().is_some_and(|w| !w.is_empty())
    });
    assert_eq!(
        j["watches"],
        serde_json::json!([{ "lo": 0x3C00, "hi": 0x3FFF, "write": true }]),
        "given backwards, stored the right way round"
    );

    e.watch(0x3C00, 0x3FFF, true, false);
    until(&e, "no watches", |j| {
        j["watches"].as_array().is_some_and(|w| w.is_empty())
    });
}

/// A pause the machine took itself shows as paused, once the press window has passed.
///
/// The app's own flag used to be the whole answer, so a machine stopped by a breakpoint went
/// on showing a Pause button — the one control that could not do anything.
#[test]
fn a_machine_that_stops_itself_reads_as_paused() {
    let mut e = emu("selfstop");
    e.resume();
    assert!(!e.status().paused);
    e.session.with(|c| c.pause());
    std::thread::sleep(ANSWER + Duration::from_millis(50));
    assert!(
        e.status().paused,
        "the machine's own pause was not reported"
    );
}

// ---- the RetroStore -------------------------------------------------------------

/// A protobuf message written by hand, field by field, as the store's schema numbers them.
#[derive(Default)]
struct Msg(Vec<u8>);

impl Msg {
    fn varint(mut self, field: u64, value: u64) -> Msg {
        self.raw(field << 3);
        self.raw(value);
        self
    }

    fn bytes(mut self, field: u64, value: &[u8]) -> Msg {
        self.raw(field << 3 | 2);
        self.raw(value.len() as u64);
        self.0.extend_from_slice(value);
        self
    }

    fn raw(&mut self, mut value: u64) {
        loop {
            let low = (value & 0x7F) as u8;
            value >>= 7;
            if value == 0 {
                return self.0.push(low);
            }
            self.0.push(low | 0x80);
        }
    }
}

/// A reply that worked, holding `items`.
fn worked(items: Vec<Msg>) -> Vec<u8> {
    let mut reply = Msg::default().varint(1, 1);
    for item in items {
        reply = reply.bytes(3, &item.0);
    }
    reply.0
}

/// The store's answer to `url`. It holds one Model I title, "Game", which comes as `file`:
/// a `/CMD` program when `kind` is 3, a disk when it is 1.
fn answer(url: &str, kind: u64, file: &[u8]) -> Vec<u8> {
    let name: &[u8] = if kind == 3 {
        b"command.CMD"
    } else {
        b"disk_0.dsk"
    };
    let named = || Msg::default().varint(1, kind).bytes(2, name);
    match url.rsplit('/').next().unwrap_or_default() {
        "listApps" => worked(vec![Msg::default()
            .bytes(1, b"g")
            .bytes(2, b"Game")
            .varint(5, 1981)
            .bytes(6, b"https://lh3.googleusercontent.com/pic=s800")
            .bytes(7, b"Someone")
            .bytes(8, &Msg::default().varint(1, 1).0)]),
        "fetchMediaImageRefs" => worked(vec![named().varint(6, file.len() as u64)]),
        "fetchMediaImages" => worked(vec![named().bytes(3, file)]),
        _ => trs80_agent::encode::png_rgb(2, 3, &[0x80; 18]).unwrap(),
    }
}

/// Open the store and answer everything it asks, in the order it asks.
fn fill(e: &mut Emu, kind: u64, file: &[u8]) {
    e.store_open();
    while let Some(next) = e.store_next() {
        let next: serde_json::Value = serde_json::from_str(&next).unwrap();
        let reply = answer(next["url"].as_str().unwrap(), kind, file);
        e.store_done(next["ticket"].as_u64().unwrap(), Ok((200, reply)));
    }
}

fn rows(e: &Emu) -> serde_json::Value {
    serde_json::from_str(&e.store_rows()).expect("the rows are JSON")
}

/// `JR $` at `at`, loaded there and started there, so a started program stays put.
fn program(at: u16) -> Vec<u8> {
    let [lo, hi] = at.to_le_bytes();
    vec![0x01, 0x04, lo, hi, 0x18, 0xFE, 0x02, 0x02, lo, hi]
}

fn blank_disk() -> Vec<u8> {
    trs80_disk::Format::Jv1
        .write(&trs80_disk::jv1::blank(35))
        .unwrap()
}

/// A disk of the person's own in drive 0, which the machine has written to and which has
/// not been written back.
fn written_disk_in_drive_0(e: &Emu) -> PathBuf {
    let path = e.root.join("media/mine.dsk");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, blank_disk()).unwrap();
    e.insert_disk(0, "media/mine.dsk").unwrap();
    e.session.with(|c| {
        let fdc = c.machine.fdc_mut().expect("a floppy controller");
        fdc.drives[0].seek_to(3);
        let track = fdc.drives[0].track_mut(0).expect("a disk");
        let found = track
            .find(0, 2, None, trs80_disk::Density::Single)
            .expect("sector 2");
        track.write_sector_data(&found, &[0xA5; 256]);
    });
    path
}

/// The app is told what to fetch one request at a time, and the rows say what came, in the
/// words the store crate uses. The keys pinned here are the ones the app reads.
#[test]
fn the_store_says_what_to_fetch_and_the_rows_say_what_came() {
    let mut e = emu("store-rows");
    assert_eq!(
        e.store_next(),
        None,
        "nothing is fetched before the tab is opened"
    );
    e.store_open();
    let first: serde_json::Value = serde_json::from_str(&e.store_next().unwrap()).unwrap();
    assert_eq!(first["url"], "https://retrostore.org/api/listApps");
    assert_eq!(first["max_bytes"], trs80_host::fetch::FETCH_MOST);
    assert_eq!(
        first["body"], "EOgH",
        "the catalogue's request, 10 E8 07, in base64"
    );
    assert_eq!(e.store_next(), None, "the catalogue goes first and alone");

    e.store_done(first["ticket"].as_u64().unwrap(), Err("no network".into()));
    let failed = rows(&e);
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["why"], "RetroStore: no network");
    assert_eq!(failed["retry"], true);

    e.store_retry();
    fill(&mut e, 3, &program(0x5200));
    let ready = rows(&e);
    assert_eq!(ready["status"], "ready");
    assert_eq!(ready["retry"], false);
    assert_eq!(
        ready["heading"],
        "1 title for the Model I, from retrostore.org"
    );
    assert_eq!(
        ready["titles"],
        serde_json::json!([{
            "id": "g",
            "name": "Game",
            "version": "",
            "author": "Someone",
            "year": 1981,
            "description": "",
            "size": 10,
            "about": "Someone, 1981, 10 B",
            "picture": true,
            "state": "ready",
            "why": null,
            "button": "Load and start",
            "switch": null,
        }])
    );
    assert!(e.store_picture("g").unwrap().starts_with(b"\x89PNG"));
    assert_eq!(e.store_picture("nothing"), None);
}

/// A title the machine is too small for says why and what would fix it, and the fix is a
/// rebuild that keeps everything the store has fetched.
#[test]
fn a_switch_rebuilds_the_machine_and_keeps_the_store() {
    let base_4k = MachineConfig::preset("base-4k").unwrap();
    let mut e = Emu::new(base_4k, temp_root("store-switch"), Look::default()).unwrap();
    fill(&mut e, 3, &program(0x5200));
    let title = &rows(&e)["titles"][0];
    assert_eq!(title["state"], "blocked");
    assert_eq!(title["why"], "it needs 16K; this machine has 4K");
    assert_eq!(title["switch"], "Switch to 16K");
    assert_eq!(
        e.store_load("g").unwrap_err(),
        "it needs 16K; this machine has 4K"
    );

    assert_eq!(
        e.store_switch("g").unwrap(),
        "machine rebuilt and powered on"
    );
    assert_eq!(e.config().ram, trs80_core::RamSize::K16);
    let title = &rows(&e)["titles"][0];
    assert_eq!(title["state"], "ready", "the store was lost: {title}");
    assert!(
        e.store_switch("g").is_err(),
        "a title that loads needs no switch"
    );
}

/// Apply and a preset write the disks back, and put back what the new machine can hold.
///
/// `reconfigure` built the new machine and shut the old one down with neither: what DOS had
/// written since the last save was lost, the drives came up empty, and nothing said so.
#[test]
fn a_rebuild_writes_disks_back_and_puts_them_back() {
    let ei_48k_disk = MachineConfig::ei_48k_disk();
    let mut e = Emu::new(
        ei_48k_disk.clone(),
        temp_root("rebuild-disks"),
        Look::default(),
    )
    .unwrap();
    let mine = written_disk_in_drive_0(&e);

    let ei_32k_disk = MachineConfig {
        ram: trs80_core::RamSize::K32,
        ..ei_48k_disk
    };
    let said = e.reconfigure(ei_32k_disk).expect("it rebuilds");
    assert_ne!(
        std::fs::read(&mine).unwrap(),
        blank_disk(),
        "the write was lost"
    );
    assert!(
        e.session.with(|c| c.disk.drives[0].loaded()),
        "the disk did not go back in"
    );
    assert_eq!(said, "machine rebuilt and powered on, 1 back in place");

    // No controller to put it in: still written back, and named as left out.
    let said = e
        .reconfigure(MachineConfig::base_16k())
        .expect("it rebuilds");
    assert!(
        said.contains("mine.dsk") && said.contains("no floppy controller"),
        "{said}"
    );
}

/// A switch is a power cycle, so every disk is written back first and put back in the new
/// machine, and the message says so.
#[test]
fn a_switch_writes_every_disk_back_first() {
    let ei_32k_disk = MachineConfig {
        ram: trs80_core::RamSize::K32,
        ..MachineConfig::ei_48k_disk()
    };
    let mut e = Emu::new(ei_32k_disk, temp_root("store-flush"), Look::default()).unwrap();
    fill(&mut e, 3, &program(0xC000));
    assert_eq!(rows(&e)["titles"][0]["switch"], "Switch to 48K");
    let mine = written_disk_in_drive_0(&e);

    assert_eq!(
        e.store_switch("g").unwrap(),
        "machine rebuilt and powered on, 1 back in place"
    );
    assert_eq!(e.config().ram, trs80_core::RamSize::K48);
    assert_ne!(
        std::fs::read(&mine).unwrap(),
        blank_disk(),
        "what the machine wrote went with the old machine"
    );
}

/// A disk that cannot be written back stops a switch, which would otherwise lose it.
#[test]
fn a_switch_is_refused_while_a_disk_cannot_be_written_back() {
    let ei_32k_disk = MachineConfig {
        ram: trs80_core::RamSize::K32,
        ..MachineConfig::ei_48k_disk()
    };
    let mut e = Emu::new(ei_32k_disk, temp_root("store-stuck"), Look::default()).unwrap();
    fill(&mut e, 3, &program(0xC000));
    let mine = written_disk_in_drive_0(&e);
    // Unwritable after it went in, so the drive is not write-protected and the write back
    // is really tried.
    let mut perms = std::fs::metadata(&mine).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&mine, perms).unwrap();

    let refused = e.store_switch("g").unwrap_err();
    assert!(refused.starts_with("nothing was switched"), "{refused}");
    assert_eq!(
        e.config().ram,
        trs80_core::RamSize::K32,
        "it switched anyway"
    );
    // Unlinking needs no write permission on the file, so nothing has to be put back.
    let _ = std::fs::remove_file(&mine);
}

/// A file the person adds never replaces one already in the library.
///
/// Both apps used to copy straight over `media/<name>`: Android truncated it and wrote,
/// iOS deleted it and copied. A disk the machine had written to was replaced by the fresh
/// copy, and on iOS, opening a library file from Files deleted it outright, since the source
/// and the target were the same file.
#[test]
fn a_file_added_to_the_library_never_replaces_one_there() {
    let e = emu("add-to-library");
    let media = e.root.join("media");

    let (path, said) = e.add_to_library("game.dsk", b"played").unwrap();
    assert_eq!(path, "media/game.dsk");
    assert_eq!(said, "added game.dsk");

    let (path, said) = e.add_to_library("game.dsk", b"fresh copy").unwrap();
    assert_eq!(path, "media/game (2).dsk");
    assert_eq!(
        said,
        "added game (2).dsk; the library already had a different game.dsk"
    );
    assert_eq!(std::fs::read(media.join("game.dsk")).unwrap(), b"played");

    let (path, said) = e.add_to_library("game.dsk", b"played").unwrap();
    assert_eq!(
        path, "media/game.dsk",
        "the same bytes again are the same file"
    );
    assert_eq!(said, "game.dsk is already in the library");
    assert_eq!(std::fs::read_dir(&media).unwrap().count(), 2);

    assert!(e.add_to_library("../escape.dsk", b"x").is_err());
}

/// A loaded title is saved in the library, beside a file of the same name rather than over
/// it, and runs. Loading it again uses the copy already there.
#[test]
fn a_loaded_title_lands_in_the_library_beside_what_is_there_and_runs() {
    let mut e = emu("store-load");
    fill(&mut e, 3, &program(0x5200));
    let media = e.root.join("media");
    std::fs::create_dir_all(&media).unwrap();
    std::fs::write(media.join("Game.cmd"), b"mine").unwrap();

    let said = e.store_load("g").unwrap();
    assert_eq!(said, "Game (2).cmd: started at 5200");
    assert_eq!(std::fs::read(media.join("Game.cmd")).unwrap(), b"mine");
    assert_eq!(
        std::fs::read(media.join("Game (2).cmd")).unwrap(),
        program(0x5200)
    );
    let running = (0..400).any(|_| {
        std::thread::sleep(Duration::from_millis(5));
        (0x5200..=0x5201).contains(&e.status().pc)
    });
    assert!(running, "the program never ran: {said}");

    e.store_load("g").unwrap();
    assert_eq!(std::fs::read_dir(&media).unwrap().count(), 2);
}

/// Booting a title takes out the disk in drive 0 the way Eject does, writing it back, so
/// nothing the machine wrote to it is lost.
#[test]
fn booting_a_title_writes_back_the_disk_it_replaces() {
    let disk_machine = MachineConfig::ei_48k_disk();
    let mut e = Emu::new(disk_machine, temp_root("store-boot"), Look::default()).unwrap();
    fill(&mut e, 1, &blank_disk());
    assert_eq!(rows(&e)["titles"][0]["button"], "Insert and boot");
    let mine = written_disk_in_drive_0(&e);

    assert_eq!(e.store_load("g").unwrap(), "drive 0: Game.dsk, booting");
    assert_ne!(
        std::fs::read(&mine).unwrap(),
        blank_disk(),
        "the disk taken out lost what was written to it"
    );
    let label = e.session.with(|c| {
        trs80_host::disk_view(c).drives[0]
            .as_ref()
            .map(|d| d.label.clone())
    });
    assert_eq!(label.as_deref(), Some("Game.dsk"));
}

// ---- the chat ---------------------------------------------------------------------------

/// What the model says next, as Claude's Messages API puts it: a call, or the last word.
fn calls(name: &str, input: serde_json::Value) -> Vec<u8> {
    let reply = serde_json::json!({
        "content": [{ "type": "tool_use", "id": "toolu_1", "name": name, "input": input }],
        "stop_reason": "tool_use",
    });
    reply.to_string().into_bytes()
}

fn says(text: &str) -> Vec<u8> {
    let reply = serde_json::json!({
        "content": [{ "type": "text", "text": text }],
        "stop_reason": "end_turn",
    });
    reply.to_string().into_bytes()
}

/// The next job. Nothing goes to GitHub unasked. Waits for the chat's machine calls to come
/// back.
fn next_job(e: &mut Emu) -> serde_json::Value {
    let give_up = Instant::now() + Duration::from_secs(30);
    loop {
        match e.chat_next() {
            Some(job) => {
                let job: serde_json::Value = serde_json::from_str(&job).unwrap();
                let url = job["url"].as_str().unwrap_or("");
                assert!(!url.contains("github"), "{url}");
                return job;
            }
            None => {
                assert!(Instant::now() < give_up, "no job came");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

/// Whether `session`'s machine still answers. Asked from a thread of its own, with a limit: a
/// question that lands behind the order to stop is never answered, since the mailbox keeps it
/// for as long as any handle on the machine is held. An idle machine answers at once.
fn answers(session: &Session) -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    let session = session.clone();
    std::thread::spawn(move || {
        let _ = tx.send(session.try_with(|_| ()).is_ok());
    });
    rx.recv_timeout(Duration::from_secs(1)).unwrap_or(false)
}

/// Claude, with a model, asked `prompt`; the request it makes, answered with `reply`.
fn asked(e: &mut Emu, prompt: &str, reply: Vec<u8>) -> serde_json::Value {
    e.chat_setup("anthropic", "claude-test", "").unwrap();
    assert!(e.chat_ask(prompt));
    let job = next_job(e);
    e.chat_done(job["ticket"].as_u64().unwrap(), Ok((200, reply)));
    job
}

/// The skills as the settings show them.
fn skills(e: &Emu) -> serde_json::Value {
    let state: serde_json::Value = serde_json::from_str(&e.chat_state()).unwrap();
    state["skills"].clone()
}

/// Download pressed: GitHub's answers for a plugin of one skill, carried to the end.
fn download_skills(e: &mut Emu) {
    e.chat_skills_download();
    let give_up = Instant::now() + Duration::from_secs(30);
    while let Some(job) = e.chat_next() {
        assert!(Instant::now() < give_up);
        let job: serde_json::Value = serde_json::from_str(&job).unwrap();
        let url = job["url"].as_str().unwrap();
        assert_eq!(job["key"], "none", "the skills go without a key");
        let body = if url.ends_with("/commits/main") {
            "0123456789abcdef0123456789abcdef01234567".to_string()
        } else if url.contains("/git/trees/") {
            // At the skill's size and the name git gives it, which a download holds it to.
            r#"{"tree":[{"path":"plugin/skills/z80/SKILL.md","type":"blob","size":50,"sha":"5a5e9585a6fba4787c456fc29758849a2f1ba8c3"}]}"#
                .to_string()
        } else {
            "---\nname: z80\ndescription: Writing Z80.\n---\n# Z80\n".to_string()
        };
        e.chat_done(
            job["ticket"].as_u64().unwrap(),
            Ok((200, body.into_bytes())),
        );
    }
}

/// Nothing goes to GitHub until Download is pressed; what comes is kept in the file the app
/// chose, and a new start, or a new machine, uses it with nothing fetched.
#[test]
fn the_chats_skills_are_downloaded_when_asked_and_kept() {
    let mut e = emu("chat-skills");
    let file = e.root.join("skills").join("skills.json");
    e.chat_setup("anthropic", "claude-test", "").unwrap();
    e.chat_keep(file.clone());
    assert!(e.chat_next().is_none(), "nothing is fetched by itself");
    let offered = skills(&e);
    assert!(offered["note"].as_str().unwrap().contains("not downloaded"));
    assert_eq!(
        (&offered["check"], &offered["download"]),
        (&true.into(), &"Download".into())
    );

    download_skills(&mut e);
    let kept = skills(&e);
    assert!(
        kept["note"]
            .as_str()
            .unwrap()
            .contains("1 from plugin commit 0123456"),
        "{kept}"
    );
    assert_eq!(kept["download"], serde_json::Value::Null);
    assert!(std::fs::read_to_string(&file)
        .unwrap()
        .contains("Writing Z80."));

    // A new machine keeps the skills, and where they are kept.
    e.reconfigure(MachineConfig::base_16k()).unwrap();
    assert_eq!(e.skills_file.as_deref(), Some(file.as_path()));

    // A new start, told where they are before the chat begins, uses them.
    let mut again = emu("chat-skills-again");
    again.chat_keep(file);
    again.chat_setup("anthropic", "claude-test", "").unwrap();
    assert!(skills(&again)["note"]
        .as_str()
        .unwrap()
        .contains("1 from plugin commit 0123456"));
    assert!(again.chat_next().is_none());
}

/// Skills that cannot be written are still used, and the settings say why they were not kept.
#[test]
fn skills_that_cannot_be_kept_are_used_and_said() {
    let mut e = emu("chat-skills-unkept");
    let blocker = e.root.join("not-a-folder");
    std::fs::write(&blocker, b"a file").unwrap();
    e.chat_setup("anthropic", "claude-test", "").unwrap();
    e.chat_keep(blocker.join("skills.json"));
    download_skills(&mut e);
    let note = skills(&e)["note"].as_str().unwrap().to_string();
    assert!(note.contains("1 from plugin commit 0123456"), "{note}");
    assert!(note.contains("could not be kept"), "{note}");
}

/// A speed the pacer cannot keep is ignored, and the machine goes on at the one it has. A
/// NaN, or a ratio such as 1e-300, reached `Duration::from_secs_f64` and panicked the
/// machine thread; the slider sends only 0.1 to 20 today, so it waited for the first caller
/// that did not.
#[test]
fn a_speed_the_pacer_cannot_keep_is_ignored() {
    let mut e = emu("bad-speed");
    e.set_speed(2.0);
    for bad in [f64::NAN, 1e-300, 1e300] {
        e.set_speed(bad);
        assert_eq!(
            e.session.with(|c| c.pacer.speed()),
            Speed::Ratio(2.0),
            "{bad}"
        );
    }
    e.set_speed(0.0);
    assert_eq!(e.session.with(|c| c.pacer.speed()), Speed::Unthrottled);
}

/// A preset tapped on a phone takes the preset's RAM and bus and keeps what fits any
/// machine, as the desktop's preset list does. The bare preset was built, so the lowercase
/// modification went with every tap.
#[test]
fn a_preset_keeps_what_fits_any_machine() {
    let mut e = emu("preset-keeps");
    let modded = MachineConfig {
        lowercase_mod: true,
        ..MachineConfig::base_16k()
    };
    e.reconfigure(modded).unwrap();
    e.reconfigure_spec("ei-48k").unwrap();
    let now = e.session.view().config.clone();
    assert!(now.ei.is_some());
    assert!(now.lowercase_mod, "the lowercase modification went");
}

/// A request says whose key goes in it and in which header, and never holds one. With a key
/// in it, it never follows a redirect.
#[test]
fn a_chat_request_names_whose_key_it_needs_and_carries_none() {
    let mut e = emu("chat-request");
    let job = asked(&mut e, "hello", says("Hello."));
    assert_eq!(job["kind"], "fetch");
    assert_eq!(job["method"], "POST");
    assert_eq!(job["url"], "https://api.anthropic.com/v1/messages");
    assert_eq!(job["auth"]["header"], "x-api-key");
    assert_eq!(
        (&job["key"], &job["provider"]),
        (&"kept".into(), &"anthropic".into())
    );
    assert_eq!(job["follow"], false);
    assert_eq!(
        job["max_bytes"],
        trs80_chat::wire::REPLY_MOST,
        "the most of an answer the app may read"
    );
    assert!(
        job["body"].as_str().is_some_and(|b| !b.is_empty()),
        "the body, in base64"
    );

    let state: serde_json::Value = serde_json::from_str(&e.chat_state()).unwrap();
    assert_eq!(state["busy"], false);
    assert_eq!(
        state["rows"][1],
        serde_json::json!({ "kind": "prose", "text": "Hello." })
    );
    e.shutdown();
}

/// The model edits the source through a job the app answers, and the edit can be undone.
#[test]
fn the_models_edit_comes_back_for_the_editor_and_can_be_undone() {
    let mut e = emu("chat-editor");
    let input = serde_json::json!({ "op": "replace", "old": "A,5", "new": "A,6" });
    asked(&mut e, "make it six", calls("trs80_editor", input));
    let job = next_job(&mut e);
    assert_eq!(job["kind"], "editor");
    let edited = e.chat_editor(job["ticket"].as_u64().unwrap(), "\tLD\tA,5\n");
    assert_eq!(edited.as_deref(), Some("\tLD\tA,6\n"));
    let job = next_job(&mut e);
    e.chat_done(job["ticket"].as_u64().unwrap(), Ok((200, says("Done."))));
    assert_eq!(e.chat_undo().as_deref(), Some("\tLD\tA,5\n"));
    e.shutdown();
}

/// A machine saved by an earlier build, lacking fields this one has, still starts, with what
/// it had kept and the rest from the default; and the app is told once.
///
/// The core's machine has no defaults of its own, so the first build that added a field
/// turned every saved machine into "not a machine: missing field": iOS threw the person's
/// machine away, and Android would not start.
/// A saved machine is held to what the Setup sheet offers, and the app is told what moved.
#[test]
fn a_saved_machine_past_the_sheets_limits_is_brought_back_and_said() {
    let mut saved = MachineConfig::preset("ei-48k-disk").unwrap();
    saved.video.glyph_first_line = 200;
    saved.ei.as_mut().unwrap().disk.drives[0].tracks = 0;
    let (cfg, note) = Emu::stored_config(&serde_json::to_string(&saved).unwrap()).unwrap();
    assert_eq!(cfg.video.glyph_first_line, 4);
    assert_eq!(cfg.ei.unwrap().disk.drives[0].tracks, 35);
    let note = note.expect("the app is told");
    assert!(
        note.contains("glyph_first_line") && note.contains("drive 0"),
        "{note}"
    );
}

#[test]
fn a_machine_saved_by_an_earlier_build_starts_with_what_it_had() {
    let mut saved = serde_json::to_value(MachineConfig::preset("ei-48k-disk").unwrap()).unwrap();
    saved.as_object_mut().unwrap().remove("printer");
    saved.as_object_mut().unwrap().remove("video");
    saved["ei"].as_object_mut().unwrap().remove("rs232");
    let text = saved.to_string();
    assert!(Emu::config_of_json(&text).is_err(), "Apply stays strict");

    let (cfg, note) = Emu::stored_config(&text).unwrap();
    assert_eq!(cfg.ram, MachineConfig::preset("ei-48k-disk").unwrap().ram);
    assert!(
        cfg.ei.is_some_and(|ei| ei.disk.fitted),
        "what it had is kept"
    );
    let note = note.expect("the app is told");
    for field in ["printer", "video", "ei.rs232"] {
        assert!(note.contains(field), "{field} in {note}");
    }
    let current = serde_json::to_string(&MachineConfig::base_16k()).unwrap();
    assert_eq!(
        Emu::stored_config(&current).unwrap().1,
        None,
        "nothing to say"
    );
    assert!(Emu::stored_config("{not json").is_err());

    let mut e = Emu::new(cfg, temp_root("stored-config"), Look::default()).unwrap();
    e.note(Some(note.clone()));
    assert_eq!(e.take_note(), Some(note));
    assert_eq!(e.take_note(), None, "once");
    e.shutdown();
}

/// The store's requests go out as the chat's do, so each app carries both with one carrier.
/// Each app had a carrier of its own for the store, and Android's let any scheme through.
#[test]
fn a_store_request_is_a_chat_request() {
    let mut e = emu("store-shape");
    e.store_open();
    let job: serde_json::Value = serde_json::from_str(&e.store_next().unwrap()).unwrap();
    assert_eq!(job["kind"], "fetch");
    assert_eq!(job["method"], "POST");
    assert_eq!(job["key"], "none");
    assert_eq!(job["cleartext"], false);
    assert_eq!(job["follow"], true);
    assert_eq!(job["timeout"], 30);
    assert!(job["url"]
        .as_str()
        .unwrap()
        .starts_with("https://retrostore.org/"));
    assert_eq!(
        job["headers"],
        serde_json::json!([["content-type", "application/octet-stream"]])
    );
    e.shutdown();
}

/// A store request comes back with its status, and anything but a 200 is a refusal that names
/// the host it came from, as the apps' own carriers said it.
#[test]
fn a_store_refusal_names_the_host() {
    let mut e = emu("store-refused");
    e.store_open();
    let job: serde_json::Value = serde_json::from_str(&e.store_next().unwrap()).unwrap();
    e.store_done(
        job["ticket"].as_u64().unwrap(),
        Ok((500, b"<html>".to_vec())),
    );
    let rows: serde_json::Value = serde_json::from_str(&e.store_rows()).unwrap();
    assert_eq!(rows["status"], "failed");
    // The tab's words come with the rows, from the store crate: both apps wrote them out.
    assert_eq!(rows["asking"], trs80_retrostore::ASKING);
    assert_eq!(rows["heading"], trs80_retrostore::titles_line(0));
    let why = rows["why"].as_str().unwrap();
    assert!(why.contains("retrostore.org answered 500"), "{why}");
    e.shutdown();
}

/// A link in the app's storage that leads out of it, or to nothing, is refused, as the agent's
/// sandbox refuses it. Only the folder holding a file was checked, so a link beside the
/// disks was followed by whatever read or wrote it.
#[cfg(unix)]
#[test]
fn a_link_out_of_the_storage_or_to_nothing_is_refused() {
    let e = emu("links");
    let outside = temp_root("links-outside");
    std::fs::write(outside.join("far.cas"), b"x").unwrap();
    std::fs::write(e.root.join("near.cas"), b"x").unwrap();
    std::os::unix::fs::symlink(outside.join("far.cas"), e.root.join("out.cas")).unwrap();
    std::os::unix::fs::symlink(e.root.join("gone.cas"), e.root.join("dangling.cas")).unwrap();
    std::os::unix::fs::symlink(e.root.join("near.cas"), e.root.join("inside.cas")).unwrap();
    assert!(e.resolve("out.cas").is_err(), "a link out was followed");
    assert!(
        e.resolve("dangling.cas").is_err(),
        "a link to nothing was followed"
    );
    assert!(
        e.resolve("inside.cas").is_ok(),
        "a link that stays inside still works"
    );
    assert!(e.resolve("near.cas").is_ok());
    assert!(e.resolve("new.cas").is_ok(), "a file not written yet");
    e.shutdown();
}

/// Two screenshots in a row are two files, named here rather than by each app. iOS named its
/// shots to the second, so a second shot within one replaced the first while both said they
/// were saved.
#[test]
fn two_screenshots_in_a_row_are_two_files() {
    let mut e = emu("two-shots");
    let first = e.screenshot("").unwrap();
    let second = e.screenshot("").unwrap();
    assert_ne!(first, second);
    assert!(first.exists() && second.exists());
    assert!(first.parent().is_some_and(|d| d.ends_with("shots")));
    e.shutdown();
}

/// A key the stick and a button both hold stays held until both let go, and so does one two
/// buttons hold. Each was posted on its own, on one plane, so letting go of a button mapped
/// to UP let UP go while the stick still held it up.
#[test]
fn a_key_held_twice_on_the_pad_stays_held_until_both_let_go() {
    const UP: u8 = 51;
    let mut e = emu("pad-shared");
    e.pad.buttons[0].code = UP;
    e.pad.buttons[1].code = UP;
    let up_held = |e: &Emu| {
        e.session.with(|c| {
            c.machine.run_cycles(20_000);
            c.machine.peek(0x3840) & 0x08 != 0
        })
    };
    e.pad_stick(0.0, -1.0);
    e.pad_button(0, true);
    e.pad_button(0, false);
    assert_ne!(e.pad_lit() & (1 << UP), 0, "the stick still holds UP");
    assert!(up_held(&e), "and so does the machine");
    e.pad_stick(0.0, 0.0);
    assert!(!up_held(&e));

    e.pad_button(0, true);
    e.pad_button(1, true);
    e.pad_button(0, false);
    assert!(up_held(&e), "the second button still holds UP");
    e.pad_button(1, false);
    assert!(!up_held(&e));
    assert_eq!(e.pad_lit(), 0);
    e.shutdown();
}

/// Letting go of everything lets go of the pad too, so the same press works again; and Load
/// State lets go of whatever the snapshot was holding.
///
/// `release_all` cleared the matrix's planes but not what the pad remembered holding, so the
/// same direction or button afterwards changed nothing and posted nothing. And a snapshot
/// keeps the keyboard as it was, so a state saved with a key down came back with it held,
/// with nothing drawn pressed to let it go.
#[test]
fn letting_go_lets_go_of_the_pad_and_a_loaded_state_holds_nothing() {
    const SPACE: u8 = 55;
    let mut e = emu("let-go");
    let space_held = |e: &Emu| e.session.with(|c| c.machine.peek(0x3840) & 0x80 != 0);
    e.pad_button(0, true);
    assert_ne!(e.pad_lit(), 0);
    e.release_all();
    assert_eq!(e.pad_lit(), 0, "the pad still thinks it is held");
    e.pad_button(0, true);
    assert_ne!(e.pad_lit(), 0, "and the same press works again");
    e.release_all();

    e.key(SPACE, true, keys::Source::Keyboard).unwrap();
    e.session.with(|c| c.machine.run_cycles(20_000));
    assert!(space_held(&e));
    e.save_state("held.snap").unwrap();
    e.key(SPACE, false, keys::Source::Keyboard).unwrap();
    e.load_state("held.snap").unwrap();
    e.session.with(|c| c.machine.run_cycles(20_000));
    assert!(!space_held(&e), "the snapshot's key is still down");
    e.shutdown();
}

/// A tap holds its key long enough for the ROM to see it, then lets it go, and lets the
/// latched SHIFT go after it. A screen reader's double-tap on a drawn key was a down and an up
/// in the same instant, which the ROM never saw.
#[test]
fn a_tap_holds_its_key_for_the_rom_then_lets_it_and_the_shift_go() {
    use trs80_core::TypingTiming;
    const A: u8 = 1;
    const SHIFT: u8 = 56;
    let e = emu("tap");
    e.session.with(|c| c.machine.run_cycles(20_000));
    let row = |e: &Emu, addr: u16| e.session.with(move |c| c.machine.peek(addr));
    let a_held = |e: &Emu| row(e, 0x3801) & 0x02 != 0;
    let shift_held = |e: &Emu| row(e, 0x3880) & 0x01 != 0;

    e.key(SHIFT, true, keys::Source::Keyboard).unwrap();
    e.tap(A, true).unwrap();
    let hold = TypingTiming::SAFE.hold;
    e.session.with(move |c| c.machine.run_cycles(hold / 2));
    assert!(a_held(&e), "let go before the ROM could see it");
    assert!(shift_held(&e), "SHIFT let go before the key");
    e.session.with(move |c| c.machine.run_cycles(hold));
    assert!(!a_held(&e), "the key is never let go");
    e.session
        .with(|c| c.machine.run_cycles(TypingTiming::SAFE.shift_lead * 2));
    assert!(!shift_held(&e), "the latched SHIFT is never let go");

    assert!(e.tap(200, false).is_err(), "no key there");
    e.shutdown();
}

/// Opening another document drops the undo of the model's edits, which were to the last one.
///
/// Both apps said a different document was open, and the chat was not told: Undo AI edit put
/// the last document's old text into this one, and the next Save wrote it over this file.
#[test]
fn opening_another_document_drops_the_undo_of_the_models_edits() {
    let mut e = emu("chat-other-document");
    let input = serde_json::json!({ "op": "replace", "old": "A,5", "new": "A,6" });
    asked(&mut e, "make it six", calls("trs80_editor", input));
    let job = next_job(&mut e);
    e.chat_editor(job["ticket"].as_u64().unwrap(), "\tLD\tA,5\n");
    let job = next_job(&mut e);
    e.chat_done(job["ticket"].as_u64().unwrap(), Ok((200, says("Done."))));

    e.edited(false);
    let state: serde_json::Value = serde_json::from_str(&e.chat_state()).unwrap();
    assert_eq!(state["undo"], true, "an edit to the same document keeps it");
    e.edited(true);
    assert_eq!(e.chat_undo(), None);
    e.shutdown();
}

/// The machine is replaced while one of the model's calls runs on it. The old machine stops
/// only once the call is done, without the app waiting for it, and the conversation goes on
/// with the new one. A machine shut down from under a call would panic the chat's worker:
/// on Android that aborts the app, and on iOS the conversation would wait on the call for
/// ever.
#[test]
fn a_new_machine_mid_call_keeps_the_conversation_and_the_old_one_stops_after_it() {
    let mut e = emu("chat-reconfigure");
    let input = serde_json::json!({ "ms": 1000, "watch": true });
    asked(&mut e, "run it", calls("trs80_run", input));
    let old = e.session.clone();
    let started = Instant::now();
    e.reconfigure(MachineConfig::base_16k()).unwrap();
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "the app never waits"
    );
    assert!(answers(&old), "the old machine is still there for the call");

    let job = next_job(&mut e);
    assert!(started.elapsed() >= Duration::from_millis(900));
    let turns = e.chat.as_ref().unwrap().turns();
    let trs80_chat::history::Turn::Results(results) = turns.last().unwrap() else {
        panic!("{turns:?}")
    };
    assert!(!results[0].error, "the call finished: {}", results[0].text);
    e.chat_done(job["ticket"].as_u64().unwrap(), Ok((200, says("It ran."))));
    let give_up = Instant::now() + Duration::from_secs(10);
    while answers(&old) {
        assert!(
            Instant::now() < give_up,
            "the old machine was never stopped"
        );
        std::thread::sleep(Duration::from_millis(5));
    }

    // And the next call is made on the new machine.
    assert!(e.chat_ask("where is it?"));
    let job = next_job(&mut e);
    let input = serde_json::json!({ "what": ["cpu"] });
    e.chat_done(
        job["ticket"].as_u64().unwrap(),
        Ok((200, calls("trs80_state", input))),
    );
    let job = next_job(&mut e);
    let turns = e.chat.as_ref().unwrap().turns();
    let trs80_chat::history::Turn::Results(results) = turns.last().unwrap() else {
        panic!("{turns:?}")
    };
    assert!(
        !results[0].error && results[0].text.contains("PC="),
        "{}",
        results[0].text
    );
    e.chat_done(
        job["ticket"].as_u64().unwrap(),
        Ok((200, says("At the prompt."))),
    );
    e.shutdown();
}

/// Freeing the machine while the model's call runs on it does not wait for the call, and
/// stops the machine once the call is done.
#[test]
fn freeing_the_machine_mid_call_stops_it_after_the_call() {
    let mut e = emu("chat-free");
    let input = serde_json::json!({ "ms": 1000, "watch": true });
    asked(&mut e, "run it", calls("trs80_run", input));
    // The call is under way once the worker has the machine busy; give it a moment to start.
    std::thread::sleep(Duration::from_millis(100));
    let session = e.session.clone();
    let started = Instant::now();
    e.shutdown();
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "the app never waits"
    );
    assert!(answers(&session), "the call still has its machine");
    let give_up = Instant::now() + Duration::from_secs(10);
    while answers(&session) {
        assert!(Instant::now() < give_up, "the machine was never stopped");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(started.elapsed() >= Duration::from_millis(800));
}

/// The settings' key check and list of models, as the app reads them: a key typed is checked
/// carrying that key, a refusal is said in the form in the provider's words, and a list leaves
/// out the models that cannot call tools, or says why it could not be had.
#[test]
fn the_settings_check_a_key_and_list_the_models() {
    let mut e = emu("chat-settings");
    assert_eq!(e.chat_version(), 0);
    assert!(
        e.chat_settings_do("list_again", "").is_err(),
        "not before the chat has begun"
    );
    assert!(e.chat_begin("nobody", "", "", "[]").is_err());
    e.chat_begin("openai", "", "", "[]").unwrap();
    assert_eq!(chat_want(&mut e).unwrap()["want"], "look_up");
    e.chat_settings_answer("look_up", "openai", "kept", "")
        .unwrap();

    // With a key kept and no model, the models are listed with the kept key, and those that
    // cannot call tools are left out.
    let job = next_job(&mut e);
    assert_eq!(job["key"], "kept");
    let list = br#"{"data":[{"id":"gpt-5","created":2},{"id":"whisper-1","created":3}]}"#;
    e.chat_done(job["ticket"].as_u64().unwrap(), Ok((200, list.to_vec())));
    let state: serde_json::Value = serde_json::from_str(&e.chat_state()).unwrap();
    assert_eq!(state["models"]["state"], "listed");
    assert_eq!(
        state["models"]["models"],
        serde_json::json!([{ "id": "gpt-5", "name": "gpt-5" }])
    );
    assert_eq!(state["models"]["best"], "gpt-5");

    // The form, opened, lists them again.
    e.chat_settings_do("open", "").unwrap();
    let job = next_job(&mut e);
    assert_eq!(job["key"], "kept");
    e.chat_done(job["ticket"].as_u64().unwrap(), Ok((200, list.to_vec())));

    // A key typed is checked carrying that key; a refusal is said in the provider's words.
    e.chat_settings_do("key", "sk-bad").unwrap();
    e.chat_settings_do("save", "").unwrap();
    let job = next_job(&mut e);
    assert_eq!(
        (&job["key"], &job["provider"]),
        (&"typed".into(), &"openai".into())
    );
    assert_eq!(job["auth"]["header"], "authorization");
    assert_eq!(job["auth"]["prefix"], "Bearer ");
    let refused = br#"{"error":{"message":"Incorrect API key provided."}}"#;
    e.chat_done(job["ticket"].as_u64().unwrap(), Ok((401, refused.to_vec())));
    let form = &chat_settings(&e)["form"];
    assert_eq!(
        form["said"]["text"],
        "The key was refused: Incorrect API key provided. (HTTP 401)"
    );
    assert_eq!(form["said"]["failed"], true);
    assert_eq!(form["saving"], "idle");

    // A list whose key could not be had says so, not that no answer came.
    e.chat_settings_do("list_again", "").unwrap();
    let job = next_job(&mut e);
    e.chat_unsent(job["ticket"].as_u64().unwrap(), KeyTrouble::NotKept);
    let state: serde_json::Value = serde_json::from_str(&e.chat_state()).unwrap();
    assert_eq!(state["models"]["state"], "failed");
    assert_eq!(
        state["models"]["why"],
        "No key is kept; add one in the chat's settings"
    );

    let providers: serde_json::Value = serde_json::from_str(&Emu::chat_providers_json()).unwrap();
    let ollama = &providers[5];
    assert_eq!(
        (&ollama["id"], &ollama["keyed"]),
        (&"ollama".into(), &false.into())
    );
    let open: Vec<&str> = providers
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["open_list"] == true)
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        open,
        ["openrouter", "ollama"],
        "the others' lists need the key"
    );
    e.shutdown();
}

/// The settings as the Chat page reads them.
fn chat_settings(e: &Emu) -> serde_json::Value {
    serde_json::from_str(&e.chat_settings()).unwrap()
}

/// The next thing the settings ask of the app.
fn chat_want(e: &mut Emu) -> Option<serde_json::Value> {
    e.chat_settings_want()
        .map(|w| serde_json::from_str(&w).unwrap())
}

/// The phones' chat settings run on the desktop's controller. With no key kept, the form opens
/// once the app says so. A key typed is checked, carried by its check and kept only once it
/// passes, and only then is the choice used, for the app to remember. The key is never in a
/// readout.
#[test]
fn the_chats_settings_run_on_the_shared_controller() {
    let mut e = emu("chat-settings-form");
    assert_eq!(e.chat_settings(), "{}", "nothing before the chat has begun");
    assert!(e.chat_settings_do("open", "").is_err());
    e.chat_begin("openai", "", "", "[]").unwrap();
    assert_eq!(
        chat_want(&mut e),
        Some(serde_json::json!({ "want": "look_up", "provider": "openai" }))
    );
    assert!(chat_settings(&e)["form"].is_null(), "not until it is known");
    e.chat_settings_answer("look_up", "openai", "none", "")
        .unwrap();
    let s = chat_settings(&e);
    assert_eq!(s["form"]["provider"], "openai", "opened by itself");
    assert_eq!(s["form"]["kept"], false);
    assert_eq!(s["hint"], "Add a key for OpenAI in Chat Settings.");

    e.chat_settings_do("key", " sk-good ").unwrap();
    assert_eq!(chat_settings(&e)["form"]["typed"], true);
    assert!(!e.chat_settings().contains("sk-good"), "never in a readout");
    e.chat_settings_do("save", "").unwrap();
    assert_eq!(chat_settings(&e)["form"]["saving"], "checking");
    let job = next_job(&mut e);
    assert_eq!(job["key"], "typed");
    assert_eq!(e.chat_typed_key("openai").as_deref(), Some("sk-good"));
    let list = br#"{"data":[{"id":"gpt-5","created":2}]}"#;
    e.chat_done(job["ticket"].as_u64().unwrap(), Ok((200, list.to_vec())));
    assert_eq!(
        chat_want(&mut e),
        Some(serde_json::json!({ "want": "keep", "provider": "openai", "key": "sk-good" }))
    );
    assert_eq!(chat_settings(&e)["form"]["saving"], "keeping");
    assert_eq!(chat_want(&mut e), None, "nothing in use has changed yet");

    e.chat_settings_answer("keep", "openai", "done", "")
        .unwrap();
    let s = chat_settings(&e);
    assert!(s["form"].is_null(), "closed once it is kept");
    // Save fills in Ollama's address on the device when none was given, as the desktop does.
    let ollama = trs80_chat::providers::OLLAMA_ADDRESS;
    assert_eq!(
        chat_want(&mut e),
        Some(serde_json::json!({
            "want": "remember", "provider": "openai", "model": "", "address": ollama,
        }))
    );
    // With no model, the list is asked for, and the newest is chosen and remembered.
    let job = next_job(&mut e);
    assert_eq!(job["key"], "kept");
    e.chat_done(job["ticket"].as_u64().unwrap(), Ok((200, list.to_vec())));
    assert_eq!(chat_want(&mut e).unwrap()["model"], "gpt-5");
    assert_eq!(chat_want(&mut e), None, "said once");
    assert_eq!(chat_settings(&e)["hint"], "Ask OpenAI, gpt-5.");
}

/// A keystore that will not answer is said in the form, as the desktop says it; an action or a
/// want this build does not know is refused rather than ignored.
#[test]
fn the_chats_settings_say_what_the_keystore_refused() {
    let mut e = emu("chat-settings-refused");
    e.chat_begin("anthropic", "claude-test", "", "[]").unwrap();
    assert_eq!(chat_want(&mut e).unwrap()["want"], "look_up");
    e.chat_settings_do("open", "").unwrap();
    e.chat_settings_answer("look_up", "anthropic", "failed", "the keystore is locked")
        .unwrap();
    let said = &chat_settings(&e)["form"]["said"];
    assert_eq!(said["failed"], true);
    assert!(
        said["text"]
            .as_str()
            .unwrap()
            .contains("the keystore is locked"),
        "{said}"
    );
    assert!(e
        .chat_settings_do("dance", "")
        .unwrap_err()
        .contains("dance"));
    assert!(e
        .chat_settings_answer("dance", "anthropic", "done", "")
        .is_err());
    assert!(e.chat_settings_do("provider", "nobody").is_err());
}

/// An Ollama off the device, from what the app remembered, is not sent anything until the person
/// presses Save on it; then it is confirmed, for the app to remember for the next run.
#[test]
fn an_ollama_off_the_device_is_confirmed_before_it_is_used() {
    let mut e = emu("chat-settings-ollama");
    e.chat_begin("ollama", "qwen3", "http://10.0.0.5:11434", "[]")
        .unwrap();
    assert_eq!(chat_settings(&e)["confirm"], true);
    e.chat_settings_do("confirm", "").unwrap();
    let said = chat_settings(&e)["form"]["said"]["text"].clone();
    assert!(said.as_str().unwrap().contains("10.0.0.5"), "{said}");
    assert!(e.chat_next().is_none(), "nothing is sent before Save");
    e.chat_settings_do("save", "").unwrap();
    let job = next_job(&mut e);
    assert!(job["url"]
        .as_str()
        .unwrap()
        .starts_with("http://10.0.0.5:11434"));
    let tags = br#"{"models":[]}"#;
    e.chat_done(job["ticket"].as_u64().unwrap(), Ok((200, tags.to_vec())));
    assert_eq!(
        chat_want(&mut e),
        Some(serde_json::json!({ "want": "confirmed", "addresses": ["http://10.0.0.5:11434"] }))
    );
    assert_eq!(chat_settings(&e)["confirm"], false);
    // Confirmed on an earlier run, it goes ahead.
    let mut again = emu("chat-settings-ollama-again");
    again
        .chat_begin(
            "ollama",
            "qwen3",
            "http://10.0.0.5:11434",
            r#"["http://10.0.0.5:11434"]"#,
        )
        .unwrap();
    assert_eq!(chat_settings(&again)["confirm"], false);
}

/// The About page's lines are the desktop's: the name, the copyright lines from the licence, and
/// where to report; the Licences are the files the repository holds.
#[test]
fn the_about_page_says_what_the_desktop_says() {
    let about: serde_json::Value = serde_json::from_str(&Emu::about_json()).unwrap();
    assert_eq!(about["name"], "TRS-80 Model I");
    assert_eq!(about["report"], trs80_host::notice::REPORT_AT);
    assert_eq!(
        about["copyright"],
        serde_json::json!(trs80_host::notice::copyright())
    );
    let licences: serde_json::Value = serde_json::from_str(&Emu::licences_json()).unwrap();
    let titles: Vec<&str> = licences["licences"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["LICENSE", "NOTICE.md"]);
    assert!(licences["licences"][0]["text"]
        .as_str()
        .unwrap()
        .contains("MIT License"));
}

/// A machine whose `4020` points into video RAM has a cursor there; one whose `4020` points
/// elsewhere has none. Paused, so the ROM's own printing cannot move it back, and the view is
/// republished after every job; this waits for that.
#[test]
fn the_cursor_is_where_4020_points_or_nothing() {
    let mut e = Emu::new(
        MachineConfig::base_16k(),
        temp_root("cursor"),
        Look::default(),
    )
    .unwrap();
    e.pause();
    let point = |e: &Emu, hi: u8| {
        e.session.with(move |c| {
            c.machine.poke(0x4020, 0x45);
            c.machine.poke(0x4021, hi);
        });
    };
    let settles = |e: &Emu, want: Option<(u8, u8)>| {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while e.cursor() != want && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        e.cursor()
    };
    point(&e, 0x3C);
    assert_eq!(settles(&e, Some((5, 1))), Some((5, 1)));
    point(&e, 0x80);
    assert_eq!(settles(&e, None), None);
}

/// What the repair put right in a stored pad reaches the app, to be said: it was thrown away by a
/// first repair and looked for again in a second, which found nothing.
#[test]
fn a_repaired_pad_says_what_was_put_right() {
    let mut e = Emu::new(
        MachineConfig::base_16k(),
        temp_root("repair"),
        Look::default(),
    )
    .unwrap();
    let fixed = e.set_pad(r#"{"opacity":250,"buttons":[{"code":200,"label":"?"}]}"#);
    assert!(fixed.iter().any(|f| f.contains("opacity")), "{fixed:?}");
    assert!(fixed.iter().any(|f| f.starts_with("button 1")), "{fixed:?}");
    assert!(
        e.set_pad(&e.pad().to_json()).is_empty(),
        "a sound pad needs nothing"
    );
}

/// Moving a button to another key on the sheet moves its label with it, unless it was typed.
#[test]
fn a_button_moved_to_another_key_takes_that_keys_name() {
    let mut e = Emu::new(
        MachineConfig::base_16k(),
        temp_root("labels"),
        Look::default(),
    )
    .unwrap();
    let mut p = e.pad().clone();
    p.buttons[0].code = trs80_core::Key::Enter as u8;
    e.set_pad(&p.to_json());
    assert_eq!(e.pad().buttons[0].label, "ENTER");
}

/// A controller is a third hand on the same keys: a key it and the drawn pad both hold stays down
/// until both let go, and letting the pad go lets the controller go too.
#[test]
fn a_controller_and_the_drawn_pad_hold_a_key_together() {
    let mut e = Emu::new(
        MachineConfig::base_16k(),
        temp_root("controller"),
        Look::default(),
    )
    .unwrap();
    let space = 1u64 << (trs80_core::Key::Space as u8);
    e.pad_button(0, true);
    e.pad_control(crate::abi::PAD_CONTROL_A as usize, true);
    e.pad_button(0, false);
    assert_eq!(e.pad_lit() & space, space, "the controller still holds it");
    e.pad_control(crate::abi::PAD_CONTROL_A as usize, false);
    assert_eq!(e.pad_lit() & space, 0);

    e.pad_axes([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    e.pad_control(crate::abi::PAD_CONTROL_DPAD_UP as usize, true);
    assert_ne!(e.pad_lit(), 0);
    e.pad_release();
    assert_eq!(e.pad_lit(), 0, "released with the pad");
}

/// An edit from the sheet carries no profiles and lands in the one in use; a whole stored pad
/// brings its own; and switching lets go of what was held.
#[test]
fn profiles_survive_edits_and_come_back_whole() {
    use crate::abi::{pad_profile, PAD_PROFILE_NEW, PAD_PROFILE_SWITCH};
    let mut e = Emu::new(
        MachineConfig::base_16k(),
        temp_root("profiles"),
        Look::default(),
    )
    .unwrap();
    pad_profile(&mut e, PAD_PROFILE_NEW, 0, "Frogger").unwrap();
    // The sheet's edit: the app's JSON has no profiles in it.
    let mut v: serde_json::Value = serde_json::from_str(&e.pad().to_json()).unwrap();
    v.as_object_mut().unwrap().remove("profiles");
    v["stick"]["up"] = serde_json::json!(trs80_core::Key::I as u8);
    e.set_pad(&v.to_string());
    assert_eq!(e.pad().profiles.len(), 2, "the list was kept");
    assert_eq!(
        e.pad().profiles[1].mapping.stick.up,
        trs80_core::Key::I as u8
    );

    // A whole pad, as stored and handed back at launch.
    let stored = e.pad().to_json();
    let mut f = Emu::new(
        MachineConfig::base_16k(),
        temp_root("profiles2"),
        Look::default(),
    )
    .unwrap();
    assert!(f.set_pad(&stored).is_empty());
    assert_eq!(f.pad(), e.pad());

    e.pad_button(0, true);
    assert_ne!(e.pad_lit(), 0);
    let said = pad_profile(&mut e, PAD_PROFILE_SWITCH, 0, "").unwrap();
    assert_eq!(said, r#"switched to the "Default" profile"#);
    assert_eq!(e.pad_lit(), 0, "let go before the keys changed");
    assert_eq!(e.pad().stick.up, trs80_core::Key::Up as u8);
    assert!(pad_profile(&mut e, 9, 0, "").is_err());
    assert!(pad_profile(&mut e, PAD_PROFILE_SWITCH, -1, "").is_err());
}
