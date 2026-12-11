//! When the CPU last touched each device.

/// When the CPU last touched each device, in T-states.
///
/// A side channel, not state, in the shape [`Cassette::out`](crate::cassette::Cassette::out)
/// already establishes: skipped by serde, equal to everything. Two machines differing only
/// in when their tape was last read are the same machine, and a snapshot that carried these
/// would compare unequal to the machine it was saved from over nothing but a lamp.
///
/// **Stamps, not flags.** A front-end samples this at whatever rate it repaints — the
/// window publishes a view every 8 ms and paints every 16 — so a consumer reading booleans
/// would miss edges it had no way to notice missing. "When did it last happen" survives any
/// sampling rate, and a caller compares it against the current cycle to decide how long a
/// lamp stays lit.
///
/// Only the CPU writes here. The debugger's [`Hardware::peek`](super::Hardware::peek) and
/// [`Hardware::poke`](super::Hardware::poke) go nowhere near it: looking at a machine must not
/// make its lamps flicker, or opening the memory editor on `37EC` would light the drive.
#[derive(Clone, Copy, Debug, Default)]
pub struct Activity {
    /// The FD1771's own registers, and the `37E0` latch that selects a drive and runs its
    /// motor. Only with a controller fitted — on a cassette machine that latch is wired to
    /// nothing.
    pub floppy: Option<u64>,
    /// Port `FF` in either direction with the motor relay closed, and the `37E4` latch that
    /// routes the relay to a deck.
    pub cassette: Option<u64>,
    /// The cassette DAC driven with the relay *open*, which is a program using the port as
    /// a speaker rather than as a tape.
    pub sound: Option<u64>,
    /// Ports `E8`–`EB`, with a card fitted to answer them.
    pub rs232: Option<u64>,
    /// The printer strobe, and the status poll that waits for the printer to take it.
    pub printer: Option<u64>,
}

impl Activity {
    /// Latest wins, so a poll in the middle of a transfer holds the lamp lit rather than
    /// stepping it back to an earlier access.
    #[inline]
    pub(super) fn touch(slot: &mut Option<u64>, cycle: u64) {
        *slot = Some(slot.unwrap_or(cycle).max(cycle));
    }
}

// Not part of what a machine *is*; see the doc above. `Hardware` derives `PartialEq`, so
// without this a restored snapshot would compare unequal to the machine it came from.
impl PartialEq for Activity {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for Activity {}
