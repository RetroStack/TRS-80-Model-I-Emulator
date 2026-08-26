//! What every integration test here needs: a machine, and a way to talk to it.
//!
//! These four were written out separately in `boot.rs`, `cassette.rs` and
//! `disk_boot.rs`, and had begun to drift — one `wait_for` reported the cycles it ran
//! and the other did not, and the two `command`s disagreed about how long BASIC has to
//! be quiet before it counts as settled. The differences were accidents, not decisions,
//! and the version kept here is the more informative of each.
//!
//! `trs80-basic`'s `differential.rs` has a fourth copy. It is in another crate, so
//! sharing with it would mean publishing these behind a feature on `trs80-core` — a
//! fair amount of manifest for four test helpers, and the drift that prompted this was
//! all on this side of the line.

#![allow(dead_code)] // Not every test file needs every helper.

use trs80_core::{
    CellRect, InputSource, Machine, MachineConfig, Roms, Stop, StopReason, StopSet, TextEncoding,
    TypingTiming,
};

/// How long BASIC must be quiet before a command counts as finished.
///
/// Eight frames rather than six: a tape or disk operation pauses mid-command while the
/// motor runs, and the shorter window called that "settled".
const QUIET: u64 = trs80_core::CYCLES_PER_FRAME * 8;

pub fn machine(cfg: MachineConfig) -> Machine {
    Machine::new(cfg, Roms::embedded()).expect("valid configuration")
}

pub fn screen(m: &Machine) -> String {
    m.text(CellRect::FULL, TextEncoding::Ascii, true)
}

/// Run until `needle` appears anywhere on screen, or fail with the screen contents.
pub fn wait_for(m: &mut Machine, needle: &str, ms: f64) {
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

/// A machine sitting at the BASIC prompt, past `MEM SIZE?`.
pub fn booted(cfg: MachineConfig) -> Machine {
    let mut m = machine(cfg);
    wait_for(&mut m, "MEM SIZE", 2000.0);
    let until = m.type_text("\n", &TypingTiming::SAFE, InputSource::Agent);
    m.run_to_cycle(until);
    wait_for(&mut m, "READY", 2000.0);
    m
}

/// Type a line, press ENTER, and run until BASIC is idle again.
///
/// `ms` is a ceiling, not a wait: tape operations take several emulated seconds — the
/// leader alone is 4.1 — where an expression is done almost at once.
pub fn command(m: &mut Machine, line: &str, ms: f64) {
    let until = m.type_text(line, &TypingTiming::FAST, InputSource::Agent);
    m.run_to_cycle(until);
    let stops = StopSet::new().with(Stop::Idle {
        quiet_cycles: QUIET,
    });
    m.run_until(&stops, m.cycles() + Machine::ms_to_cycles(ms));
}
