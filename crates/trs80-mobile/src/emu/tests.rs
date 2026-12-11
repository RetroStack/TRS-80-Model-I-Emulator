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
