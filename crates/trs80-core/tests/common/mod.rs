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
    CellRect, CharSet, InputSource, Machine, MachineConfig, Roms, Stop, StopReason, StopSet,
    TextEncoding, TypingTiming,
};

/// One of the combined system ROM images in `roms/system/`, with the name of its file.
///
/// The name is only ever used to say which image an assertion failed on, which matters
/// when a test loops over all eight of them.
pub struct SystemRom {
    pub name: &'static str,
    pub image: &'static [u8],
}

/// How long BASIC must be quiet before a command counts as finished.
///
/// Eight frames rather than six: a tape or disk operation pauses mid-command while the
/// motor runs, and the shorter window called that "settled".
const QUIET: u64 = trs80_core::CYCLES_PER_FRAME * 8;

pub fn machine(cfg: MachineConfig) -> Machine {
    Machine::new(cfg, Roms::embedded()).expect("valid configuration")
}

/// The same, on any of the eight shipped system ROMs rather than the embedded v1.3.
pub fn machine_with_rom(cfg: MachineConfig, rom: &SystemRom) -> Machine {
    let roms = Roms::from_image(rom.image, CharSet::Cg2.bytes())
        .unwrap_or_else(|e| panic!("{}: {e}", rom.name));
    Machine::new(cfg, roms).unwrap_or_else(|e| panic!("{}: {e}", rom.name))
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

/// The same, on any ROM that reaches BASIC at all.
///
/// The prompt is not the same on every ROM: Level II said `MEMORY SIZE?` until v1.3
/// shortened it to `MEM SIZE?`, and Level I has no prompt at all. Waiting on `SIZE?`
/// covers the ones that ask and racing it against `READY` covers the one that does
/// not — the same shape as `boot_basic` in the CLI, which had this right long before
/// any test exercised a ROM other than v1.3.
///
/// The diagnostic ROM never reaches BASIC and must not be passed here.
pub fn booted_with_rom(cfg: MachineConfig, rom: &SystemRom) -> Machine {
    let mut m = machine_with_rom(cfg, rom);
    let stops = StopSet::new()
        .with(Stop::ScreenContains {
            rect: CellRect::FULL,
            needle: "SIZE?".into(),
        })
        .with(Stop::ScreenContains {
            rect: CellRect::FULL,
            needle: "READY".into(),
        });
    let out = m.run_until(&stops, m.cycles() + Machine::ms_to_cycles(4000.0));
    assert!(
        matches!(out.reason, StopReason::Condition(_)),
        "{}: reached neither a memory-size prompt nor READY. Screen:\n{}",
        rom.name,
        screen(&m)
    );

    if screen(&m).contains("SIZE?") {
        let until = m.type_text("\n", &TypingTiming::SAFE, InputSource::Agent);
        m.run_to_cycle(until);
    }
    wait_for(&mut m, "READY", 4000.0);
    m
}

/// Type a line, press ENTER, and run until BASIC is idle again.
///
/// `ms` is a ceiling, not a wait: tape operations take several emulated seconds — the
/// leader alone is 4.1 — where an expression is done almost at once.
/// The BASIC program in memory, TXTTAB to VARTAB: the bytes a `CSAVE` writes.
pub fn program_image(m: &Machine) -> Vec<u8> {
    let (start, end) = (
        m.read_u16(trs80_basic::TXTTAB),
        m.read_u16(trs80_basic::VARTAB),
    );
    (start..end).map(|a| m.peek(a)).collect()
}

/// The level changes in a cassette's output log, as `(cycle, level)`: what the tape codecs
/// decode.
pub fn level_changes(evs: &[trs80_core::CasEvent]) -> impl Iterator<Item = (u64, u8)> + '_ {
    evs.iter().filter_map(|e| match e {
        trs80_core::CasEvent::Level { cycle, level } => Some((*cycle, *level)),
        _ => None,
    })
}

pub fn command(m: &mut Machine, line: &str, ms: f64) {
    let until = m.type_text(line, &TypingTiming::FAST, InputSource::Agent);
    m.run_to_cycle(until);
    let stops = StopSet::new().with(Stop::Idle {
        quiet_cycles: QUIET,
    });
    m.run_until(&stops, m.cycles() + Machine::ms_to_cycles(ms));
}
