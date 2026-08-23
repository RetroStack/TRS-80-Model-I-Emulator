//! The values `trs80-core` and `trs80-tape` both derive from the schematics.
//!
//! Each crate defines them independently, and neither depends on the other at build
//! time — `trs80-tape` is a dev-dependency here, which is exactly enough to compare
//! them without adding an edge to the real dependency graph.
//!
//! They are not arbitrary. The clock sets the cassette bit cell, and the DAC levels are
//! what the emulated machine outputs and what the codecs expect to see coming back. If
//! the two copies ever disagree, tapes written by this project round-trip through it
//! perfectly and load on nothing else — the failure mode the note in `trs80-asm`'s
//! `out.rs` describes for the SYSTEM tape records, which is what motivated checking.

#[test]
fn the_two_crates_agree_about_the_machine() {
    assert_eq!(
        trs80_core::CPU_HZ as u64,
        trs80_tape::CPU_HZ,
        "the Z80A clock differs between trs80-core and trs80-tape"
    );
    assert_eq!(
        trs80_core::LEVEL_MV,
        trs80_tape::LEVEL_MV,
        "the cassette DAC levels differ between trs80-core and trs80-tape"
    );
    assert_eq!(
        trs80_core::REST_MV,
        trs80_tape::REST_MV,
        "the cassette rest level differs between trs80-core and trs80-tape"
    );
}

/// Sanity, so the test above cannot pass by both sides being wrong in the same way.
/// 1.774080 MHz is the Model I's crystal divided down; everything else here follows.
#[test]
fn the_clock_is_the_one_on_the_schematic() {
    assert_eq!(trs80_core::CPU_HZ, 1_774_080);
    // The DAC rests at 0.46 V, and D1 dominates, so codes 2 and 3 are both 0 V.
    assert_eq!(trs80_core::LEVEL_MV, [460, 850, 0, 0]);
    assert_eq!(trs80_core::REST_MV, 460);
}
