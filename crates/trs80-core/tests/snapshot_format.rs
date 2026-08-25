//! The snapshot wire format, pinned to actual bytes.
//!
//! `SNAPSHOT_VERSION` is one hand-maintained constant. What it is supposed to describe
//! is the encoding of everything reachable from [`Snapshot`] — roughly thirty
//! `Serialize` derives spread across `machine.rs`, `bus.rs`, `video.rs`, `keyboard.rs`,
//! `cassette.rs`, `config.rs`, `debug.rs` and `trs80-z80`. Nothing connects the two.
//!
//! Postcard is not self-describing. It writes fields positionally and enum variants as
//! their index, so reordering two same-width fields, inserting a variant in the middle
//! of an enum, or changing a `bool` to a struct all change the encoding **with no
//! compile error and no test failure** — and a file written by the old build then
//! decodes into plausible garbage under the new one, because the version still says 1.
//!
//! The other snapshot tests round-trip in process, which cannot see this by
//! construction: they encode and decode with the same code.
//!
//! So this test encodes a fixed machine and asserts the exact byte length and a hash of
//! the result. **If it fails, the wire format changed.** That is not necessarily wrong —
//! but it means `SNAPSHOT_VERSION` in `machine.rs` must go up, and the constants below
//! must be updated in the same commit.

use trs80_core::machine::SNAPSHOT_VERSION;
use trs80_core::{Machine, MachineConfig, Roms};

/// Byte length of the canonical snapshot below.
const GOLDEN_LEN: usize = 17_619;
/// FNV-1a of the canonical snapshot below.
const GOLDEN_HASH: u64 = 0x9625_0EC0_2D35_6B9E;

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// A machine in a fixed, reproducible state. Deliberately not booted: running the ROM
/// would make the bytes depend on emulation behaviour rather than on the format, and
/// this test is about the format.
fn canonical() -> Machine {
    let mut m = Machine::new(MachineConfig::base_16k(), Roms::embedded()).unwrap();
    m.reset();
    m
}

#[test]
fn the_snapshot_wire_format_has_not_changed() {
    let bytes = postcard::to_allocvec(&canonical().snapshot()).expect("encode");
    let hash = fnv1a(&bytes);

    assert_eq!(
        (bytes.len(), hash),
        (GOLDEN_LEN, GOLDEN_HASH),
        "\n\
         The snapshot wire format changed.\n\
         \n\
         Postcard is positional, so this is invisible to the compiler: a reordered\n\
         field or an inserted enum variant re-encodes silently, and an old file then\n\
         restores as garbage while still claiming version {SNAPSHOT_VERSION}.\n\
         \n\
         If the change is intended, bump SNAPSHOT_VERSION in\n\
         crates/trs80-core/src/machine.rs and set the constants at the top of this\n\
         file to len={} hash=0x{:016X}.\n",
        bytes.len(),
        hash
    );
}

/// The version is the first field, so it can be read without decoding the rest. It was
/// only ever compared *after* a full decode, which meant a file from a future build
/// failed inside postcard with a codec error rather than the message written for it.
#[test]
fn the_version_can_be_read_before_the_body() {
    let bytes = postcard::to_allocvec(&canonical().snapshot()).expect("encode");
    let (version, _rest) = postcard::take_from_bytes::<u16>(&bytes).expect("peek");
    assert_eq!(version, SNAPSHOT_VERSION);
}
