//! The snapshot wire format, pinned to actual bytes.
//!
//! `SNAPSHOT_VERSION` is one hand-maintained constant. What it is supposed to describe
//! is the encoding of everything reachable from [`Snapshot`] — roughly thirty
//! `Serialize` derives spread across `machine.rs`, `bus/`, `video.rs`, `keyboard.rs`,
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

use std::sync::Arc;
use trs80_core::machine::SNAPSHOT_VERSION;
use trs80_core::{Doubler, Machine, MachineConfig, PrinterConfig, Roms};
use trs80_disk::jv1;

/// Byte length of the canonical snapshot below.
const GOLDEN_LEN: usize = 17_619;
/// FNV-1a of the canonical snapshot below.
const GOLDEN_HASH: u64 = 0xCDB0_06B1_7D5C_759D;

/// Byte length of the expanded machine below.
///
/// Changed once without a `SNAPSHOT_VERSION` bump, deliberately: the format fill of a
/// blank disk went from `00` to the `E5` a real format writes, and the drive's
/// content-derived `disk_id` moved with it. The *encoding* is untouched, so snapshots
/// written by older builds still decode correctly — what changed is one field's value,
/// not where or how it is written. A genuine format change still needs the version bump
/// the header describes.
///
/// And a second time, for the same kind of reason: the machine below now writes the
/// drive-select latch as well as the cassette latch, so two fields that had been zero
/// hold values. Five more bytes, all of them the motor one-shot's deadline, which is a
/// varint and was a single zero byte before.
const GOLDEN_EI_LEN: usize = 50_481;
/// FNV-1a of the expanded machine below.
const GOLDEN_EI_HASH: u64 = 0xAC2A_2AE9_D566_858B;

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
         crates/trs80-core/src/machine/snapshot.rs and set the constants at the top of this\n\
         file to len={} hash=0x{:016X}.\n",
        bytes.len(),
        hash
    );
}

/// Everything the machine above leaves out.
///
/// `base_16k` sets `ei: None`, and a disk-less machine has `fdc: None` and
/// `serial: None` besides. Postcard writes each of those as a single byte, so the
/// golden above pins the CPU, the video, the keyboard, the cassette and the config —
/// and nothing else. `Ei`, `Fdc`, its four `Drive`s and `Serial` are the larger part of
/// the reachable format, and no test encoded them at all: a reordered field in any of
/// them changed the wire format with nothing to notice.
///
/// So this is the same idea as the machine above, configured to make those three
/// `Option`s `Some`. The enum-valued fields are set away from their defaults on
/// purpose — a variant inserted into `Doubler` or `PrinterConfig` shifts the index this
/// encodes, which is exactly the change that is otherwise invisible.
fn canonical_ei() -> Machine {
    let mut cfg = MachineConfig::ei_48k_disk();
    let ei = cfg
        .ei
        .as_mut()
        .expect("ei_48k_disk fits an Expansion Interface");
    ei.rs232 = true;
    ei.printer_port = true;
    ei.disk.doubler = Doubler::Percom;
    cfg.printer = PrinterConfig::Capture;
    let mut m = Machine::new(cfg, Roms::embedded()).expect("a valid expanded machine");
    m.reset();
    // A disk in drive 0 gives that drive a non-zero `disk_id`. The image itself is
    // `#[serde(skip)]`, so this pins the identity field rather than 109 KB of surface.
    m.insert_disk(0, Arc::new(jv1::blank(35)));

    // Then drive the latches into distinct states. This is not decoration: postcard
    // writes integers as varints, so a zero `u8` and a zero `u64` are both the single
    // byte 0x00 — and two adjacent zero-valued fields can be *swapped* without moving
    // one byte of the encoding. A golden taken from a freshly reset machine is almost
    // all zeros, which is exactly the case where it cannot see a reorder. Verified: with
    // these writes removed, exchanging `Ei::cassette_unit` and `Ei::oneshot_until`
    // leaves the hash identical.
    //
    // The Expansion Interface is memory-mapped, so this reaches it without executing a
    // single ROM instruction — the machine stays unbooted, and the bytes stay a
    // property of the format rather than of emulation behaviour.
    //
    // `37E0` and `37E4` are two latches, and for a long time only the second was written
    // here, under a comment that described the first. `Ei::latched_select` and
    // `Ei::oneshot_until` therefore stayed zero, and those are two of the fields the
    // paragraph above is about.
    m.poke(0x37E0, 0x02); // drive-select latch: drive 1, and the motor one-shot armed
    m.poke(0x37E4, 0x01); // cassette latch: unit 2
    m.poke(0x37ED, 12); // FD1771 track register
    m.poke(0x37EE, 34); // sector register
    m
}

#[test]
fn the_expanded_wire_format_has_not_changed() {
    let bytes = postcard::to_allocvec(&canonical_ei().snapshot()).expect("encode");
    let hash = fnv1a(&bytes);

    assert_eq!(
        (bytes.len(), hash),
        (GOLDEN_EI_LEN, GOLDEN_EI_HASH),
        "\n\
         The wire format of the Expansion Interface, the FD1771 or the RS-232 card\n\
         changed. The same rules as above apply: if the change is intended, bump\n\
         SNAPSHOT_VERSION in crates/trs80-core/src/machine/snapshot.rs and set the constants at\n\
         the top of this file to len={} hash=0x{:016X}.\n",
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

/// **`Hardware::activity` must not reach the wire.** The two goldens above are why.
///
/// `Activity` is five `Option<u64>`s carried on `Hardware` for an activity lamp, marked
/// `#[serde(skip)]`. If that skip is ever removed, postcard starts writing five fields into
/// the middle of `Hardware` — the encoding changes, every snapshot written by an older
/// build decodes into garbage while still claiming version 1, and the machine's byte image
/// starts depending on when its tape was last read.
///
/// The goldens would catch that, with a message about a wire format change and no idea
/// which field caused it. This says which, and says so from the state that makes it visible:
/// a machine with every stamp set must encode to exactly the same bytes as one with none.
#[test]
fn activity_stays_out_of_the_wire_image() {
    let quiet = postcard::to_allocvec(&canonical_ei().snapshot()).expect("encode");

    let mut busy = canonical_ei();
    busy.hw.activity = trs80_core::Activity {
        floppy: Some(1),
        cassette: Some(2),
        sound: Some(3),
        rs232: Some(4),
        printer: Some(5),
    };
    let loud = postcard::to_allocvec(&busy.snapshot()).expect("encode");

    assert_eq!(
        (loud.len(), fnv1a(&loud)),
        (quiet.len(), fnv1a(&quiet)),
        "activity reached the snapshot: it is a side channel, not state, so it must be \
         #[serde(skip)] on Hardware — see the doc on trs80_core::Activity"
    );

    // And a machine restored from a snapshot compares equal to the one it was saved from,
    // which is the other half of the same argument: `Hardware` derives `PartialEq`, so
    // `Activity` has a hand-written one that is equal to everything. `Hardware` has no
    // `Debug`, so this is an `assert!` rather than an `assert_eq!`.
    let snap = busy.snapshot();
    let mut restored = canonical_ei();
    restored.restore(&snap).expect("restore");
    assert!(
        restored.hw == busy.hw,
        "a reloaded machine differed from the one it was saved from over a lamp"
    );
}
