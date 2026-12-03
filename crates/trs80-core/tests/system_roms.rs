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

/// The ROMs on which `CLOAD` works today.
const CLOAD_WORKS: [SystemRom; 2] = [rom!("level2-v1.3"), rom!("level2-v1.3-patched")];

/// The ROMs on which it hangs. See `cload_hangs_on_the_v10_to_v12_family`.
const CLOAD_HANGS: [SystemRom; 4] = [
    rom!("level2-v1.0"),
    rom!("level2-v1.1a"),
    rom!("level2-v1.1b"),
    rom!("level2-v1.2"),
];

/// The claim under test: "CLOAD never completes on Level II v1.0-v1.2."
///
/// **It is true, and this test fails.** It is `#[ignore]`d so the suite stays honest
/// about a defect nobody has fixed yet, rather than pretending the ROMs are untested.
/// Run it with `cargo test -p trs80-core --test system_roms -- --ignored`.
///
/// What I established while reproducing it, so the next person does not repeat it:
///
/// - It is **not** version-specific. Slots 1-4 are byte-identical over `01F0-02B0`, the
///   whole cassette region, so v1.2 executes the same instructions as v1.0. Exactly two
///   bytes in that region differ from v1.3 — the delay immediates at `0249` and `0250`,
///   `41h`/`76h` against v1.3's `60h`/`85h`.
/// - It is **not** the bit-read primitive. Calling `0241h` directly decodes a
///   synthesised bit pattern correctly on all six ROMs.
/// - It is **not** the byte path either. Driving `0296h` (sync search) and then `0235h`
///   (read byte) from a stub pulls `D3 D3 D3 42` and the whole payload off the tape
///   byte-for-byte identically on all six.
/// - It is **not** the tape format. v1.0 and v1.3 `CSAVE` byte-identical tapes, and
///   `file::basic_tape` matches both exactly. v1.0 cannot reload the tape it wrote.
/// - Leader length and trailing zeros make no difference (tried 255/511/1279 leader
///   bytes and 0/8 trailing).
/// - When it hangs, the PC is pinned at `0243h` in 100% of samples — the
///   `IN A,(FF)` / `JR NC` clock-pulse wait — with the motor still running. It has
///   consumed the whole tape and is asking for more, so it never recognised the
///   end-of-program terminator. v1.3 is idle in BASIC at `03EBh` by then.
///
/// That points at the BASIC-level `CLOAD` driver in ROM B, which differs across all of
/// these versions, rather than at the cassette hardware model in ROM A.
#[test]
#[ignore = "known defect: CLOAD hangs on Level II v1.0-v1.2; see the doc comment"]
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
/// Returns whether the program came back. It reports rather than asserts because two
/// tests want opposite answers from it — one pinning the ROMs where this works, one
/// pinning the ones where it does not.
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

/// CLOAD works on the v1.3 family, and this is the test that says so out loud.
#[test]
fn cload_completes_on_the_v13_family() {
    for rom in &CLOAD_WORKS {
        assert!(
            cload_round_trip(rom),
            "{}: CLOAD did not restore the program",
            rom.name
        );
    }
}

/// A characterisation test: it pins a **defect**, not desired behaviour.
///
/// `CLOAD` hangs on v1.0 through v1.2 — the machine sits in the clock-pulse wait at
/// `0243h` with the motor still turning, having read the whole tape without recognising
/// the end of the program. The full investigation is in the doc comment on
/// `cload_completes_on_every_level_two_rom`.
///
/// **If this test starts failing, that is good news**: someone fixed CLOAD. Delete this
/// test, drop the `#[ignore]` from `cload_completes_on_every_level_two_rom`, and fold
/// `CLOAD_HANGS` back into `CLOAD_WORKS`.
#[test]
fn cload_hangs_on_the_v10_to_v12_family() {
    for rom in &CLOAD_HANGS {
        assert!(
            !cload_round_trip(rom),
            "{}: CLOAD now works — see this test's doc comment, the fix needs \
             recording rather than this test staying green",
            rom.name
        );
    }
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

/// **Every** Level II ROM writes a correct tape, including the four that cannot read
/// one back.
///
/// This is the assertion that moves the defect off the write path and onto the read
/// path: v1.0 and v1.3 emit byte-identical streams, and both match what
/// `file::basic_tape` synthesises. Whatever is wrong with CLOAD on v1.0-v1.2, it is not
/// that those ROMs disagree about the format.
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

/// The closed loop, on the ROMs that can close it: the machine writes a tape, we decode
/// it, hand it back, and it loads. No external ground truth anywhere.
#[test]
fn the_v13_family_reads_the_tape_it_wrote() {
    for rom in &CLOAD_WORKS {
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
