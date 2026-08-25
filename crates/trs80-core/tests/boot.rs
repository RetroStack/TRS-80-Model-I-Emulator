//! End-to-end tests against the real Level II ROM.
//!
//! These are the tests that prove the memory map, the video path and the keyboard
//! timing all work together, because the ROM exercises every one of them.

use trs80_core::keyboard::InputSource;
use trs80_core::{
    CellRect, CharGenJumper, Machine, MachineConfig, Roms, Stop, StopReason, StopSet, TextEncoding,
    TypingTiming, VideoConfig,
};
use trs80_z80::Bus;

fn machine(cfg: MachineConfig) -> Machine {
    Machine::new(cfg, Roms::embedded()).expect("valid configuration")
}

fn screen(m: &Machine) -> String {
    m.text(CellRect::FULL, TextEncoding::Ascii, true)
}

/// Run until `needle` appears anywhere on screen, or fail with the screen contents.
fn wait_for(m: &mut Machine, needle: &str, ms: f64) {
    let stops = StopSet::new().with(Stop::ScreenContains {
        rect: CellRect::FULL,
        needle: needle.into(),
    });
    let out = m.run_until(&stops, m.cycles() + Machine::ms_to_cycles(ms));
    assert!(
        matches!(out.reason, StopReason::Condition(_)),
        "never saw {needle:?} within {ms} ms of emulated time.\n\
         PC={:#06X} after {} cycles. Screen:\n{}",
        m.cpu.pc,
        out.cycles_run,
        screen(m)
    );
}

#[test]
fn cold_start_reaches_the_memory_size_prompt() {
    let mut m = machine(MachineConfig::base_16k());
    wait_for(&mut m, "MEM SIZE", 2000.0);
}

#[test]
fn answering_memory_size_gets_to_the_basic_prompt() {
    let mut m = machine(MachineConfig::base_16k());
    wait_for(&mut m, "MEM SIZE", 2000.0);

    let until = m.type_text("\n", &TypingTiming::SAFE, InputSource::Agent);
    m.run_to_cycle(until);
    wait_for(&mut m, "READY", 2000.0);

    let s = screen(&m);
    assert!(s.contains("R/S L2 BASIC"), "sign-on banner missing:\n{s}");
    // MEMORY SIZE with no answer gives BASIC everything up to the top of RAM.
    assert_eq!(
        m.read_u16(0x40B1),
        0x7FFF,
        "MEMSIZ should be the top of RAM"
    );
}

/// The same boot with an Expansion Interface fitted. This takes a different route
/// through the ROM's `37EC` probe, and it is the configuration where a wrong
/// floating-bus value sends the machine off to boot a floppy that isn't there.
#[test]
fn boots_the_same_with_an_expansion_interface() {
    let mut m = machine(MachineConfig::ei_48k());
    wait_for(&mut m, "MEM SIZE", 2000.0);
    let until = m.type_text("\n", &TypingTiming::SAFE, InputSource::Agent);
    m.run_to_cycle(until);
    wait_for(&mut m, "READY", 2000.0);
    assert_eq!(m.read_u16(0x40B1), 0xFFFF, "48K machine, MEMSIZ at the top");
}

/// A booted machine, ready at the BASIC prompt. Most tests below start here.
fn booted(cfg: MachineConfig) -> Machine {
    let mut m = machine(cfg);
    wait_for(&mut m, "MEM SIZE", 2000.0);
    let until = m.type_text("\n", &TypingTiming::SAFE, InputSource::Agent);
    m.run_to_cycle(until);
    wait_for(&mut m, "READY", 2000.0);
    m
}

/// Type a line, press ENTER, and run until BASIC is idle again.
fn command(m: &mut Machine, line: &str) {
    let until = m.type_text(line, &TypingTiming::FAST, InputSource::Agent);
    m.run_to_cycle(until);
    let stops = StopSet::new().with(Stop::Idle {
        quiet_cycles: trs80_core::CYCLES_PER_FRAME * 6,
    });
    m.run_until(&stops, m.cycles() + Machine::ms_to_cycles(10_000.0));
}

#[test]
fn basic_evaluates_an_expression() {
    let mut m = booted(MachineConfig::base_16k());
    command(&mut m, "PRINT 2+2\n");
    let s = screen(&m);
    assert!(s.contains(" 4"), "expected 4 on screen:\n{s}");
}

#[test]
fn a_program_runs_and_prints() {
    let mut m = booted(MachineConfig::base_16k());
    command(&mut m, "10 FOR I=1 TO 3\n");
    command(&mut m, "20 PRINT I;I*I\n");
    command(&mut m, "30 NEXT\n");
    command(&mut m, "RUN\n");
    let s = screen(&m);
    for expect in [" 1  1", " 2  4", " 3  9"] {
        assert!(s.contains(expect), "missing {expect:?} in:\n{s}");
    }
}

/// The regression guard for keyboard timing. The ROM's debounce is edge-triggered
/// with a ~65 ms blind window, so any timing mistake shows up as dropped or doubled
/// characters — and repeated letters are where it bites first.
#[test]
fn a_long_line_with_repeated_letters_types_exactly() {
    let mut m = booted(MachineConfig::base_16k());
    let line = "10 PRINT \"AABBCCDD PROGRESS OOZES SUCCESSFULLY\"";
    command(&mut m, &format!("{line}\n"));
    command(&mut m, "LIST\n");
    let s = screen(&m);
    assert!(
        s.contains("AABBCCDD PROGRESS OOZES SUCCESSFULLY"),
        "typing dropped or doubled characters:\n{s}"
    );
}

#[test]
fn peek_of_video_ram_sees_the_regenerated_bit() {
    let mut m = booted(MachineConfig::base_16k());
    // The famous consequence of the seven-bit video RAM: PRINT stores 01 for 'A',
    // yet PEEK reads back 65, because the NOR gate puts D6 back on the bus.
    command(&mut m, "CLS:PRINT@0,\"A\";\n");
    assert_eq!(m.hw.video.ram()[0], 0x01, "only seven bits are stored");
    assert_eq!(m.peek(0x3C00), 0x41, "but the CPU reads back a full 'A'");

    command(&mut m, "POKE 15360,65:PRINT PEEK(15360)\n");
    let s = screen(&m);
    assert!(s.contains(" 65"), "POKE 65 should PEEK back as 65:\n{s}");
}

#[test]
fn poking_the_top_of_the_character_range_gives_block_graphics() {
    let mut m = booted(MachineConfig::base_16k());
    // C1 loses D6 on the way in and lands as 81 — a block graphic, not a space.
    command(&mut m, "POKE 15360,193:PRINT PEEK(15360)\n");
    let s = screen(&m);
    assert!(s.contains(" 129"), "expected 129 (0x81):\n{s}");
}

#[test]
fn set_and_point_agree_with_the_video_model() {
    let mut m = booted(MachineConfig::base_16k());
    command(&mut m, "CLS:SET(10,20):PRINT POINT(10,20);POINT(11,20)\n");
    let s = screen(&m);
    assert!(s.contains("-1  0"), "SET/POINT disagree:\n{s}");
    assert!(m.hw.video.point(10, 20), "the emulator's own view agrees");
}

#[test]
fn breaking_out_of_a_running_program_works() {
    let mut m = booted(MachineConfig::base_16k());
    command(&mut m, "10 GOTO 10\n");
    let until = m.type_text("RUN\n", &TypingTiming::FAST, InputSource::Agent);
    m.run_to_cycle(until);
    m.run_ms(200.0);

    // BREAK is an ordinary matrix key that the ROM's driver turns into RST 28h.
    let press = m.press_key(
        trs80_core::Key::Break,
        &TypingTiming::SAFE,
        InputSource::Agent,
    );
    m.run_to_cycle(press);
    m.run_ms(500.0);
    let s = screen(&m);
    assert!(s.contains("BREAK IN 10"), "expected a BREAK message:\n{s}");
}

#[test]
fn the_reset_button_warm_starts_without_clearing_the_program() {
    let mut m = booted(MachineConfig::base_16k());
    command(&mut m, "10 PRINT \"KEPT\"\n");

    m.reset_button();
    m.run_ms(500.0);
    assert!(screen(&m).contains("READY"), "reset should return to BASIC");

    command(&mut m, "LIST\n");
    let s = screen(&m);
    assert!(
        s.contains("KEPT"),
        "a reset-button warm start must preserve the program:\n{s}"
    );
}

#[test]
fn machines_without_an_expansion_interface_never_take_an_interrupt() {
    let mut m = booted(MachineConfig::base_16k());
    let before = m.cpu.cycles;
    m.run_ms(1000.0);
    assert!(!m.hw.irq_asserted());
    assert!(m.cpu.cycles > before);
}

/// `/SYSRES` reaches the FD1771's `/MR` and the internal expansion connector, and
/// nothing else on the Expansion Interface. `Z33B`'s clear is tied high, so a reset
/// does not stop the drive motors — which is why a disk system re-selects its drive
/// after a reset rather than assuming the spindle stopped.
#[test]
fn a_reset_does_not_stop_the_drive_motor() {
    let mut m = machine(MachineConfig::ei_48k());
    m.hw.poke(0x37E0, 0x01);
    let at = m.cycles();
    assert!(m.hw.ei.as_ref().unwrap().motor_on(at));

    m.reset();
    assert!(
        m.hw.ei.as_ref().unwrap().motor_on(m.cycles()),
        "a reset stopped a motor that has no reset line"
    );
}

/// With an Expansion Interface the crystal clock ticks exactly 40 times a second.
#[test]
fn the_real_time_clock_ticks_at_forty_hertz() {
    let mut m = machine(MachineConfig::ei_48k());
    // Interrupts are never enabled by Level II, so the request just stands; count the
    // ticks by acknowledging each one as a handler would — with a *read* of 37E0,
    // which is what clears `Z26B`. Acknowledging with a write counts 1,723 instead of
    // 40, because it never clears anything and every sample sees the same request.
    let mut ticks = 0;
    let end = m.cycles() + trs80_core::CPU_HZ as u64;
    while m.cycles() < end {
        m.run_cycles(1000);
        if m.hw.irq_asserted() {
            ticks += 1;
            m.hw.read(0x37E0);
        }
    }
    assert_eq!(ticks, 40, "expected 40 heartbeats in one emulated second");
}

/// The whole point of the clock: an interrupt that a handler can service and return
/// from, forty times a second, making forward progress each time.
///
/// This is the test that fails under the write-to-acknowledge model the emulator used
/// to have. `4012h` is where the ROM's `RST 38h` vector lands, and Level II leaves it
/// holding `EI / RET` — a handler that never acknowledges anything, so the machine
/// livelocks. Install one that reads `37E0` and it runs.
#[test]
fn a_handler_that_reads_37e0_is_entered_forty_times_a_second() {
    let mut m = booted(MachineConfig::ei_48k());

    // 4012: JP 4300           the ROM's RST 38 vector
    // 4300: PUSH AF / PUSH HL
    //       LD A,(37E0h)      acknowledge the timer
    //       LD HL,(4320h) / INC HL / LD (4320h),HL
    //       POP HL / POP AF / EI / RET
    for (addr, byte) in [
        (0x4012u16, 0xC3),
        (0x4013, 0x00),
        (0x4014, 0x43),
        (0x4300, 0xF5),
        (0x4301, 0xE5),
        (0x4302, 0x3A),
        (0x4303, 0xE0),
        (0x4304, 0x37),
        (0x4305, 0x2A),
        (0x4306, 0x20),
        (0x4307, 0x43),
        (0x4308, 0x23),
        (0x4309, 0x22),
        (0x430A, 0x20),
        (0x430B, 0x43),
        (0x430C, 0xE1),
        (0x430D, 0xF1),
        (0x430E, 0xFB),
        (0x430F, 0xC9),
        (0x4320, 0x00),
        (0x4321, 0x00),
        // 4400: IM 1 / EI / JR $   — enable interrupts and spin
        (0x4400, 0xED),
        (0x4401, 0x56),
        (0x4402, 0xFB),
        (0x4403, 0x18),
        (0x4404, 0xFE),
    ] {
        m.hw.poke(addr, byte);
    }

    m.cpu.pc = 0x4400;
    m.run_cycles(trs80_core::CPU_HZ as u64);

    let count = u16::from_le_bytes([m.hw.peek(0x4320), m.hw.peek(0x4321)]);
    assert_eq!(
        count, 40,
        "expected 40 serviced interrupts in one emulated second"
    );
}

#[test]
fn snapshots_round_trip_exactly() {
    let mut m = booted(MachineConfig::base_16k());
    let checkpoint = m.snapshot();

    command(&mut m, "10 PRINT \"AFTER\"\n");
    let diverged = screen(&m);

    m.restore(&checkpoint).expect("same machine");
    assert_eq!(m.cycles(), checkpoint.cpu.cycles);
    assert_ne!(screen(&m), diverged);

    // And carrying on from the restored state reproduces the same divergence.
    command(&mut m, "10 PRINT \"AFTER\"\n");
    assert_eq!(screen(&m), diverged);
}

#[test]
fn a_snapshot_will_not_load_into_a_different_machine() {
    let a = booted(MachineConfig::base_16k());
    let snap = a.snapshot();
    let mut b = machine(MachineConfig::ei_48k());
    assert!(b.restore(&snap).is_err(), "configurations must match");
}

/// `Stop::Pc` has to be tested between instructions, not once per slice.
///
/// It was once tested with the other conditions at the end of a slice, and so only
/// matched if the program counter happened to be sitting on the address at that
/// moment — which for any routine that runs in microseconds is never. The failure is
/// nasty because it is not total: the stop looks implemented, and a program that spins
/// on the address matches every time, so a loop appears to work while a straight-line
/// routine silently runs away. Both shapes are here.
#[test]
fn a_pc_stop_catches_an_address_passed_through_once() {
    let mut m = machine(MachineConfig::base_16k());
    // A short routine in RAM: count to three, then fall through the watched address.
    //   4000  LD B,3        06 03
    //   4002  DJNZ 4002     10 FE
    //   4004  NOP           00      <- watched, passed through exactly once
    //   4005  JR 4005       18 FE
    m.write_bytes(0x4000, &[0x06, 0x03, 0x10, 0xFE, 0x00, 0x18, 0xFE]);
    m.cpu.pc = 0x4000;

    let stops = StopSet::new().with(Stop::Pc(0x4004));
    let out = m.run_until(&stops, m.cycles() + Machine::ms_to_cycles(50.0));
    assert!(
        matches!(out.reason, StopReason::Condition(0)),
        "should have stopped on the address, got {:?} at PC={:04X}",
        out.reason,
        m.cpu.pc
    );
    assert_eq!(m.cpu.pc, 0x4004, "and stopped before executing it");
    assert!(
        out.cycles_run < 200,
        "it should stop the moment it arrives, not a slice later: {} cycles",
        out.cycles_run
    );
}

#[test]
fn identical_scripted_sessions_are_bit_identical() {
    let run = || {
        let mut m = booted(MachineConfig::base_16k());
        command(&mut m, "10 FOR I=1 TO 20:S=S+I*I:NEXT\n");
        command(&mut m, "RUN\n");
        command(&mut m, "PRINT S\n");
        (m.cycles(), screen(&m), m.hw.video.ram().to_vec())
    };
    assert_eq!(run(), run(), "the machine must be deterministic");
}

#[test]
fn a_reset_clears_the_port_ff_latch_but_not_the_character_generator() {
    // The two are different parts. The 74LS175 that holds bits 0-3 is cleared, but the
    // 74LS74 holding the generator selection has both asynchronous inputs tied idle in
    // the switchable jumper position, so nothing on the board can put it back — only
    // another write to the port.
    let cfg = MachineConfig {
        video: VideoConfig {
            chargen: CharGenJumper::Switchable,
            ..Default::default()
        },
        ..MachineConfig::base_16k()
    };
    let roms = Roms::embedded().with_alt_charset(&[0u8; 1024]);
    let mut m = Machine::new(cfg, roms).expect("valid configuration");

    // LD A,88h / OUT (0FFh),A — 32 columns and generator B in one write.
    m.write_bytes(0x4000, &[0x3E, 0x88, 0xD3, 0xFF, 0x76]);
    m.cpu.pc = 0x4000;
    m.run_until(&StopSet::new(), m.cycles() + Machine::ms_to_cycles(1.0));
    assert_eq!(m.hw.port_ff, 0x08);
    assert!(m.hw.video.wide);
    assert!(m.hw.video.alt_charset);

    m.reset();
    assert_eq!(m.hw.port_ff, 0, "the latch clears");
    assert!(!m.hw.video.wide, "and with it the display width");
    assert!(
        m.hw.video.alt_charset,
        "but the character generator flip-flop has no reset line"
    );
}

#[test]
fn the_rom_undoes_a_bare_out_to_the_character_generator_bit() {
    // The ROM never reads port FF back, so it rewrites the whole byte from its own
    // shadow at 403Dh. `04C3` is `LD A,(403Dh) / AND 0F7h / LD (403Dh),A /
    // OUT (0FFh),A` — the "64 characters per line" routine — and `04F6` is the same
    // with `OR 08h` for 32. Both preserve bit 7 *of the shadow*, so an `OUT 255,128`
    // that BASIC issues without touching 403Dh is undone the moment the ROM next
    // sets the width. Software that wants the second generator has to POKE the shadow
    // too. This is ROM behaviour, not an emulator quirk, and it is the first thing
    // anyone driving the Japanese machine trips over.
    let cfg = MachineConfig {
        video: VideoConfig {
            chargen: CharGenJumper::Switchable,
            ..Default::default()
        },
        ..MachineConfig::base_16k()
    };
    let roms = Roms::embedded().with_alt_charset(&[0u8; 1024]);
    let boot = |cfg: MachineConfig| {
        let mut m = Machine::new(cfg, roms.clone()).expect("valid configuration");
        wait_for(&mut m, "MEM SIZE", 2000.0);
        let until = m.type_text("\n", &TypingTiming::SAFE, InputSource::Agent);
        m.run_to_cycle(until);
        wait_for(&mut m, "READY", 2000.0);
        m
    };

    let mut m = boot(cfg.clone());
    command(&mut m, "OUT 255,128\n");
    assert!(
        !m.hw.video.alt_charset,
        "the ROM's own rewrite should have put generator A back"
    );

    let mut m = boot(cfg);
    command(&mut m, "POKE 16445,128:OUT 255,128\n");
    assert!(
        m.hw.video.alt_charset,
        "with the shadow set too, the rewrite carries bit 7 and the switch holds"
    );
}
