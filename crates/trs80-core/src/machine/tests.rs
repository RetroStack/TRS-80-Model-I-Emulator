use super::*;

/// `ms` reaches this from JSON at seven call sites in the agent surface, and an
/// f64 -> u64 cast saturates rather than wrapping. Without a clamp, 1e17 became
/// u64::MAX and the deadline arithmetic downstream overflowed: a panic on the
/// machine thread in debug, and in release a deadline in the *past*, so a run
/// asking for effectively forever returned instantly.
#[test]
fn a_run_length_cannot_overflow_the_cycle_count() {
    let max = Machine::ms_to_cycles(Machine::MAX_RUN_MS);
    for ms in [1e17, 1e300, f64::INFINITY, f64::MAX] {
        assert_eq!(Machine::ms_to_cycles(ms), max, "{ms}");
    }
    // A deadline built from the clamp still fits, from anywhere in a session.
    assert!(u64::MAX - max > CPU_HZ * 60 * 60 * 24);

    // Negative is nothing; NaN is not a duration, so it becomes the maximum
    // rather than silently meaning "do not run".
    assert_eq!(Machine::ms_to_cycles(-1.0), 0);
    assert_eq!(Machine::ms_to_cycles(f64::NAN), max);

    // Ordinary values are untouched.
    assert_eq!(Machine::ms_to_cycles(1000.0), CPU_HZ);
}

/// A machine at `0x7000` running `code`, with interrupts off and in mode 1, as the ROM
/// leaves them, and nothing else going on.
fn running(cfg: crate::MachineConfig, code: &[u8]) -> Machine {
    let mut m = Machine::new(cfg, crate::Roms::embedded()).expect("a valid machine");
    m.reset();
    for (i, &b) in code.iter().enumerate() {
        m.poke(0x7000 + i as u16, b);
    }
    m.cpu.pc = 0x7000;
    m.cpu.iff1 = false;
    m.cpu.iff2 = false;
    m.cpu.im = 1;
    m
}

/// T-states from now until the CPU reaches the mode-1 vector, or `None` within a frame.
fn until_vector(m: &mut Machine) -> Option<u64> {
    let start = m.cpu.cycles;
    let stops = StopSet::new().with(Stop::Pc(0x0038));
    let out = m.run_until(&stops, start + 40_000);
    matches!(out.reason, StopReason::Condition(_)).then(|| m.cpu.cycles - start)
}

/// An interrupt that is waiting when `EI` runs is taken one instruction later, as the chip
/// takes it, wherever in a slice that falls.
///
/// The run loop offered interrupts only between slices, so a request that rose while
/// interrupts were off waited for the next slice boundary once `EI` turned them on: up to
/// 29,568 T-states, a sixtieth of a second, during which the program ran on as if no
/// interrupt were pending. `Machine::step` has always checked after every instruction.
#[test]
fn a_pending_interrupt_is_taken_one_instruction_after_ei() {
    // EI; NOP; JR $.
    let mut m = running(crate::MachineConfig::ei_48k(), &[0xFB, 0x00, 0x18, 0xFE]);
    // The real-time clock ticked while interrupts were off.
    m.hw.ei
        .as_mut()
        .expect("an Expansion Interface")
        .timer_intrq = true;
    let took = until_vector(&mut m).expect("the interrupt was never taken");
    // EI (4) and the NOP after it (4), then the mode-1 acknowledge (13).
    assert!(took <= 21, "taken {took} T-states after EI");
}

/// The same for a request the program raises itself mid-slice: a Force Interrupt with
/// "immediate" set raises INTRQ at once, and a `HALT` after `EI` waits for exactly that.
#[test]
fn an_interrupt_the_program_raises_is_taken_before_the_slice_ends() {
    // LD A,0D8h; LD (37ECh),A; EI; HALT.
    let code = [0x3E, 0xD8, 0x32, 0xEC, 0x37, 0xFB, 0x76];
    let mut m = running(crate::MachineConfig::ei_48k_disk(), &code);
    let took = until_vector(&mut m).expect("the interrupt was never taken");
    // 7 + 13 + 4, a HALT cycle or two, and the acknowledge.
    assert!(took <= 60, "taken {took} T-states after the command");
}

/// A watched access made by a run that was not watching is not reported by the next run
/// that is, at whatever address that run happens to be.
///
/// The hit was recorded on every watched access but taken only by a run watching for it,
/// so one left behind by a call, a typing run or a step over stopped a later run at an
/// unrelated program counter.
#[test]
fn a_hit_from_a_run_that_was_not_watching_does_not_stop_the_next() {
    // LD A,1; LD (7E00h),A; JR $.
    let code = [0x3E, 0x01, 0x32, 0x00, 0x7E, 0x18, 0xFE];
    let mut m = running(crate::MachineConfig::default(), &code);
    m.hw.watch.watch_write(0x7E00, 0x7E00);
    let start = m.cpu.cycles;
    m.run_until(&StopSet::new(), start + 1_000);
    assert_eq!(m.peek(0x7E00), 1, "the write happened");

    let watching = StopSet::new().with(Stop::Watchpoint);
    let out = m.run_until(&watching, m.cpu.cycles + 1_000);
    assert_eq!(
        out.reason,
        StopReason::Deadline,
        "stopped at {:04X}",
        m.cpu.pc
    );
}

/// A power cycle part-way through typed text lets go of the key that was down.
///
/// Reset threw away the queue of scheduled key events, releases included, but not the
/// matrix. A key already pressed lost the release that was coming, stayed down in its
/// source's plane, was seen by the ROM at MEM SIZE? and swallowed every later press of
/// the same key. Typing that has not happened yet ends with the power, as it would.
#[test]
fn a_reset_mid_typing_leaves_no_key_held() {
    let mut m = Machine::new(crate::MachineConfig::default(), crate::Roms::embedded())
        .expect("a valid machine");
    m.reset();
    let timing = TypingTiming::default();
    m.type_text("AB", &timing, InputSource::Agent);
    // Past the first press, short of its release.
    m.run_cycles(timing.hold / 2);
    assert!(m.hw.keyboard.any_down(), "the first key was never pressed");

    m.reset();
    assert!(
        !m.hw.keyboard.any_down(),
        "a key stayed down through the reset"
    );
    assert!(
        m.inputs.is_empty(),
        "the rest of the typing survived the reset"
    );

    // A key held by another source, with no release queued, is left as it is: a person
    // is still holding it, and their own key-up will come.
    m.hw.keyboard.set(InputSource::Human, Key::Space, true);
    m.type_text("A", &timing, InputSource::Agent);
    m.run_cycles(timing.hold / 2);
    m.reset();
    assert!(m.hw.keyboard.is_down(Key::Space));
    assert!(!m.hw.keyboard.is_down(Key::A));
}

/// Swapping the disk in a drive leaves the head where it is, as the documentation says
/// and as a real drive does.
///
/// `Drive::insert` put the head back on track zero, so after a swap mid-session the
/// track register said one track and the head sat on another: TRACK ZERO was reported
/// when it was not true, and the next relative step started from the wrong place.
#[test]
fn a_disk_swap_leaves_the_head_where_it_was() {
    let mut m = Machine::new(crate::MachineConfig::ei_48k_disk(), crate::Roms::embedded())
        .expect("a valid machine");
    m.reset();
    m.insert_disk(0, Arc::new(trs80_disk::jv1::blank(40)));
    let fdc = m.hw.fdc.as_mut().expect("a floppy controller");
    fdc.drives[0].seek_to(12);

    m.insert_disk(0, Arc::new(trs80_disk::jv1::blank(40)));
    let fdc = m.hw.fdc.as_ref().expect("a floppy controller");
    assert_eq!(fdc.drives[0].head(), 12);
    // After a Restore the chip shows type I status, which is where TRACK ZERO appears.
    let drive0 = 0x01;
    let status = fdc.status(m.cpu.cycles, drive0);
    assert_eq!(
        status & crate::disk::fdc::status::TRACK_ZERO,
        0,
        "status {status:02X}"
    );
}

/// A 32-column screen reads as the characters on it, once each.
///
/// In 32-column mode each character fills two columns, and the text readout walked all
/// 64, so `HELLO` read as `HHEELLLLOO`: a run waiting for `HELLO` after `CHR$(23)`
/// never stopped, and an agent reading the screen saw every word doubled.
#[test]
fn a_wide_screen_reads_each_character_once() {
    let mut m = Machine::new(crate::MachineConfig::default(), crate::Roms::embedded())
        .expect("a valid machine");
    m.reset();
    for col in 0..COLS as u16 {
        m.poke(VRAM_BASE + col, b' ');
    }
    // The ROM's driver writes the even cells in this mode; the odd ones keep what they had.
    for (i, &c) in b"HELLO".iter().enumerate() {
        m.poke(VRAM_BASE + 2 * i as u16, c);
        m.poke(VRAM_BASE + 2 * i as u16 + 1, b'X');
    }
    let row = CellRect {
        col: 0,
        row: 0,
        w: 64,
        h: 1,
    };
    assert_eq!(m.text(row, TextEncoding::Ascii, true), "HXEXLXLXOX\n");

    m.hw.video.wide = true;
    assert_eq!(m.text(row, TextEncoding::Ascii, true), "HELLO\n");
    let stops = StopSet::new().with(Stop::ScreenContains {
        rect: CellRect::FULL,
        needle: "HELLO".into(),
    });
    let out = m.run_until(&stops, m.cpu.cycles + 1_000);
    assert!(
        matches!(out.reason, StopReason::Condition(_)),
        "{:?}",
        out.reason
    );

    // A rectangle that starts on the right half of a character still shows it.
    let from_odd = CellRect {
        col: 1,
        row: 0,
        w: 5,
        h: 1,
    };
    assert_eq!(m.text(from_odd, TextEncoding::Ascii, true), "HEL\n");
}

/// A snapshot restores only onto the machine it was taken on, doubler, drives and
/// printer included.
///
/// The fingerprint covers the RAM, the cards and the ROMs, not the doubler, the drive
/// specs, the printer or the video options, and a restore replaced the configuration
/// wholesale: a Percom machine's state file silently turned a machine without a doubler
/// into one with.
/// A snapshot from another build says whether that build was older or newer, and what to
/// do; one from another machine says what has to match. Both said only "a different
/// version" or "a different configuration".
#[test]
fn a_refused_snapshot_says_what_would_restore_it() {
    use alloc::string::ToString;
    let older = SnapshotError::Version(SNAPSHOT_VERSION - 1).to_string();
    let newer = SnapshotError::Version(SNAPSHOT_VERSION + 1).to_string();
    assert_ne!(older, newer);
    assert!(older.contains("older"), "{older}");
    assert!(newer.contains("newer"), "{newer}");
    let reads = alloc::format!("v{SNAPSHOT_VERSION}");
    assert!(
        older.contains(&reads) && newer.contains(&reads),
        "{older} / {newer}"
    );
    let mismatch = SnapshotError::ConfigMismatch.to_string();
    assert!(
        mismatch.contains("RAM") && mismatch.contains("ROM"),
        "{mismatch}"
    );
}

/// A restore brings back the machine, not its outbox. The events queued at the
/// checkpoint were collected after it, so restoring them handed them over a second time:
/// a byte the printer had already printed, printed again.
#[test]
fn a_restore_does_not_hand_over_collected_events_again() {
    let mut m = Machine::new(crate::MachineConfig::base_16k(), crate::Roms::embedded())
        .expect("a valid machine");
    m.reset();
    m.drain_events();
    m.hw.events.push_back(MachineEvent::PrinterByte(0x41));
    let snap = m.snapshot();
    let collected = m.drain_events();
    assert!(matches!(collected[..], [MachineEvent::PrinterByte(0x41)]));
    m.restore(&snap).expect("its own snapshot");
    assert!(m.drain_events().is_empty(), "the printed byte came back");
}

/// A run dated after the clock, as a pending run is when a restore puts the clock back
/// past its start, has run nothing. Counting it as `cycles - start` underflowed.
#[test]
fn a_run_dated_after_the_clock_has_run_nothing() {
    let mut m = Machine::new(crate::MachineConfig::base_16k(), crate::Roms::embedded())
        .expect("a valid machine");
    m.reset();
    let now = m.cycles();
    let out = m.run_slice(&StopSet::new(), now + 1_000, now + 5_000_000, 0);
    assert_eq!(out.cycles_run, 0);
}

#[test]
fn a_snapshot_from_a_machine_with_another_doubler_is_refused() {
    let roms = crate::Roms::embedded;
    let mut percom = crate::MachineConfig::ei_48k_disk();
    if let Some(ei) = percom.ei.as_mut() {
        ei.disk.doubler = crate::Doubler::Percom;
    }
    let mut from = Machine::new(percom.clone(), roms()).expect("a valid machine");
    from.reset();
    let snap = from.snapshot();

    let mut plain = Machine::new(crate::MachineConfig::ei_48k_disk(), roms()).expect("valid");
    plain.reset();
    assert_eq!(plain.restore(&snap), Err(SnapshotError::ConfigMismatch));
    assert_eq!(
        plain.config().ei.unwrap().disk.doubler,
        crate::Doubler::None
    );

    // The same machine restores, and so does one that differs only in how its RAM was
    // filled at power-on, which the snapshot's own RAM overrides anyway.
    let mut same = Machine::new(percom.clone(), roms()).expect("valid");
    assert_eq!(same.restore(&snap), Ok(()));
    let mut refilled = percom.clone();
    refilled.ram_fill = crate::RamFill::Pattern(0x5A);
    assert_ne!(refilled.ram_fill, percom.ram_fill);
    let mut other = Machine::new(refilled, roms()).expect("valid");
    assert_eq!(other.restore(&snap), Ok(()));
}

/// Restoring a snapshot keeps the watchpoints set now, as it keeps the breakpoints.
///
/// Watch ranges and the last hit live on the hardware, which a restore replaced
/// wholesale, so loading a checkpoint dropped every watch set since, brought back ones
/// taken away, and could revive a hit already reported. Breakpoints live on the machine
/// and were untouched, so the two halves of the debugger disagreed. What to stop on is
/// the debugger's, not the machine's.
#[test]
fn a_restore_keeps_the_watchpoints_set_now() {
    let mut m = Machine::new(crate::MachineConfig::default(), crate::Roms::embedded())
        .expect("a valid machine");
    m.reset();
    m.hw.watch.watch_write(0x4000, 0x4001);
    m.hw.watch_hit = Some(crate::debug::WatchHit {
        addr: 0x4000,
        write: true,
        value: 1,
    });
    let snap = m.snapshot();

    m.hw.watch.clear();
    m.hw.watch.watch_write(0x5000, 0x5000);
    m.hw.watch_hit = None;
    m.restore(&snap).expect("the snapshot restores");

    assert_eq!(m.hw.watch.list(), [(0x5000, 0x5000, true)]);
    assert_eq!(m.hw.watch_hit, None, "a reported hit came back");
}
