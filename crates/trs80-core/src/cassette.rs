//! The cassette port: two decks, a two-bit DAC out, and one flip-flop in.
//!
//! # The input is a latch, not a level
//!
//! Port `FF` bit 7 is **not** a comparator output that the CPU samples. It is a
//! flip-flop: a pulse on the tape input *sets* it, and **any `OUT` to port `FF`
//! clears it**. The ROM's read-bit routine at `0241` is the proof — it calls `021E`
//! twice per bit, and `021E` rewrites port `FF` *unchanged*:
//!
//! ```text
//! 0243  IN A,(0FFh) / RLA / JR NC,0243h   ; spin until a clock pulse sets the latch
//! 0248  LD B,60h / DJNZ $                  ; wait out the pulse
//! 024C  CALL 021Eh                         ; OUT, value unchanged -> CLEAR THE LATCH
//! 024F  LD B,85h / DJNZ $                  ; wait into the data window
//! 0253  IN A,(0FFh)                        ; set now => a data pulse arrived => bit 1
//! 025B  CALL 021Eh                         ; clear again
//! ```
//!
//! Eighty-two T-states where a `DJNZ` would have been cheaper only makes sense as a
//! side effect, and the read timing confirms it: the writer puts its data pulse
//! 1003 us into the cell but the reader does not sample until ~1739 us, by which time
//! a level would be long gone.
//!
//! Two consequences shape this whole module. The input is answerable **lazily** from
//! the cycle counter at each port access, so no scheduler slot and no wake-ups are
//! needed. And the clear must fire on *every* `OUT` to `FF`, changed value or not,
//! while the output log records only genuine changes to bits 1:0.
//!
//! # Time
//!
//! Tape position is measured in T-states at [`CPU_HZ`](crate::CPU_HZ) — the deck's
//! capstan is driven by the CPU clock. That is not physically true and is exactly
//! what is wanted: a 90-second `CLOAD` finishes in a fraction of a second under
//! `Speed::Unthrottled` with the ROM's own timing loops still satisfied. Baud rate is
//! therefore not a property of the machine or the deck; it is the pulse spacing on
//! the image, and the hardware genuinely cannot tell 250 from 500.

use alloc::sync::Arc;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Output of the two-bit DAC, in millivolts, indexed by port `FF` bits 1:0.
///
/// From the machine's schematics. Rest is **0.46 V, not zero**, and the excursion
/// about it is asymmetric: +390 mV one way, −460 mV the other. D1 dominates, so code
/// 3 is the same 0 V as code 2 — the ROM only ever writes 0, 1 and 2, but a game may
/// write 3 and the table has to answer.
///
/// Independently corroborated by xtrs, whose `value_to_sample[]` carries the same
/// three voltages; it marks code 3 unused and guesses rest, which the schematic
/// resolves to 0 V.
pub const LEVEL_MV: [i16; 4] = [460, 850, 0, 0];

/// How long a pulse holds the input latch's set side after its instant, in T-states.
///
/// A pulse is not an instant on the wire: the writer's excursion lasts 454 T, and its
/// instant is the `1 -> 2` transition in the middle (see `trs80_tape::pulse`). For the
/// negative-going half that follows, the latch's set input is still held, so a clear sent
/// then does not stick. The ROM's bit reader says as much: it waits out the pulse
/// (`0248 LD B,60h / DJNZ $`) before its first clear, which would be needless otherwise.
pub const PULSE_HOLD: u64 = 227;

/// The idle level, and so the DC reference the audio path subtracts. Subtracting it
/// makes silence exactly zero rather than a constant offset.
pub const REST_MV: i16 = LEVEL_MV[0];

/// A change to the cassette port, timestamped. Ordered and lossless, unlike
/// [`MachineEvent`](crate::MachineEvent).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum CasEvent {
    /// Bits 1:0 changed. Emitted only on an actual change, so the ROM's
    /// rewrite-unchanged at `021E` never appears here.
    Level { cycle: u64, level: u8 },
    /// Port `FF` bit 2, the motor relay.
    Motor { cycle: u64, on: bool },
    /// `37E4` bit 0: which deck the motor and the signal are routed to.
    Unit { cycle: u64, unit: u8 },
}

impl CasEvent {
    pub fn cycle(&self) -> u64 {
        match self {
            CasEvent::Level { cycle, .. }
            | CasEvent::Motor { cycle, .. }
            | CasEvent::Unit { cycle, .. } => *cycle,
        }
    }
}

/// About ten emulated seconds of the fastest square wave a Z80 can produce.
///
/// The host drains every slice, so this is only reachable from one very long headless
/// run. Overflow is counted rather than hidden, because a silently truncated
/// recording is the worst outcome this subsystem has.
const OUT_LOG_MAX: usize = 1 << 20;

/// The machine's cassette output: ordered, timestamped and **lossless**.
///
/// Deliberately not built on [`MachineEvent`](crate::MachineEvent), whose ring is
/// capped at 4096 and evicts from the front. A game toggling the DAC produces tens of
/// thousands of transitions per emulated second, so audio and tape recording cannot
/// be built on a lossy stream.
#[derive(Debug, Default)]
pub struct OutLog {
    events: Vec<CasEvent>,
    dropped: u64,
}

impl OutLog {
    fn push(&mut self, ev: CasEvent) {
        if self.events.len() >= OUT_LOG_MAX {
            self.dropped += 1;
            return;
        }
        self.events.push(ev);
    }

    /// Take everything queued, along with the number of transitions lost to overflow
    /// since the last drain. A non-zero count must invalidate any recording in
    /// progress rather than being quietly ignored.
    pub fn take(&mut self) -> (Vec<CasEvent>, u64) {
        let dropped = core::mem::replace(&mut self.dropped, 0);
        (core::mem::take(&mut self.events), dropped)
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn dropped(&self) -> u64 {
        self.dropped
    }
}

// A pending log is not part of what a machine *is*. Two machines differing only in
// what they have yet to emit are the same machine; a snapshot's copy is never drained;
// and restoring rewinds the clock, which makes any transition from the abandoned
// timeline garbage. Skipping it keeps `Hardware: Clone + Eq + Serialize` intact.
impl Clone for OutLog {
    fn clone(&self) -> Self {
        OutLog::default()
    }
}
impl PartialEq for OutLog {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for OutLog {}

/// A tape, as the machine can actually perceive it: the instants at which the read
/// circuit's one-shot fires.
///
/// This is the only representation the hardware can see. Everything a container
/// format carries — DAC codes, PCM samples, byte streams — is reduced to this before
/// it reaches the machine, so there is exactly one pulse detector and three sources.
#[derive(Debug, Default)]
pub struct TapeImage {
    /// Pulse instants in tape T-states from the start, strictly increasing. Never
    /// zero: zero is reserved as the "cursor is stale" marker.
    pulses: Vec<u64>,
    /// FNV-1a over the pulse data. A deck records this so that restoring a snapshot
    /// after swapping tapes rewinds cleanly instead of seeking to a meaningless spot.
    id: u64,
}

impl TapeImage {
    /// Build from pulse instants. Non-increasing instants and a leading zero are
    /// dropped rather than rejected — a decoder working on a noisy recording should
    /// not be able to produce a tape the machine refuses to play.
    pub fn from_pulses(mut pulses: Vec<u64>) -> Self {
        pulses.retain(|&p| p != 0);
        pulses.sort_unstable();
        pulses.dedup();
        let mut id: u64 = 0xcbf2_9ce4_8422_2325;
        for p in &pulses {
            for b in p.to_le_bytes() {
                id ^= b as u64;
                id = id.wrapping_mul(0x100_0000_01b3);
            }
        }
        TapeImage {
            pulses,
            id: id | 1, // never zero; zero means "no tape"
        }
    }

    pub fn pulses(&self) -> &[u64] {
        &self.pulses
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn is_empty(&self) -> bool {
        self.pulses.is_empty()
    }
}

// Comparing two tapes means comparing identity, not several megabytes of pulses.
impl PartialEq for TapeImage {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl Eq for TapeImage {}

/// [`PulseCursor::next`] sentinel meaning the cursor must be rebuilt by binary search.
const STALE: u64 = 0;

/// One of the two decks.
///
/// Every field is an integer or a bool. `Hardware` derives `Eq`, and a float anywhere
/// in here would break that derive all the way up to `Snapshot` — with an error
/// message pointing at `machine.rs` rather than at the offending field. Positions are
/// T-states; conversion to seconds happens in the view layer.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Deck {
    /// Tape position in T-states, valid as of `anchor`.
    pos: u64,
    /// The cycle at which `pos` was last re-anchored.
    anchor: u64,
    /// This deck's capstan is turning: the motor relay is closed *and* this is the
    /// selected unit.
    running: bool,
    /// Position already folded into the latch. `(seen, live_pos]` is unexamined.
    seen: u64,
    /// Identity of the tape `pos` refers to; zero when the deck is empty.
    tape_id: u64,
    /// Reserved, and never read. A Model I has no way to sense a cassette's write-protect
    /// tab, and recording never writes onto the tape in a deck: a take goes to a new file.
    /// Kept because it is part of the snapshot's layout.
    pub write_protect: bool,

    /// Where the reader is in the tape's pulses. Left out of the snapshot and of equality.
    #[serde(skip, default)]
    at: PulseCursor,
}

/// Where a deck's reader is in its tape's pulses: a pure accelerator, rebuilt from `seen`
/// whenever it is stale.
///
/// It is not machine state, so like [`OutLog`] and the bus's `Activity` it is equal to any
/// other: a deck read back from a snapshot, whose cursor starts stale, equals the deck it was
/// saved from. Its default is the stale cursor a decoded deck has always had.
#[derive(Clone, Copy, Debug, Default)]
struct PulseCursor {
    /// Index of the first pulse after `seen`.
    index: u32,
    /// Instant of the pulse `index` points at; `u64::MAX` past the end, [`STALE`] when the
    /// cursor must be rebuilt. The hot path — the ROM spinning on `IN A,(0FFh)` — is one
    /// comparison against this.
    next: u64,
}

impl PartialEq for PulseCursor {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for PulseCursor {}

impl Deck {
    #[inline]
    fn live_pos(&self, cycle: u64) -> u64 {
        if self.running {
            self.pos + cycle.saturating_sub(self.anchor)
        } else {
            self.pos
        }
    }

    /// Advance to `cycle` and report whether any pulse was crossed.
    #[inline]
    fn advance(&mut self, cycle: u64, img: Option<&TapeImage>) -> bool {
        let pos = self.live_pos(cycle);
        // Overwhelmingly the common case: the ROM is spinning on `IN A,(0FFh)` and
        // the next pulse is still in the future. One compare, one store.
        if pos < self.at.next {
            self.seen = pos;
            return false;
        }
        self.advance_slow(pos, img)
    }

    #[cold]
    fn advance_slow(&mut self, pos: u64, img: Option<&TapeImage>) -> bool {
        let Some(img) = img else {
            self.seen = pos;
            self.at.next = u64::MAX;
            return false;
        };
        if self.at.next == STALE {
            self.resync(img);
            if pos < self.at.next {
                self.seen = pos;
                return false;
            }
        }
        let mut hit = false;
        while let Some(&p) = img.pulses.get(self.at.index as usize) {
            if p > pos {
                break;
            }
            hit = true;
            self.at.index += 1;
        }
        self.at.next = img
            .pulses
            .get(self.at.index as usize)
            .copied()
            .unwrap_or(u64::MAX);
        self.seen = pos;
        hit
    }

    /// Whether the last pulse at or before `pos` is still holding the latch's set side.
    ///
    /// Only meaningful straight after [`advance`](Self::advance) to `pos`, which leaves the
    /// cursor on the first pulse after it.
    fn holding(&self, pos: u64, img: Option<&TapeImage>) -> bool {
        let Some(img) = img else {
            return false;
        };
        let last = (self.at.index as usize).checked_sub(1);
        last.and_then(|i| img.pulses.get(i))
            .is_some_and(|&p| p <= pos && pos < p + PULSE_HOLD)
    }

    /// Rebuild the cursor from `seen`, after a snapshot restore or a seek.
    fn resync(&mut self, img: &TapeImage) {
        self.at.index = img.pulses.partition_point(|&p| p <= self.seen) as u32;
        self.at.next = img
            .pulses
            .get(self.at.index as usize)
            .copied()
            .unwrap_or(u64::MAX);
    }

    /// Re-anchor so `pos` is live as of `cycle`, without moving the tape.
    #[inline]
    fn reanchor(&mut self, cycle: u64) {
        self.pos = self.live_pos(cycle);
        self.anchor = cycle;
        self.seen = self.pos;
        self.at.next = STALE;
    }

    pub fn position(&self, cycle: u64) -> u64 {
        self.live_pos(cycle)
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn tape_id(&self) -> u64 {
        self.tape_id
    }

    pub fn has_tape(&self) -> bool {
        self.tape_id != 0
    }
}

/// The cassette subsystem: two decks, the shared input latch, and the output log.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Cassette {
    pub decks: [Deck; 2],
    /// Port `FF` bit 7. Set by a pulse from the selected deck, cleared by any `OUT`
    /// to port `FF`. This is the entire input model.
    latch: bool,
    /// `37E4` bit 0. A machine with no Expansion Interface has no such latch and
    /// therefore exactly one deck, which falls out of the early return in
    /// `Hardware::ei_write`.
    unit: u8,
    /// Port `FF` bit 2, the motor relay — shared by both decks, routed by `unit`.
    motor: bool,

    /// Side channel, not state: skipped by serde, cloned empty, equal to everything.
    #[serde(skip)]
    pub out: OutLog,
    /// Bulk immutable data, reinstalled by [`Cassette::attach`] exactly the way the
    /// ROM image is reinstalled after a snapshot load.
    #[serde(skip)]
    images: [Option<Arc<TapeImage>>; 2],
}

impl Cassette {
    #[inline]
    fn selected(&self) -> usize {
        (self.unit & 1) as usize
    }

    /// Sample port `FF` bit 7: advance the selected deck and report the latch.
    #[inline]
    pub fn sample(&mut self, cycle: u64) -> bool {
        let i = self.selected();
        let img = self.images[i].as_deref();
        if self.decks[i].advance(cycle, img) {
            self.latch = true;
        }
        self.latch
    }

    /// Any `OUT` to port `FF` clears the latch, whether or not the value changed.
    ///
    /// The deck is advanced first so the elapsed interval is accounted for; a pulse
    /// inside it was set and is now cleared, which is what the hardware does, unless it
    /// is still on the wire and holding the set side ([`PULSE_HOLD`]).
    #[inline]
    pub fn clear_latch(&mut self, cycle: u64) {
        let i = self.selected();
        let img = self.images[i].as_deref();
        let deck = &mut self.decks[i];
        deck.advance(cycle, img);
        let pos = deck.live_pos(cycle);
        self.latch = deck.holding(pos, img);
    }

    /// Record a change to the DAC. Callers must only invoke this on a genuine change
    /// to bits 1:0 — the log is the recording, and logging the ROM's
    /// rewrite-unchanged would inflate a tape file threefold.
    #[inline]
    pub fn set_level(&mut self, cycle: u64, level: u8) {
        self.out.push(CasEvent::Level {
            cycle,
            level: level & 3,
        });
    }

    pub fn set_motor(&mut self, cycle: u64, on: bool) {
        if self.motor == on {
            return;
        }
        // Fold in any pulse up to now before the tape stops or starts moving.
        self.sample(cycle);
        self.motor = on;
        self.sync_decks(cycle);
        self.out.push(CasEvent::Motor { cycle, on });
    }

    pub fn set_unit(&mut self, cycle: u64, unit: u8) {
        let unit = unit & 1;
        if self.unit == unit {
            return;
        }
        self.sample(cycle);
        self.unit = unit;
        self.sync_decks(cycle);
        self.out.push(CasEvent::Unit { cycle, unit });
    }

    /// Re-anchor both decks so exactly the selected one runs while the relay is
    /// closed. Re-anchoring the *idle* deck matters as much as the running one: skip
    /// it and the first sample after a unit switch scans a huge stale interval and
    /// spuriously sets the latch.
    fn sync_decks(&mut self, cycle: u64) {
        let sel = self.selected();
        for (i, d) in self.decks.iter_mut().enumerate() {
            d.reanchor(cycle);
            d.running = self.motor && i == sel;
        }
    }

    pub fn motor_on(&self) -> bool {
        self.motor
    }

    pub fn unit(&self) -> u8 {
        self.unit
    }

    pub fn latched(&self) -> bool {
        self.latch
    }

    /// Load a tape into a deck, positioned at the start.
    pub fn insert(&mut self, cycle: u64, deck: usize, tape: Arc<TapeImage>) {
        if deck >= self.decks.len() {
            return;
        }
        self.decks[deck].tape_id = tape.id();
        self.images[deck] = Some(tape);
        self.rewind(cycle, deck);
    }

    pub fn eject(&mut self, cycle: u64, deck: usize) {
        if deck >= self.decks.len() {
            return;
        }
        self.images[deck] = None;
        self.decks[deck].tape_id = 0;
        self.rewind(cycle, deck);
    }

    pub fn rewind(&mut self, cycle: u64, deck: usize) {
        self.seek(cycle, deck, 0);
    }

    pub fn seek(&mut self, cycle: u64, deck: usize, pos: u64) {
        if let Some(d) = self.decks.get_mut(deck) {
            d.pos = pos;
            d.anchor = cycle;
            d.seen = pos;
            d.at.next = STALE;
        }
    }

    pub fn tape(&self, deck: usize) -> Option<&Arc<TapeImage>> {
        self.images.get(deck).and_then(|t| t.as_ref())
    }

    /// Reinstall tape images after a snapshot restore, which does not carry them.
    ///
    /// A deck whose recorded `tape_id` no longer matches what is loaded is rewound
    /// and marked empty rather than left at a position that means nothing.
    pub fn attach(&mut self, images: &[Option<Arc<TapeImage>>; 2]) {
        for (i, img) in images.iter().enumerate() {
            match img {
                Some(t) if t.id() == self.decks[i].tape_id => {
                    self.images[i] = Some(t.clone());
                }
                _ => {
                    self.images[i] = img.clone();
                    self.decks[i].tape_id = img.as_ref().map_or(0, |t| t.id());
                    self.decks[i].pos = 0;
                    self.decks[i].seen = 0;
                }
            }
            self.decks[i].at.next = STALE;
        }
    }

    /// Power-on: the relay opens and the latch clears. Tapes stay in their decks, as
    /// they would on a real machine, but stop moving.
    pub fn reset(&mut self, cycle: u64) {
        self.latch = false;
        self.motor = false;
        // `unit` stays: it follows the Expansion Interface's `37E4` latch, which `/SYSRES`
        // does not reach, and setting it back to 0 left the deck disagreeing with the latch.
        self.sync_decks(cycle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    /// Pulses every 1000 cycles starting at 1000.
    fn tape() -> Arc<TapeImage> {
        Arc::new(TapeImage::from_pulses((1..=10).map(|i| i * 1000).collect()))
    }

    fn running() -> Cassette {
        let mut c = Cassette::default();
        c.insert(0, 0, tape());
        c.set_motor(0, true);
        c
    }

    /// The single most important behaviour in the subsystem. `021E` rewrites port FF
    /// with the value it already holds; if that does not clear the latch, the ROM's
    /// sync search spins forever and it looks exactly like a timing bug.
    #[test]
    fn an_out_with_an_unchanged_value_still_clears_the_latch() {
        let mut c = running();
        assert!(c.sample(1_000), "the pulse at 1000 should set the latch");
        // Once the pulse has gone by: see `a_clear_while_the_pulse_is_on_the_wire_does_not_stick`.
        c.clear_latch(1_300); // no set_level call: the value did not change
        assert!(!c.sample(1_310));
    }

    /// The pulse holds the latch's set input for as long as it is on the wire, so a clear
    /// sent before it has gone by does not stick. That is why the ROM's bit reader waits out
    /// the pulse before its first clear.
    ///
    /// Modelled as an instant, a pulse could be cleared the moment after it arrived. Level
    /// II v1.0 to v1.2 look for the sync byte before working out CLOAD's argument, and
    /// reach the first byte after it a few T-states behind a real machine's margin: they
    /// could not read even a tape they had just written.
    #[test]
    fn a_clear_while_the_pulse_is_on_the_wire_does_not_stick() {
        let mut c = running();
        assert!(c.sample(1_000));
        c.clear_latch(1_100);
        assert!(
            c.sample(1_110),
            "the pulse at 1000 is still on the wire at 1100"
        );
        c.clear_latch(1_000 + PULSE_HOLD);
        assert!(!c.sample(1_000 + PULSE_HOLD + 10), "the pulse had gone by");
    }

    #[test]
    fn the_latch_holds_until_cleared() {
        let mut c = running();
        assert!(c.sample(1_000));
        // It is a latch, not a level: repeated reads keep returning set.
        assert!(c.sample(1_100));
        assert!(c.sample(1_900));
        c.clear_latch(1_950);
        assert!(!c.sample(1_960));
    }

    #[test]
    fn a_pulse_is_seen_however_late_it_is_sampled() {
        let mut c = running();
        // Nothing touches the port for well past the pulse; the lazy scan must still
        // find it rather than only noticing pulses that fall on an access.
        assert!(c.sample(50_000));
    }

    #[test]
    fn the_tape_stops_when_the_motor_does() {
        let mut c = running();
        c.clear_latch(100);
        c.set_motor(500, false);
        // 60_000 cycles pass, spanning every pulse on the tape, but the capstan is
        // stopped so none of them reach the head.
        assert!(!c.sample(60_000));
        c.set_motor(60_000, true);
        assert!(
            !c.sample(60_400),
            "position resumes from 500, not from 60_000"
        );
        assert!(c.sample(60_600), "the pulse at tape position 1000 arrives");
    }

    #[test]
    fn unit_select_routes_the_signal_and_freezes_the_other_deck() {
        let mut c = Cassette::default();
        c.insert(0, 0, tape());
        c.insert(0, 1, Arc::new(TapeImage::from_pulses(vec![9_999])));
        c.set_motor(0, true);

        c.set_unit(500, 1);
        c.clear_latch(500);
        // Deck 0's pulses no longer reach the latch, and deck 1 has none until 9999.
        assert!(!c.sample(5_000));
        // Deck 1 started moving at 500, so its pulse at 9999 lands at cycle 10_499.
        assert!(c.sample(10_499));

        c.set_unit(11_000, 0);
        c.clear_latch(11_000);
        // Deck 0 froze at position 500 and resumes there, so its pulse at tape
        // position 1000 arrives 500 cycles later. Without re-anchoring the idle deck
        // this read would rescan ten thousand cycles and fire spuriously.
        assert!(!c.sample(11_400));
        assert!(c.sample(11_600));
    }

    #[test]
    fn an_empty_deck_never_latches() {
        let mut c = Cassette::default();
        c.set_motor(0, true);
        assert!(!c.sample(100_000));
    }

    #[test]
    fn the_out_log_records_only_what_it_should() {
        let mut c = running();
        c.set_level(10, 1);
        c.set_level(20, 2);
        c.clear_latch(30); // an unchanged rewrite: must not appear in the log
        c.set_level(40, 0);
        let (evs, dropped) = c.out.take();
        assert_eq!(dropped, 0);
        let levels: Vec<_> = evs
            .iter()
            .filter_map(|e| match e {
                CasEvent::Level { level, .. } => Some(*level),
                _ => None,
            })
            .collect();
        assert_eq!(levels, vec![1, 2, 0]);
    }

    /// A deck read back from a snapshot equals the deck it was saved from. Its pulse cursor is
    /// an accelerator the snapshot leaves out, and it compared, so a cassette that had played
    /// any of a tape never equalled its own reloaded self.
    #[test]
    fn a_deck_read_back_equals_the_deck_that_was_saved() {
        let mut c = running();
        c.clear_latch(0);
        assert!(c.sample(3_500), "pulses at 1000..3000 have gone by");
        let bytes = postcard::to_allocvec(&c).expect("encode");
        let mut back: Cassette = postcard::from_bytes(&bytes).expect("decode");
        back.attach(&[Some(tape()), None]);
        assert_eq!(back, c);
    }

    #[test]
    fn a_restored_deck_finds_its_place_again() {
        let mut c = running();
        c.clear_latch(0);
        assert!(c.sample(3_500), "pulses at 1000..3000 have gone by");
        c.clear_latch(3_500);

        // Simulate a snapshot round trip: serde drops the images and the cursor.
        let mut restored = c.clone();
        restored.images = [None, None];
        restored.attach(&[Some(tape()), None]);

        assert!(!restored.sample(3_900), "no pulse between 3500 and 3900");
        assert!(restored.sample(4_000), "the pulse at 4000 is next");
    }

    #[test]
    fn swapping_the_tape_under_a_restored_deck_rewinds_it() {
        let mut c = running();
        c.sample(5_000);
        let mut restored = c.clone();
        restored.images = [None, None];
        // A different tape than the one the deck was positioned on.
        let other = Arc::new(TapeImage::from_pulses(vec![100_000]));
        restored.attach(&[Some(other.clone()), None]);
        assert_eq!(restored.decks[0].position(0), 0, "rewound, not left adrift");
        assert_eq!(restored.decks[0].tape_id(), other.id());
    }
}
