//! Every system ROM this repository ships, booted and exercised.
//!
//! `roms/system/` holds eight images and, until this file existed, ran exactly one of
//! them: `Roms::embedded()` is Level II v1.3, and every integration test used it. The
//! other seven were covered only by assertions about their *length* — nothing ever put
//! a CPU on them.
//!
//! That gap is how a claim like "CLOAD never completes on Level II v1.0-v1.2" can stand
//! for months without anyone able to confirm or refute it. `cload_completes_on_every_level_two_rom`
//! is the answer to that particular claim, and the rest of this file is the answer to
//! the next one.

mod common;

use common::{booted_with_rom, command, machine_with_rom, screen, wait_for, SystemRom};
use std::sync::Arc;
use trs80_core::{CasEvent, MachineConfig, TapeImage};
use trs80_tape::{file, pulse, pulse::Geometry};

const TXTTAB: u16 = 0x40A4;
const VARTAB: u16 = 0x40F9;

macro_rules! rom {
    ($name:literal) => {
        SystemRom {
            name: $name,
            image: include_bytes!(concat!("../../../roms/system/", $name, ".bin")),
        }
    };
}

/// Every image in `roms/system/`, in the order the files are listed there.
const ALL: [SystemRom; 8] = [
    rom!("level1"),
    rom!("level2-v1.0"),
    rom!("level2-v1.1a"),
    rom!("level2-v1.1b"),
    rom!("level2-v1.2"),
    rom!("level2-v1.3"),
    rom!("level2-v1.3-patched"),
    rom!("diagnostic"),
];

/// The ROMs that reach Level II BASIC. Level I has its own BASIC and its own tape
/// format; the diagnostic ROM has neither.
const LEVEL_TWO: [SystemRom; 6] = [
    rom!("level2-v1.0"),
    rom!("level2-v1.1a"),
    rom!("level2-v1.1b"),
    rom!("level2-v1.2"),
    rom!("level2-v1.3"),
    rom!("level2-v1.3-patched"),
];

const LEVEL1: SystemRom = rom!("level1");

/// Each image in `roms/system/` is named by its SHA-256, and one byte changed is not one.
/// Nothing said which ROM was running: the setup window showed a path, and the README
/// listed md5 prefixes a person could not check a dump against.
#[test]
fn each_system_rom_is_named_and_a_changed_one_is_not() {
    let mut names = std::collections::HashSet::new();
    for rom in ALL {
        let name = trs80_core::Roms::identify(rom.image)
            .unwrap_or_else(|| panic!("{} is not named", rom.name));
        assert!(names.insert(name), "{name} names two images");
        let mut changed = rom.image.to_vec();
        changed[0x100] ^= 1;
        assert_eq!(trs80_core::Roms::identify(&changed), None, "{}", rom.name);
    }
}

// ---- what each ROM says when it starts -------------------------------------------

/// The ready prompt is ROM-specific, and code that matches on `MEM SIZE` works on two
/// of the eight images.
///
/// `crates/trs80-cli/src/main.rs` has documented this in a comment since before any
/// test could have caught it being wrong. This is that comment, made executable.
#[test]
fn every_rom_reaches_its_own_prompt() {
    for rom in &ALL {
        let mut m = machine_with_rom(MachineConfig::base_16k(), rom);
        let needle = match rom.name {
            // v1.3 shortened the prompt; everything before it spelled the word out.
            "level2-v1.3" | "level2-v1.3-patched" => "MEM SIZE?",
            "level2-v1.0" | "level2-v1.1a" | "level2-v1.1b" | "level2-v1.2" => "MEMORY SIZE?",
            // Level I asks nothing and drops straight into BASIC.
            "level1" => "READY",
            // The test ROM never reaches BASIC at all. It names its authors instead.
            "diagnostic" => "TEST ROM",
            other => panic!("no prompt recorded for {other}"),
        };
        wait_for(&mut m, needle, 4000.0);
    }
}

/// `MEM SIZE?` is not a substring of `MEMORY SIZE?`, which is exactly the trap.
///
/// A helper that waits on the v1.3 spelling hangs forever on v1.0-v1.2 rather than
/// failing usefully, so the distinction is worth pinning on its own.
#[test]
fn the_two_prompt_spellings_do_not_match_each_other() {
    assert!(!"MEMORY SIZE?".contains("MEM SIZE?"));
    // What both have in common, and what `booted_with_rom` therefore waits on.
    assert!("MEMORY SIZE?".contains("SIZE?"));
    assert!("MEM SIZE?".contains("SIZE?"));
}

/// Level I and the diagnostic ROM are four kilobytes with open bus above them.
///
/// The short-ROM path was covered for length only; this is the first test that reads
/// the address space it produces.
#[test]
fn a_four_kilobyte_rom_leaves_the_space_above_it_open() {
    for rom in ALL.iter().filter(|r| r.image.len() == 4096) {
        assert!(
            rom.name == "level1" || rom.name == "diagnostic",
            "{} is 4K and this test did not expect it to be",
            rom.name
        );
        let m = machine_with_rom(MachineConfig::base_16k(), rom);
        // Inside the fitted device.
        let low: u32 = (0..0x1000).map(|a| m.peek(a) as u32).sum();
        assert!(low > 0, "{}: the lower 4K is empty", rom.name);
        // Above it, where no device answers.
        let high: u32 = (0x1000..0x2000).map(|a| m.peek(a) as u32).sum();
        assert_eq!(
            high,
            0xFF * 0x1000,
            "{}: something answers above 4K",
            rom.name
        );
    }
}

// ---- BASIC runs on all of them ---------------------------------------------------

/// Every Level II ROM gets to a prompt and evaluates an expression.
#[test]
fn every_level_two_rom_runs_basic() {
    for rom in &LEVEL_TWO {
        let mut m = booted_with_rom(MachineConfig::base_16k(), rom);
        command(&mut m, "PRINT 6*7\n", 4_000.0);
        assert!(
            screen(&m).contains("42"),
            "{}: screen:\n{}",
            rom.name,
            screen(&m)
        );
    }
}

// ---- the cassette claim ----------------------------------------------------------

fn program_image(m: &trs80_core::Machine) -> Vec<u8> {
    let (start, end) = (m.read_u16(TXTTAB), m.read_u16(VARTAB));
    (start..end).map(|a| m.peek(a)).collect()
}

/// CLOAD reads a tape synthesised from a `.CAS` image on every Level II ROM.
///
/// This was ignored as a known defect: on v1.0 to v1.2 CLOAD read the whole tape and sat
/// at `0243h`, the clock-pulse wait, still asking for more. What the investigation found,
/// so nobody repeats it:
///
/// - The bit and byte primitives were never the problem. Slots 1-4 are byte-identical
///   over `01F0-02B0`; driving `0296h` and `0235h` from a stub reads the whole payload on
///   all six ROMs.
/// - The difference is in ROM B's CLOAD at `2C1F`. v1.0 to v1.2 call `0293h`, which starts
///   the motor and finds the sync byte, *first*, and only then work out the argument and
///   run NEW; v1.3 does all of that before looking at the tape. So on v1.0 the tape keeps
///   moving through the argument and NEW, and the first `D3` of the header arrives before
///   the ROM is back in its bit loop. Locked on late, every bit after it was framed wrong,
///   and the hunt for `D3 D3 D3` never ended.
/// - A tape the machine writes has room for that: `CSAVE` writes the sync byte and then
///   works out its file name before the header, which leaves 2,037 T-states of silence. A
///   `.CAS` file keeps the bytes and not the silence, so `trs80_tape::cas_to_pulses` now
///   puts it back (`SYNC_PAUSE`).
/// - Even with the silence v1.0 missed by about 25 T-states, because a clear could wipe the
///   latch the instant after a pulse arrived. On the machine a pulse holds the latch's set
///   side while it is on the wire, which is why the ROM's bit reader waits the pulse out
///   before clearing (`PULSE_HOLD`); `every_level_two_rom_reads_back_its_own_recording`
///   pins that half.
#[test]
fn cload_completes_on_every_level_two_rom() {
    for rom in &LEVEL_TWO {
        assert!(
            cload_round_trip(rom),
            "{}: CLOAD did not restore the program",
            rom.name
        );
    }
}

/// Type a program, save it to a synthesised tape, `NEW`, and `CLOAD` it back.
///
/// Returns whether the program came back.
fn cload_round_trip(rom: &SystemRom) -> bool {
    let mut m = booted_with_rom(MachineConfig::base_16k(), rom);
    command(&mut m, "10 PRINT\"HI\"\n", 4_000.0);
    command(&mut m, "20 END\n", 4_000.0);
    let image = program_image(&m);

    command(&mut m, "NEW\n", 4_000.0);
    assert!(
        program_image(&m).len() <= 2,
        "{}: NEW should clear the program",
        rom.name
    );

    let cas = file::basic_tape(b'B', &image);
    let pulses = trs80_tape::cas_to_pulses(&cas, Geometry::BAUD_500, 200_000);
    m.insert_tape(
        0,
        Arc::new(TapeImage::from_pulses(pulses.instants, 1_000_000)),
    );

    // Not `wait_for("READY")`: READY is already on screen from the NEW above, so it
    // would match instantly and prove nothing. Run a fixed budget instead — v1.3
    // finishes this in about five emulated seconds.
    command(&mut m, "CLOAD\"B\"\n", 40_000.0);
    m.run_cycles(20_000_000);

    program_image(&m) == image
}

/// Every Level II ROM reads back the tape it has just written, pulse for pulse as it
/// wrote it.
///
/// v1.0 to v1.2 could not: they look for the sync byte before working out CLOAD's
/// argument and clearing the program, and reached the first byte after it a few T-states
/// late for a latch that a clear could wipe the instant after a pulse arrived. The ROM's
/// bit reader waits out the pulse before it clears, which is the sign that on the machine a
/// clear sent while a pulse is still on the wire does not stick.
#[test]
fn every_level_two_rom_reads_back_its_own_recording() {
    for rom in &LEVEL_TWO {
        let mut m = booted_with_rom(MachineConfig::base_16k(), rom);
        command(&mut m, "10 PRINT\"HI\"\n", 4_000.0);
        command(&mut m, "20 END\n", 4_000.0);
        let image = program_image(&m);

        m.cassette_mut().out.take();
        command(&mut m, "CSAVE\"B\"\n", 30_000.0);
        let (evs, dropped) = m.cassette_mut().out.take();
        assert_eq!(dropped, 0, "{}: the output log overflowed", rom.name);
        let recorded = pulse::pulses_from_levels(evs.iter().filter_map(|e| match e {
            CasEvent::Level { cycle, level } => Some((*cycle, *level)),
            _ => None,
        }));
        // The same tape, wound back to a fifth of a second before its first pulse.
        let first = recorded.instants[0];
        let tape: Vec<u64> = recorded
            .instants
            .iter()
            .map(|t| t - first + 200_000)
            .collect();

        command(&mut m, "NEW\n", 4_000.0);
        m.insert_tape(0, Arc::new(TapeImage::from_pulses(tape, 1_000_000)));
        command(&mut m, "CLOAD\"B\"\n", 40_000.0);
        m.run_cycles(20_000_000);
        assert_eq!(
            program_image(&m),
            image,
            "{}: CLOAD did not read back its own CSAVE",
            rom.name
        );
    }
}

/// **Every** Level II ROM writes a correct tape.
///
/// v1.0 and v1.3 emit byte-identical streams, and both match what `file::basic_tape`
/// synthesises, which is what kept the search for the v1.0 CLOAD hang on the read side.
#[test]
fn every_level_two_rom_writes_the_same_tape() {
    let mut written: Option<Vec<u8>> = None;
    for rom in &LEVEL_TWO {
        let mut m = booted_with_rom(MachineConfig::base_16k(), rom);
        command(&mut m, "10 X=42\n", 4_000.0);
        let image = program_image(&m);

        m.cassette_mut().out.take();
        command(&mut m, "CSAVE\"W\"\n", 30_000.0);
        let (evs, dropped) = m.cassette_mut().out.take();
        assert_eq!(dropped, 0, "{}: the output log overflowed", rom.name);

        let pulses = pulse::pulses_from_levels(evs.iter().filter_map(|e| match e {
            CasEvent::Level { cycle, level } => Some((*cycle, *level)),
            _ => None,
        }));
        let (bytes, report) = pulse::decode_bytes(&pulses, Geometry::BAUD_500);
        assert!(report.dropouts.is_empty(), "{}: {report:?}", rom.name);

        // The sync byte, the three `D3` markers, the name, then the program.
        let synth = file::basic_tape(b'W', &image);
        assert_eq!(
            bytes,
            synth[trs80_tape::LEADER_LEN..],
            "{}: what the ROM wrote is not what basic_tape synthesises",
            rom.name
        );

        match &written {
            None => written = Some(bytes),
            Some(first) => assert_eq!(first, &bytes, "{} wrote a different tape", rom.name),
        }
    }
}

/// The closed loop through a `.CAS` image: the machine writes a tape, we decode it to
/// bytes, play them back, and it loads. No external ground truth anywhere.
#[test]
fn every_level_two_rom_reads_the_tape_it_wrote_through_a_cas_image() {
    for rom in &LEVEL_TWO {
        let mut m = booted_with_rom(MachineConfig::base_16k(), rom);
        command(&mut m, "10 X=42\n", 4_000.0);
        let image = program_image(&m);

        m.cassette_mut().out.take();
        command(&mut m, "CSAVE\"W\"\n", 30_000.0);
        let (evs, _) = m.cassette_mut().out.take();
        let pulses = pulse::pulses_from_levels(evs.iter().filter_map(|e| match e {
            CasEvent::Level { cycle, level } => Some((*cycle, *level)),
            _ => None,
        }));
        let (bytes, _) = pulse::decode_bytes(&pulses, Geometry::BAUD_500);

        command(&mut m, "NEW\n", 4_000.0);
        let back = trs80_tape::cas_to_pulses(&bytes, Geometry::BAUD_500, 200_000);
        m.insert_tape(
            0,
            Arc::new(TapeImage::from_pulses(back.instants, 1_000_000)),
        );
        command(&mut m, "CLOAD\"W\"\n", 40_000.0);
        m.run_cycles(20_000_000);

        assert_eq!(program_image(&m), image, "{}", rom.name);
    }
}

// ---- the leader each ROM writes --------------------------------------------------

/// Decode a CSAVE and report how many zero bytes precede the sync byte.
fn leader_bytes(m: &mut trs80_core::Machine) -> usize {
    let (evs, _) = m.cassette_mut().out.take();
    let pulses = pulse::pulses_from_levels(evs.iter().filter_map(|e| match e {
        CasEvent::Level { cycle, level } => Some((*cycle, *level)),
        _ => None,
    }));
    let (bits, _) = pulse::decode(&pulses, Geometry::BAUD_500);
    let sync_end = bits.find_sync(0).expect("a sync byte");
    // Everything before the sync is leader, and it is a whole number of zero bytes.
    (sync_end - 8) / 8
}

/// Level I writes a 128-byte leader, where Level II writes 255.
///
/// `LEADER_LEN` was the only leader length this codebase had, and a review flagged that
/// as wrong for Level I. It was right. The loop at `0F4Bh` is `LD A,80h` counting down
/// with `DEC A` — 128 — against Level II's `LD B,0FFh`/`DJNZ` at `0284h`.
///
/// Level I also runs at half speed, so this decodes at `BAUD_250`.
#[test]
fn the_level_one_rom_writes_a_128_byte_leader() {
    let mut m = machine_with_rom(MachineConfig::base_16k(), &LEVEL1);
    // Level I has no memory-size prompt; it goes straight to BASIC.
    wait_for(&mut m, "READY", 4000.0);
    command(&mut m, "10 X=42\n", 4_000.0);
    m.cassette_mut().out.take();
    // Level I's CSAVE takes no file name — that arrived with Level II.
    command(&mut m, "CSAVE\n", 60_000.0);

    let (evs, dropped) = m.cassette_mut().out.take();
    assert_eq!(dropped, 0, "the output log overflowed");
    let pulses = pulse::pulses_from_levels(evs.iter().filter_map(|e| match e {
        CasEvent::Level { cycle, level } => Some((*cycle, *level)),
        _ => None,
    }));
    let (bits, _) = pulse::decode(&pulses, Geometry::BAUD_250);
    let sync_end = bits.find_sync(0).expect("a sync byte");
    assert_eq!(
        (sync_end - 8) / 8,
        trs80_tape::LEADER_LEN_LEVEL1,
        "Level I leader"
    );
    assert_ne!(
        trs80_tape::LEADER_LEN_LEVEL1,
        trs80_tape::LEADER_LEN,
        "the whole point is that they differ"
    );
}

/// Where Level I keeps the end of its program, which `CLOAD` sets from the tape's header.
const LEVEL1_END: u16 = 0x406C;

/// Level I's tape format closes its loop on the Level I ROM: what its `CSAVE` writes parses as
/// a Level I program, and a tape `level1_tape` frames from those bytes `CLOADs` back, sum and
/// all. Nothing produced or read a Level I tape before, though 250 baud was offered as Level
/// I's: a Level II frame at that speed loads on neither machine.
#[test]
fn a_level_one_tape_round_trips_through_its_rom() {
    let mut m = machine_with_rom(MachineConfig::base_16k(), &LEVEL1);
    wait_for(&mut m, "READY", 4000.0);
    command(&mut m, "10 PRINT 42\n", 4_000.0);
    let end = m.read_u16(LEVEL1_END);
    let image: Vec<u8> = (0x4200..end).map(|a| m.peek(a)).collect();
    assert!(!image.is_empty(), "the program is in memory");

    m.cassette_mut().out.take();
    command(&mut m, "CSAVE\n", 60_000.0);
    let (evs, dropped) = m.cassette_mut().out.take();
    assert_eq!(dropped, 0, "the output log overflowed");
    let pulses = pulse::pulses_from_levels(evs.iter().filter_map(|e| match e {
        CasEvent::Level { cycle, level } => Some((*cycle, *level)),
        _ => None,
    }));
    let (recorded, _) = trs80_tape::pulses_to_cas(&pulses, Geometry::BAUD_250);
    assert_eq!(
        file::parse_tape(&recorded),
        Some(file::TapeFile::Level1 {
            start: 0x4200,
            data: image.clone()
        }),
        "the ROM's own tape"
    );

    // A fresh machine reads the framed tape back, and says nothing is wrong with it; the
    // same tape with its sum broken is refused as the ROM refuses one, with WHAT?.
    let load = |tape: &[u8]| {
        let mut fresh = machine_with_rom(MachineConfig::base_16k(), &LEVEL1);
        wait_for(&mut fresh, "READY", 4000.0);
        let pulses = trs80_tape::cas_to_pulses(tape, Geometry::BAUD_250, 200_000);
        fresh.insert_tape(
            0,
            Arc::new(TapeImage::from_pulses(pulses.instants, 1_000_000)),
        );
        command(&mut fresh, "CLOAD\n", 60_000.0);
        fresh.run_cycles(10_000_000);
        fresh
    };
    let tape = file::level1_tape(0x4200, &image).expect("it fits");
    let fresh = load(&tape);
    assert_eq!(fresh.read_u16(LEVEL1_END), end, "the end pointer");
    assert_eq!(
        (0x4200..end).map(|a| fresh.peek(a)).collect::<Vec<_>>(),
        image,
        "the program"
    );
    assert!(!screen(&fresh).contains("WHAT?"), "{}", screen(&fresh));

    let mut broken = tape;
    *broken.last_mut().unwrap() ^= 0x01;
    assert!(
        screen(&load(&broken)).contains("WHAT?"),
        "a broken sum is refused"
    );
}

/// `BAUD_250` is measured from the Level I ROM, not guessed by doubling `BAUD_500`.
///
/// It used to be exactly `BAUD_500` doubled, under a comment admitting it was not
/// ROM-verified because "there is no Level I ROM in this project to check against".
/// There is one: `roms/system/level1.bin`. It writes a 6775 T cell, not 7140 — the
/// period is 1.898
/// times Level II's, not twice it.
///
/// Measuring the leader is what makes this exact: the leader is all zero bits, so every
/// gap between consecutive pulses in it is one `cell_zero`.
#[test]
fn the_level_one_rom_writes_the_geometry_we_claim_it_does() {
    let mut m = machine_with_rom(MachineConfig::base_16k(), &LEVEL1);
    wait_for(&mut m, "READY", 4000.0);
    command(&mut m, "10 X=42\n", 4_000.0);
    m.cassette_mut().out.take();
    command(&mut m, "CSAVE\n", 60_000.0);

    let (evs, _) = m.cassette_mut().out.take();
    let pulses = pulse::pulses_from_levels(evs.iter().filter_map(|e| match e {
        CasEvent::Level { cycle, level } => Some((*cycle, *level)),
        _ => None,
    }));

    // The most common gap across the leader is the zero-cell period. The ROM does a
    // little extra work once per byte, so a minority of gaps are longer; the mode is
    // the cell itself.
    let gaps: Vec<u64> = pulses.instants[..200]
        .windows(2)
        .map(|w| w[1] - w[0])
        .collect();
    let mode = *gaps
        .iter()
        .max_by_key(|g| gaps.iter().filter(|x| x == g).count())
        .expect("pulses in the leader");

    assert_eq!(
        mode,
        Geometry::BAUD_250.cell_zero,
        "Level I zero-cell period"
    );
    // And it is emphatically not the old doubled-from-Level-II figure.
    assert_ne!(mode, Geometry::BAUD_500.cell_zero * 2, "not a doubling");
}

/// Every Level II ROM writes the same 255-byte leader.
///
/// `the_rom_writes_a_255_byte_leader` in `cassette.rs` establishes this for v1.3. The
/// constant `LEADER_LEN` is used for *all* Level II output, so it is worth knowing that
/// all six agree rather than assuming it from one.
#[test]
fn every_level_two_rom_writes_a_255_byte_leader() {
    for rom in &LEVEL_TWO {
        let mut m = booted_with_rom(MachineConfig::base_16k(), rom);
        m.cassette_mut().out.take();
        command(&mut m, "CSAVE\"L\"\n", 30_000.0);
        assert_eq!(leader_bytes(&mut m), trs80_tape::LEADER_LEN, "{}", rom.name);
    }
}
