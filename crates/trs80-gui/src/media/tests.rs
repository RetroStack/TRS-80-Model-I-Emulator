use super::*;
use crate::testkit::{self, said, Scratch};

/// F5 is offered only for drive 0, the only drive the ROM boots from. It was offered for
/// every drive, and on drive 1 it reboots from drive 0 and ends the DOS session the disk
/// was put in for.
#[test]
fn only_a_disk_in_drive_zero_is_told_to_press_f5() {
    let dir = testkit::Scratch::new("f5");
    let mut app = testkit::app(trs80_core::MachineConfig::ei_48k_disk(), Speed::Paused);
    assert!(app.insert_disk(1, dir.disk("data.dsk")));
    let said = testkit::said(&app);
    assert!(!said.contains("F5"), "{said}");
    assert!(app.insert_disk(0, dir.disk("boot.dsk")));
    let said = testkit::said(&app);
    assert!(said.contains("F5"), "{said}");
    app.session.shutdown();
}

/// A swap whose new disk will not go in says the old one came out. Only the failure was
/// said, so the drive was empty with nothing to say why, and a disk written to had been put
/// back without a word.
#[test]
fn a_swap_that_fails_says_the_old_disk_came_out() {
    let dir = Scratch::new("swap-fails");
    let mut app = testkit::app(trs80_core::MachineConfig::ei_48k_disk(), Speed::Paused);
    assert!(app.insert_disk(0, dir.disk("old.dsk")));
    assert!(!app.insert_disk(0, dir.0.join("missing.dsk")));
    let said = testkit::said(&app);
    assert!(
        said.contains("old.dsk") && said.contains("missing.dsk"),
        "{said}"
    );
    app.session.shutdown();
}

/// A media-library label is found in the library, even with a file of that name where the
/// window started. The file there won, so a library row could load a different disk.
#[test]
fn a_library_label_is_found_in_the_library_first() {
    let lib = Scratch::new("label-first");
    let name = format!("label-first-{}.dsk", std::process::id());
    std::fs::write(lib.0.join(&name), b"library").unwrap();
    std::fs::write(&name, b"here").unwrap();
    let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
    app.library_window.media_dir = lib.0.display().to_string();
    let found = app.media_path(std::path::Path::new(&name));
    let _ = std::fs::remove_file(&name);
    assert_eq!(
        found.and_then(|p| p.canonicalize().ok()),
        lib.0.join(&name).canonicalize().ok()
    );
    app.session.shutdown();
}

/// Two files dropped at once are both named. Each one's message replaced the one before,
/// so only the last file's result was ever seen: a refusal for the first was gone.
#[test]
fn two_dropped_files_are_both_named() {
    let dir = Scratch::new("drop-two");
    let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Unthrottled);
    let notes = dir.0.join("notes.txt");
    std::fs::write(&notes, b"not media").unwrap();
    app.take_several(vec![notes, dir.tape("game.cas")]);
    let status = app.status.as_ref().expect("a summary");
    assert!(status.failed(), "one was refused: {}", status.text);
    assert!(status.text.contains("notes.txt"), "{}", status.text);
    assert!(status.text.contains("game.cas"), "{}", status.text);
    // Each file's own message is still there to read.
    assert!(app.messages.iter().count() >= 3);
    app.session.shutdown();
}

/// Open… sends a source to the assembler and everything else to the machine, and its dialog
/// offers every kind of file the machine reads.
#[test]
fn open_sends_each_file_where_it_belongs() {
    use std::path::Path;
    for name in ["game.asm", "GAME.Z80"] {
        assert_eq!(opens_in(Path::new(name)), Opens::Assembler, "{name}");
    }
    for name in [
        "prog.bas", "prog.cmd", "boot.dsk", "boot.dmk", "game.cas", "game.wav",
    ] {
        assert_eq!(opens_in(Path::new(name)), Opens::Machine, "{name}");
    }
    for ext in trs80_host::media::EXTENSIONS {
        let media = Media::of_path(Path::new(&format!("x.{ext}")));
        assert!(
            !matches!(media, Media::Unknown(_)),
            ".{ext} is offered but not read"
        );
    }
}

/// A disk is named by its file going in and coming out. An empty drive's message named the
/// whole path, and a swap only the file.
#[test]
fn a_disk_is_named_by_its_file_in_and_out() {
    let dir = Scratch::new("named");
    let mut app = testkit::app(trs80_core::MachineConfig::ei_48k_disk(), Speed::Unthrottled);
    assert!(app.insert_disk(0, dir.disk("game.dsk")));
    assert_eq!(said(&app), "drive 0: game.dsk — press F5 to boot it");
    assert!(app.insert_disk(0, dir.disk("other.dsk")));
    assert_eq!(
        said(&app),
        "drive 0: other.dsk replaced game.dsk — press F5 to boot it"
    );
    app.session.shutdown();
}

/// "Load and start" starts only a program that names where to start.
///
/// The entry point was kept from whatever loaded last, so a source with no `END <addr>`
/// loaded and then jumped into the program before it, saying "started at" its address.
#[test]
fn load_and_start_does_not_start_at_the_last_programs_entry() {
    let dir = Scratch::new("load-and-start");
    let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Unthrottled);
    let first = dir.0.join("first.asm");
    std::fs::write(&first, "\tORG\t7D00h\nstart:\tJR\tstart\n\tEND\tstart\n").unwrap();
    app.accept_file(first, true);
    assert!(said(&app).contains("started at 0x7D00"), "{}", said(&app));

    let second = dir.0.join("second.asm");
    std::fs::write(&second, "\tORG\t7000h\n\tLD\tA,2\n\tRET\n").unwrap();
    app.accept_file(second, true);
    let msg = said(&app);
    assert!(!msg.contains("started at"), "{msg}");
    assert!(msg.contains("not started"), "and says why: {msg}");
    app.session.shutdown();
}

/// Picking a second tape replaces the first, rather than refusing.
///
/// The reported problem: the window was the only door that refused. Every layer under
/// it — `TapeHost::insert`, `Cassette::insert` — has always been replace-and-rewind,
/// and the agent's own tape tool has always swapped. The message has to name what came
/// out, because that is the one fact the window no longer shows anywhere.
#[test]
fn a_second_tape_replaces_the_first() {
    let dir = Scratch::new("tape-swap");
    let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Unthrottled);

    app.accept_file(dir.tape("first.cas"), false);
    assert!(said(&app).contains("deck 0"), "{}", said(&app));
    let loaded = app.session.with(|c| c.tape.decks[0].path.clone());
    assert!(loaded.is_some(), "the first tape should be in deck 0");

    app.accept_file(dir.tape("second.cas"), false);
    let msg = said(&app);
    assert!(msg.contains("second.cas"), "the new tape: {msg}");
    assert!(msg.contains("replaced"), "and that it replaced one: {msg}");
    assert!(msg.contains("first.cas"), "naming the old one: {msg}");

    let now = app.session.with(|c| c.tape.decks[0].label.clone());
    assert_eq!(now, "second.cas", "the deck should hold the new tape");
    app.session.shutdown();
}

/// A listed file that cannot be loaded is refused, and the one beside it loads.
///
/// This used to drive `select_media`, the dropdown's pick-is-the-load rule, which
/// went with the dropdown. The rule that survived it is the media window's: every row
/// asks `Media::why_not` first, and a file that answers gets a disabled button
/// carrying the reason instead of a load that fails afterwards. A `.bin` is the case
/// worth pinning — it is deliberately *listed* rather than hidden, because a file you
/// can see and cannot use is less confusing than one that vanished, but it carries no
/// load address and must never reach the machine.
#[test]
fn a_listed_file_that_cannot_be_loaded_is_refused() {
    let dir = Scratch::new("pick");
    dir.tape("game.cas");
    std::fs::write(dir.0.join("raw.bin"), vec![0u8; 32]).unwrap();

    let mut app = testkit::app_with(
        trs80_core::MachineConfig::base_16k(),
        Speed::Unthrottled,
        vec![dir.0.clone()],
        None,
    );

    let rows: Vec<(String, trs80_host::Media)> = app
        .media_scan_now()
        .items
        .iter()
        .map(|i| (i.label.clone(), i.media.clone()))
        .collect();
    let find = |name: &str| {
        rows.iter()
            .find(|(l, _)| l.ends_with(name))
            .unwrap_or_else(|| panic!("{name} should be in the scan"))
    };

    // The gate the window's rows are drawn from.
    let (raw_label, raw) = find("raw.bin");
    assert!(
        raw.why_not().is_some(),
        "a .bin carries no load address and should be refused with a reason"
    );
    let (tape_label, tape) = find("game.cas");
    assert!(tape.why_not().is_none(), "a .cas is loadable");

    // And the button behind that gate does load it.
    app.accept_file(std::path::PathBuf::from(tape_label), false);
    assert_eq!(
        app.session.with(|c| c.tape.decks[0].label.clone()),
        "game.cas",
        "the tape should be in the deck"
    );

    // The refused one leaves the deck alone even if it is pressed anyway.
    app.accept_file(std::path::PathBuf::from(raw_label), false);
    assert_eq!(
        app.session.with(|c| c.tape.decks[0].label.clone()),
        "game.cas",
        "a .bin must not disturb the deck"
    );
    app.session.shutdown();
}

/// A tape the machine is in the middle of reading is the one swap that is refused.
///
/// `Cassette::insert` rewinds, and the ROM's read loop at `0241` spins on the port
/// with no BREAK check and no timeout — so a tape pulled out mid-load leaves it on
/// the new tape's lead-in for good, recoverable only by Reset. Allowing the swap is
/// what created this path, so the guard is part of the same change.
#[test]
fn a_tape_the_machine_is_reading_is_not_swapped() {
    let dir = Scratch::new("tape-motor");
    let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Unthrottled);
    app.accept_file(dir.tape("playing.cas"), false);

    // Start the motor on the deck the machine selects.
    app.session.with(|c| {
        let now = c.machine.cycles();
        c.machine.cassette_mut().set_motor(now, true);
    });
    app.accept_file(dir.tape("intruder.cas"), false);

    let msg = said(&app);
    assert!(msg.contains("reading"), "it should say why: {msg}");
    let still = app.session.with(|c| c.tape.decks[0].label.clone());
    assert_eq!(still, "playing.cas", "the tape must not have changed");

    // With the motor off it swaps as normal, so the guard is narrow.
    app.session.with(|c| {
        let now = c.machine.cycles();
        c.machine.cassette_mut().set_motor(now, false);
    });
    app.accept_file(dir.tape("intruder.cas"), false);
    let now = app.session.with(|c| c.tape.decks[0].label.clone());
    assert_eq!(now, "intruder.cas");
    app.session.shutdown();
}

/// A disk swap takes the old one out properly rather than overwriting the slot.
///
/// `DiskHost::insert` replaces a drive's path and format without writing anything
/// back, so a swap that skipped the eject would drop every sector the machine had
/// written. Going through `eject` is what the Storage pane's own button does.
#[test]
fn a_second_disk_replaces_the_first_through_an_eject() {
    let dir = Scratch::new("disk-swap");
    let mut app = testkit::app(trs80_core::MachineConfig::ei_48k_disk(), Speed::Unthrottled);

    // This machine has two drives on the cable, and a free one always wins over a
    // swap — so filling both is what it takes to reach the swap at all.
    app.accept_file(dir.disk("first.dsk"), false);
    assert_eq!(
        app.session.with(|c| c.disk.drives[0].label.clone()),
        "first.dsk"
    );
    app.accept_file(dir.disk("second.dsk"), false);
    assert_eq!(
        app.session.with(|c| c.disk.drives[1].label.clone()),
        "second.dsk",
        "the second disk should take the free drive, not replace the first"
    );

    // Both full: now it swaps, into the lowest fitted drive.
    app.accept_file(dir.disk("third.dsk"), false);
    let msg = said(&app);
    assert!(msg.contains("third.dsk"), "the new disk: {msg}");
    assert!(msg.contains("replaced"), "and that it replaced one: {msg}");
    assert!(msg.contains("first.dsk"), "naming the old one: {msg}");

    let now = app.session.with(|c| c.disk.drives[0].label.clone());
    assert_eq!(now, "third.dsk", "drive 0 should hold the new disk");
    // A clean disk reports nothing written back, which is the branch that proves
    // `eject` ran — `insert` alone could not have told us either way.
    assert!(
        !msg.contains("changes written back"),
        "nothing was dirty: {msg}"
    );
    app.session.shutdown();
}

/// A machine with no controller says so rather than pretending to mount.
#[test]
fn a_disk_needs_a_controller() {
    let dir = Scratch::new("disk-none");
    let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Unthrottled);
    app.accept_file(dir.disk("nowhere.dsk"), false);
    assert!(
        said(&app).contains("controller") || said(&app).contains("drive"),
        "{}",
        said(&app)
    );
    app.session.shutdown();
}

/// A disk goes only in a drive that is on the cable.
///
/// The regression this pins: `disk_view` reports `None` for "absent" as well as
/// "empty", so taking the first `None` put a disk in drive 2 of a two-drive machine.
/// It reported success, and the restart plan then called it a removed drive.
#[test]
fn a_disk_never_goes_in_a_drive_that_is_not_fitted() {
    // Two drives fitted, both full. There is nowhere for it to go.
    let present = [true, true, false, false];
    let empty = [false, false, true, true];
    assert_eq!(first_free_drive(&present, &empty), None);

    // Drive 0 full, drive 1 fitted and empty.
    assert_eq!(
        first_free_drive(&[true, true, false, false], &[false, true, true, true]),
        Some(1)
    );
    // A machine with no controller has nowhere at all.
    assert_eq!(first_free_drive(&[], &[true, true, true, true]), None);
    // And a gap in the middle is honoured: drive 1 absent, drive 2 fitted.
    assert_eq!(
        first_free_drive(&[false, false, true, false], &[true, true, true, true]),
        Some(2)
    );
}

/// A machine with no Expansion Interface has exactly one deck.
///
/// Deck 1 is selected by the EI's latch, so a tape put there on a stock machine is
/// one `CLOAD` will never read — and the window used to say "tape in deck 1" as
/// though it had worked.
#[test]
fn the_second_deck_needs_an_expansion_interface() {
    // Deck 0 full, no EI: nowhere to put it, rather than deck 1.
    assert_eq!(first_free_deck(&[false, true], false), None);
    // The same machine with an EI can use deck 1.
    assert_eq!(first_free_deck(&[false, true], true), Some(1));
    // Deck 0 free is deck 0 either way.
    assert_eq!(first_free_deck(&[true, true], false), Some(0));
    assert_eq!(first_free_deck(&[true, true], true), Some(0));
    // Both full, with an EI: still nowhere.
    assert_eq!(first_free_deck(&[false, false], true), None);
}

/// A tape always has somewhere to go, and a free deck still wins.
///
/// The fallback lives here rather than inside `first_free_deck` because that rule —
/// "empty *and* reachable" — is still what the caption and the panel want to know.
#[test]
fn a_full_deck_is_swapped_rather_than_refused() {
    // A free deck is preferred, so nothing that works today starts clobbering.
    assert_eq!(deck_for_tape(&[true, true], false), 0);
    assert_eq!(deck_for_tape(&[false, true], true), 1);
    // Full: deck 0, which is the one the caption can promise.
    assert_eq!(deck_for_tape(&[false, false], true), 0);
    // No EI means deck 1 is unreachable, so a full deck 0 is swapped rather than
    // a tape being put somewhere the machine cannot read it.
    assert_eq!(deck_for_tape(&[false, true], false), 0);
}

/// A disk goes in a fitted drive or nowhere, swapping only within the cable.
#[test]
fn a_disk_still_never_lands_in_a_drive_that_is_not_fitted() {
    let fitted = [true, true, false, false];
    // Free drives first.
    assert_eq!(drive_for_disk(&fitted, &[true, true, true, true]), Some(0));
    assert_eq!(drive_for_disk(&fitted, &[false, true, true, true]), Some(1));
    // Both fitted drives full: swap the lowest fitted one, never drive 2.
    assert_eq!(
        drive_for_disk(&fitted, &[false, false, true, true]),
        Some(0)
    );
    // Nothing on the cable is the one case that is still refused.
    assert_eq!(drive_for_disk(&[false; 4], &[true; 4]), None);
}
