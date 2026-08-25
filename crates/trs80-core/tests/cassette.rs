//! Cassette behaviour measured against the real ROM.
//!
//! The pulse geometry here is *measured*, never computed. Every constant in the tape
//! codec derives from these numbers, and hand-arithmetic over Z80 T-state tables is
//! exactly the sort of thing that is wrong by 4% and stays wrong for a week.

use std::sync::Arc;
use trs80_core::cassette::CasEvent;
use trs80_core::keyboard::InputSource;
use trs80_core::{
    CellRect, Machine, MachineConfig, MachineEvent, PrinterConfig, Roms, Stop, StopSet, TapeImage,
    TextEncoding, TypingTiming,
};
use trs80_tape::{file, pulse, Geometry, TapeFile};

const STUB: u16 = 0x4400;
/// TXTTAB: where a BASIC program starts.
const TXTTAB: u16 = 0x40A4;
/// VARTAB: one past the end of the program.
const VARTAB: u16 = 0x40F9;

/// Run a stub with the stack somewhere harmless and return the level transitions it
/// produced, as `(cycle, level)`.
fn levels(cfg: MachineConfig, code: &[u8], cycles: u64) -> Vec<(u64, u8)> {
    let mut m = Machine::new(cfg, Roms::embedded()).unwrap();
    m.write_bytes(STUB, code);
    m.cpu.pc = STUB;
    m.cpu.sp = 0x7FF0;
    m.run_cycles(cycles);
    assert!(m.cpu.halted, "the stub should reach its HALT");
    let (evs, dropped) = m.cassette_mut().out.take();
    assert_eq!(dropped, 0, "the log must not overflow in a test this small");
    evs.iter()
        .filter_map(|e| match e {
            CasEvent::Level { cycle, level } => Some((*cycle, *level)),
            _ => None,
        })
        .collect()
}

/// The pulse geometry, read off the ROM's own write-byte routine at `0264h`.
///
/// Writing `00h` then `FFh` exercises both cell types: eight 0-bits, then eight
/// 1-bits. If a T-state count in the Z80 core ever changes, this test names the
/// damage instead of letting it surface as tapes that no longer load.
#[test]
fn the_pulse_geometry_matches_what_the_rom_produces() {
    //   LD A,00h / CALL 0264h / LD A,0FFh / CALL 0264h / HALT
    let code = [
        0x3E, 0x00, 0xCD, 0x64, 0x02, 0x3E, 0xFF, 0xCD, 0x64, 0x02, 0x76,
    ];
    let lv = levels(MachineConfig::base_16k(), &code, 2_000_000);

    // Each pulse is the sequence 1 -> 2 -> 0: a positive excursion, then a negative
    // one, then back to rest. The ROM never writes level 3.
    assert!(lv.iter().all(|&(_, l)| l < 3), "level 3 is never written");
    let pattern: Vec<u8> = lv.iter().map(|&(_, l)| l).take(6).collect();
    assert_eq!(pattern, vec![1, 2, 0, 1, 2, 0]);

    // Both halves of the pulse are held for the same 227 T-states, so a pulse is a
    // 454 T (256 us) bipolar excursion — an eighth of a bit cell, not the 1 ms the
    // period descriptions of the format claim.
    for w in lv.windows(2) {
        if w[0].1 == 1 {
            assert_eq!(w[1].0 - w[0].0, 227, "level 1 is held 227 T");
        }
        if w[0].1 == 2 {
            assert_eq!(w[1].0 - w[0].0, 227, "level 2 is held 227 T");
        }
    }

    // Pulse instants, by the convention the whole codec uses: the 1 -> 2 edge.
    let pulses: Vec<u64> = lv
        .windows(2)
        .filter(|w| w[0].1 == 1 && w[1].1 == 2)
        .map(|w| w[1].0)
        .collect();
    assert_eq!(pulses.len(), 24, "8 zero bits + 8 one bits x 2 pulses each");

    // A 0 bit is one pulse per cell; the gaps between the first eight are whole cells.
    let zero_cells: Vec<u64> = pulses[..8].windows(2).map(|w| w[1] - w[0]).collect();
    assert!(
        zero_cells.iter().all(|&d| d == 3570),
        "0-bit cell is 3570 T (2012.31 us, 496.9 baud), got {zero_cells:?}"
    );

    // A 1 bit is clock + data. Consecutive gaps alternate clock->data, data->clock.
    let one_gaps: Vec<u64> = pulses[8..].windows(2).map(|w| w[1] - w[0]).collect();
    assert_eq!(one_gaps[0], 1780, "clock to data is 1780 T (1003.3 us)");
    assert_eq!(one_gaps[1], 1777, "data to next clock is 1777 T");
    assert_eq!(
        one_gaps[0] + one_gaps[1],
        3557,
        "1-bit cell is 3557 T (2004.98 us, 498.8 baud)"
    );

    // The ROM's `LD B,87h` dead time is hand-tuned to match the two paths: they
    // differ by 13 T, 0.37%. Anything that widens this gap breaks real tapes.
    assert_eq!(3570 - 3557, 13);

    // The data pulse sits within half a percent of the cell midpoint, which is what
    // makes the reader's wide acceptance window work.
    assert!(
        (1780u64 * 1000 / 3557).abs_diff(500) < 5,
        "data pulse at midpoint"
    );
}

/// Cassette levels must not flood the `MachineEvent` ring.
///
/// A game using the DAC as a speaker changes it tens of thousands of times a second.
/// While those were `MachineEvent`s they evicted everything else from a 4096-entry
/// ring within milliseconds, silently destroying printer output. They now go to the
/// lossless `OutLog` instead, and this is the guard that keeps it that way.
#[test]
fn a_noisy_game_cannot_evict_printer_output() {
    let mut cfg = MachineConfig::ei_48k();
    cfg.printer = PrinterConfig::Capture;

    //   LD A,'X' / LD (37E8h),A          ; one byte of printer output, then...
    //   LD BC,0 / loop: XOR A / OUT (0FFh),A / LD A,2 / OUT (0FFh),A
    //   DEC BC / LD A,B / OR C / JR NZ,loop / HALT
    let code = [
        0x3E, 0x58, 0x32, 0xE8, 0x37, 0x01, 0x00, 0x00, 0xAF, 0xD3, 0xFF, 0x3E, 0x02, 0xD3, 0xFF,
        0x0B, 0x78, 0xB1, 0x20, 0xF4, 0x76,
    ];
    let mut m = Machine::new(cfg, Roms::embedded()).unwrap();
    m.write_bytes(STUB, &code);
    m.cpu.pc = STUB;
    m.cpu.sp = 0xFFF0;
    m.run_cycles(20_000_000);
    assert!(m.cpu.halted);

    let (levels, dropped) = m.cassette_mut().out.take();
    assert_eq!(dropped, 0);
    assert!(levels.len() > 100_000, "got {} transitions", levels.len());

    let events = m.drain_events();
    assert!(
        events.contains(&MachineEvent::PrinterByte(b'X')),
        "the printer byte survived {} DAC transitions",
        levels.len()
    );
}

/// The input latch, driven through the ROM's own read-bit routine at `0241h`.
///
/// This is the end-to-end proof that the flip-flop model is right: a synthesised tape
/// carrying one 0 bit and one 1 bit must decode to exactly those, which only works if
/// `021E`'s rewrite-unchanged clears the latch.
#[test]
fn the_rom_reads_the_bits_a_synthesised_tape_carries() {
    // Cells laid out exactly as the writer produces them: a clock pulse opening each
    // cell, plus a mid-cell data pulse for a 1.
    const START: u64 = 200_000;
    let pulses = vec![
        START,                   // cell 0 clock
        START + 3570,            // cell 1 clock  (cell 0 was a 0: no data pulse)
        START + 3570 + 1780,     // cell 1 data   -> a 1
        START + 3570 + 3557,     // cell 2 clock
        START + 3570 + 3557 * 2, // cell 3 clock (cell 2 was a 0)
    ];
    let tape = Arc::new(TapeImage::from_pulses(pulses, 100_000));

    //   CALL 0212h        ; CASON (A=0 selects unit 0)
    //   CALL 0241h        ; read one bit -> carry into A
    //   LD D,A
    //   CALL 0241h
    //   LD E,A
    //   CALL 0241h
    //   LD (4500h),A ... store all three
    //   HALT
    let code = [
        0xAF, // XOR A
        0xCD, 0x12, 0x02, // CALL 0212h  (CASON)
        0xAF, // XOR A          ; bits shift into A
        0xCD, 0x41, 0x02, // CALL 0241h
        0xCD, 0x41, 0x02, // CALL 0241h
        0xCD, 0x41, 0x02, // CALL 0241h
        0x32, 0x00, 0x45, // LD (4500h),A
        0x76, // HALT
    ];

    let mut m = Machine::new(MachineConfig::base_16k(), Roms::embedded()).unwrap();
    m.insert_tape(0, tape);
    m.write_bytes(STUB, &code);
    m.cpu.pc = STUB;
    m.cpu.sp = 0x7FF0;
    m.run_cycles(2_000_000);
    assert!(m.cpu.halted, "the read loop must not spin forever");

    // Three bits shifted into A from the right: 0, 1, 0 -> 0b010.
    assert_eq!(
        m.peek(0x4500) & 0b111,
        0b010,
        "the ROM decoded the tape's bits"
    );
}

// ---- round trips against the real ROM -------------------------------------------

fn screen(m: &Machine) -> String {
    m.text(CellRect::FULL, TextEncoding::Ascii, true)
}

fn wait_for(m: &mut Machine, needle: &str, ms: f64) {
    let stops = StopSet::new().with(Stop::ScreenContains {
        rect: CellRect::FULL,
        needle: needle.into(),
    });
    let out = m.run_until(&stops, m.cycles() + Machine::ms_to_cycles(ms));
    assert!(
        matches!(out.reason, trs80_core::StopReason::Condition(_)),
        "never saw {needle:?} within {ms} ms.\nPC={:#06X}. Screen:\n{}",
        m.cpu.pc,
        screen(m)
    );
}

/// A booted machine at the BASIC prompt.
fn booted() -> Machine {
    let mut m = Machine::new(MachineConfig::base_16k(), Roms::embedded()).unwrap();
    wait_for(&mut m, "MEM SIZE", 2000.0);
    let until = m.type_text("\n", &TypingTiming::SAFE, InputSource::Agent);
    m.run_to_cycle(until);
    wait_for(&mut m, "READY", 2000.0);
    m
}

/// Type a line and run until BASIC settles. Tape operations take several emulated
/// seconds — the leader alone is 4.1 — so the budget here is generous.
fn command(m: &mut Machine, line: &str, ms: f64) {
    let until = m.type_text(line, &TypingTiming::FAST, InputSource::Agent);
    m.run_to_cycle(until);
    let stops = StopSet::new().with(Stop::Idle {
        quiet_cycles: trs80_core::CYCLES_PER_FRAME * 8,
    });
    m.run_until(&stops, m.cycles() + Machine::ms_to_cycles(ms));
}

fn program_image(m: &Machine) -> Vec<u8> {
    let (start, end) = (m.read_u16(TXTTAB), m.read_u16(VARTAB));
    (start..end).map(|a| m.peek(a)).collect()
}

/// Drain the machine's cassette output and decode it as a tape.
fn recorded(m: &mut Machine) -> Vec<u8> {
    let (evs, dropped) = m.cassette_mut().out.take();
    assert_eq!(
        dropped, 0,
        "the output log overflowed; the recording has a hole"
    );
    let pulses = pulse::pulses_from_levels(evs.iter().filter_map(|e| match e {
        CasEvent::Level { cycle, level } => Some((*cycle, *level)),
        _ => None,
    }));
    let (bytes, report) = pulse::decode_bytes(&pulses, Geometry::BAUD_500);
    assert!(report.dropouts.is_empty(), "{report:?}");
    assert!(
        report.baud.abs_diff(500) < 15,
        "decoded {} baud, expected 500",
        report.baud
    );
    bytes
}

/// The strongest oracle available: let the ROM write a tape, decode it, and require
/// exactly the bytes the ROM's own `CSAVE` produces.
///
/// This validates the pulse geometry, the bit cell, the port FF write path and the
/// decoder simultaneously, and it needs no hand-computed constant anywhere.
#[test]
fn csave_writes_the_format_the_rom_actually_writes() {
    let mut m = booted();
    command(&mut m, "10 PRINT\"HI\"\n", 4_000.0);
    command(&mut m, "20 END\n", 4_000.0);
    let image = program_image(&m);
    assert!(
        image.len() > 8,
        "the program should be in memory: {image:?}"
    );

    m.cassette_mut().out.take(); // discard anything from boot
    command(&mut m, "CSAVE\"A\"\n", 30_000.0);
    let tape = recorded(&mut m);

    // Exactly: sync, three D3 markers, ONE filename byte, then the program image.
    // No second leader, no second sync, no 256-byte blocks, no checksum.
    let mut expected = vec![0xA5, 0xD3, 0xD3, 0xD3, b'A'];
    expected.extend_from_slice(&image);
    assert_eq!(
        &tape[..expected.len()],
        &expected[..],
        "CSAVE output does not match the ROM's documented-elsewhere format"
    );

    // And the parser agrees about what it is.
    match file::parse_tape(&tape).unwrap() {
        TapeFile::Basic { name, payload } => {
            assert_eq!(name, b'A');
            assert_eq!(&payload[..image.len()], &image[..]);
        }
        other => panic!("parsed as {other:?}"),
    }
}

/// The leader really is 255 bytes, not the 256 every document claims.
#[test]
fn the_rom_writes_a_255_byte_leader() {
    let mut m = booted();
    m.cassette_mut().out.take();
    command(&mut m, "CSAVE\"L\"\n", 30_000.0);

    let (evs, _) = m.cassette_mut().out.take();
    let pulses = pulse::pulses_from_levels(evs.iter().filter_map(|e| match e {
        CasEvent::Level { cycle, level } => Some((*cycle, *level)),
        _ => None,
    }));
    let (bits, _) = pulse::decode(&pulses, Geometry::BAUD_500);
    let sync_end = bits.find_sync(0).expect("a sync byte");
    // Everything before the sync is leader, and it is a whole number of zero bytes.
    assert_eq!(sync_end - 8, 255 * 8, "leader is 255 bytes");
}

/// The other direction: build a tape by hand and let the ROM load it.
#[test]
fn cload_reads_a_synthesised_tape() {
    let mut m = booted();
    command(&mut m, "10 PRINT\"HI\"\n", 4_000.0);
    command(&mut m, "20 END\n", 4_000.0);
    let image = program_image(&m);

    // Wipe the program, then load it back off tape.
    command(&mut m, "NEW\n", 4_000.0);
    assert!(program_image(&m).len() <= 2, "NEW should clear the program");

    let cas = file::basic_tape(b'B', &image);
    let pulses = trs80_tape::cas_to_pulses(&cas, Geometry::BAUD_500, 200_000);
    m.insert_tape(
        0,
        Arc::new(TapeImage::from_pulses(pulses.instants, 1_000_000)),
    );

    command(&mut m, "CLOAD\"B\"\n", 40_000.0);
    wait_for(&mut m, "READY", 5_000.0);

    assert_eq!(program_image(&m), image, "the loaded program differs");
    command(&mut m, "RUN\n", 5_000.0);
    assert!(screen(&m).contains("HI"), "screen:\n{}", screen(&m));
}

/// Motor spin-up routinely leaves the sync byte off a byte boundary on real
/// hardware. The ROM copes because its search at `0296h` is bit-aligned.
#[test]
fn cload_reads_a_tape_whose_sync_is_not_byte_aligned() {
    let mut m = booted();
    command(&mut m, "10 X=42\n", 4_000.0);
    let image = program_image(&m);
    command(&mut m, "NEW\n", 4_000.0);

    // Three stray leader bits before the byte-aligned stream.
    let cas = file::basic_tape(b'C', &image);
    let mut bits = pulse::Bits {
        bits: vec![false, false, false],
    };
    for b in pulse::Bits::from_bytes(&cas).bits {
        bits.push(b);
    }
    let pulses = bits.to_pulses(&Geometry::BAUD_500, 200_000);
    m.insert_tape(
        0,
        Arc::new(TapeImage::from_pulses(pulses.instants, 1_000_000)),
    );

    command(&mut m, "CLOAD\"C\"\n", 40_000.0);
    wait_for(&mut m, "READY", 5_000.0);
    assert_eq!(program_image(&m), image);
}

/// The closed loop: the machine records a tape, we decode it, hand it back, and the
/// machine loads it. No external ground truth at all — this pins the pulse-edge
/// convention against itself.
#[test]
fn a_tape_the_machine_wrote_is_a_tape_it_can_read() {
    let mut m = booted();
    command(&mut m, "10 FOR I=1 TO 3\n", 4_000.0);
    command(&mut m, "20 PRINT I*I;\n", 4_000.0);
    command(&mut m, "30 NEXT\n", 4_000.0);
    let image = program_image(&m);

    m.cassette_mut().out.take();
    command(&mut m, "CSAVE\"R\"\n", 30_000.0);
    let tape = recorded(&mut m);

    command(&mut m, "NEW\n", 4_000.0);
    // Feed the decoded stream straight back, with a leader in front of it. This
    // machine has no Expansion Interface and therefore no `37E4` latch, so there is
    // exactly one deck.
    let mut cas = vec![0u8; 255];
    cas.extend_from_slice(&tape);
    let pulses = trs80_tape::cas_to_pulses(&cas, Geometry::BAUD_500, 200_000);
    m.insert_tape(
        0,
        Arc::new(TapeImage::from_pulses(pulses.instants, 1_000_000)),
    );

    command(&mut m, "CLOAD\"R\"\n", 40_000.0);
    wait_for(&mut m, "READY", 5_000.0);
    assert_eq!(program_image(&m), image);

    command(&mut m, "RUN\n", 5_000.0);
    let s = screen(&m);
    assert!(
        s.contains("1") && s.contains("4") && s.contains("9"),
        "screen:\n{s}"
    );
}

/// SYSTEM tapes: `55h` header, six-byte name, `3Ch` data records with an **additive**
/// checksum, `78h` transfer record.
#[test]
fn the_rom_loads_a_system_tape() {
    let mut m = booted();
    // LD HL,3E00h / LD (HL),'S' / RET — visible in the middle of the screen.
    let code = vec![0x21, 0x00, 0x3E, 0x36, b'S', 0xC9];
    let cas = file::system_tape(b"TEST", &[(0x7000, code.clone())], 0x7000);
    let pulses = trs80_tape::cas_to_pulses(&cas, Geometry::BAUD_500, 200_000);
    m.insert_tape(
        0,
        Arc::new(TapeImage::from_pulses(pulses.instants, 1_000_000)),
    );

    command(&mut m, "SYSTEM\n", 4_000.0);
    command(&mut m, "TEST\n", 40_000.0);

    let loaded: Vec<u8> = (0x7000u16..0x7006).map(|a| m.peek(a)).collect();
    assert_eq!(loaded, code, "the SYSTEM tape did not land in memory");
}

/// A checksum failure prints `C` and **keeps loading**. Every document claims the
/// loader aborts; the ROM at `030D` writes 'C' to the corner and jumps back into the
/// record loop.
#[test]
fn a_bad_system_checksum_reports_and_continues() {
    let mut m = booted();
    let code = vec![0x21, 0x00, 0x3E, 0x36, b'S', 0xC9];
    let mut cas = file::system_tape(b"BAD", &[(0x7000, code.clone())], 0x7000);

    // Corrupt the checksum byte: it is the last byte of the data record, just before
    // the 78h transfer record.
    let entry_at = cas.len() - 3;
    cas[entry_at - 1] ^= 0xFF;

    let pulses = trs80_tape::cas_to_pulses(&cas, Geometry::BAUD_500, 200_000);
    m.insert_tape(
        0,
        Arc::new(TapeImage::from_pulses(pulses.instants, 1_000_000)),
    );

    command(&mut m, "SYSTEM\n", 4_000.0);
    command(&mut m, "BAD\n", 40_000.0);

    // The data still landed, and the corner shows the error.
    let loaded: Vec<u8> = (0x7000u16..0x7006).map(|a| m.peek(a)).collect();
    assert_eq!(loaded, code, "loading continues past a bad checksum");
    assert_eq!(m.peek(0x3C3E), b'C', "the C error indicator is displayed");
}
