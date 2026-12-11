//! A lock-free ring between the machine thread and the platform's audio callback.
//!
//! The Model I has no sound chip. What it has is a two-bit DAC on the cassette port,
//! and every game with sound drives it directly — so "audio" here is the cassette
//! output, reconstructed into PCM by [`trs80_host::AudioBridge`] and handed to whatever
//! the platform gives us: an `AudioTrack` on Android, and on iOS an `AVAudioSourceNode`
//! render block, which runs on a real-time thread of Core Audio's own.
//!
//! # Why a ring and not a channel
//!
//! [`trs80_host::AudioSink::push`] is called from the machine thread inside a slice, and
//! its contract is that it must not block and must not allocate. Both platforms call
//! their side from a real-time audio thread with the same contract in the other
//! direction, and Core Audio enforces it harder than most: a lock taken in its render
//! block is a priority inversion against a thread the scheduler has promised the CPU to,
//! and the symptom is a dropout rather than a delay. A mutex satisfies neither end — the
//! machine thread would occasionally wait on the audio callback, which is a glitch in the
//! sound *and* a stutter in the emulation.
//!
//! So: a single-producer single-consumer ring of `f32`, two atomic indices, no
//! allocation after construction and no lock on either side. Exactly one thread writes
//! and exactly one reads, which is what makes the two `Relaxed` loads of one's own index
//! sound — each side is the only writer of the index it loads that way.
//!
//! # What happens when it overruns
//!
//! It drops, and counts. An emulator running faster than real time produces samples
//! faster than a 44.1 kHz device can take them, and the honest options are to drop or to
//! block the machine. Dropping is right: the bridge has a drift servo that reads
//! [`RingSink::free`] and resamples to match, so a steady overrun corrects itself within
//! a fraction of a second, and the counter is there to say whether it ever did not.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use trs80_host::AudioSink;

/// Frames the ring holds. At 44.1 kHz this is a little under 190 ms — deep enough that
/// a scheduler hiccup on either side does not break the sound, shallow enough that
/// pausing the machine does not leave a noticeable tail playing.
pub const RING_FRAMES: usize = 8192;

/// The phones' sound, in samples a second: what the ring is filled at and what both apps play
/// it at, with no resampling between. A rate that differed would shift every note's pitch with
/// nothing said; the apps' contract tests hold their copies to this.
pub const SAMPLE_RATE: u32 = 44_100;

/// The shared half: the buffer and its two indices.
///
/// `write` is only ever advanced by the machine thread and `read` only by the audio
/// thread, which is what makes this sound without a lock. A flush, from the app's thread,
/// asks the audio thread to skip ahead rather than moving `read` itself.
pub struct Ring {
    /// `UnsafeCell` would be the textbook choice; a boxed slice of `AtomicU32` holding
    /// bit patterns keeps the whole thing in safe Rust for the price of one `to_bits`
    /// per sample, which is free at these rates and means there is no `unsafe` block in
    /// this file for anyone to have to re-check.
    buf: Box<[std::sync::atomic::AtomicU32]>,
    write: AtomicUsize,
    read: AtomicUsize,
    /// Where a flush asked the reader to skip to, the write index when it was asked, and
    /// whether one is waiting. `flush` stored `read` itself, where a pull under way could
    /// store its own over it: the stale tail played on, and a push between the two filled
    /// the ring past what it holds.
    flush_to: AtomicUsize,
    flush_asked: AtomicBool,
    /// Frames the producer had to throw away. Never reset: the debug readout says how many, and
    /// a count that climbs at 1x means the sound is not being fed fast enough.
    dropped: AtomicU64,
    rate: u32,
}

impl Ring {
    pub fn new(rate: u32) -> Arc<Ring> {
        Arc::new(Ring {
            buf: (0..RING_FRAMES)
                .map(|_| std::sync::atomic::AtomicU32::new(0))
                .collect(),
            write: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
            flush_to: AtomicUsize::new(0),
            flush_asked: AtomicBool::new(false),
            dropped: AtomicU64::new(0),
            rate,
        })
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Where playing starts: the read index, or where a flush waiting for the reader will
    /// move it, which is what is left to play.
    fn start(&self) -> usize {
        let read = self.read.load(Ordering::Acquire);
        if self.flush_asked.load(Ordering::Acquire) {
            let to = self.flush_to.load(Ordering::Acquire);
            if to.wrapping_sub(read) <= RING_FRAMES {
                return to;
            }
        }
        read
    }

    fn queued(&self) -> usize {
        self.write
            .load(Ordering::Acquire)
            .wrapping_sub(self.start())
    }

    fn free(&self) -> usize {
        // One slot is always held back, so a full ring is distinguishable from an empty
        // one without a third index. Counted from `read`, not from a flush the reader has
        // yet to take up: until it has, a pull under way may still be reading those slots.
        let held = self
            .write
            .load(Ordering::Acquire)
            .wrapping_sub(self.read.load(Ordering::Acquire));
        RING_FRAMES - 1 - held.min(RING_FRAMES - 1)
    }

    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Take up to `out.len()` frames. Returns how many were written; the rest of `out`
    /// is left alone, and the caller fills it with silence.
    ///
    /// The consumer side. Safe to call from a real-time audio callback: no lock, no
    /// allocation, no syscall.
    pub fn pull(&self, out: &mut [f32]) -> usize {
        let mut read = self.read.load(Ordering::Relaxed);
        if self.flush_asked.swap(false, Ordering::Acquire) {
            let to = self.flush_to.load(Ordering::Relaxed);
            // Forward only: a pull that ran past the place already played what it skips.
            if to.wrapping_sub(read) <= RING_FRAMES {
                read = to;
            }
        }
        let have = self
            .write
            .load(Ordering::Acquire)
            .wrapping_sub(read)
            .min(out.len());
        for (i, slot) in out.iter_mut().take(have).enumerate() {
            let at = read.wrapping_add(i) % RING_FRAMES;
            *slot = f32::from_bits(self.buf[at].load(Ordering::Relaxed));
        }
        self.read.store(read.wrapping_add(have), Ordering::Release);
        have
    }

    /// Throw away everything queued — for a pause, or a reset.
    ///
    /// Called from the app's thread rather than from either end of the ring, which is why
    /// it asks the consumer to skip forward, past samples already written, rather than
    /// moving an index itself: rewinding the producer would race with a push in flight,
    /// and moving `read` raced with a pull storing its own. The next pull takes it up.
    pub fn flush(&self) {
        self.flush_to
            .store(self.write.load(Ordering::Acquire), Ordering::Relaxed);
        self.flush_asked.store(true, Ordering::Release);
    }
}

/// The producer end, handed to the host as an [`AudioSink`].
pub struct RingSink(pub Arc<Ring>);

impl AudioSink for RingSink {
    fn sample_rate(&self) -> u32 {
        self.0.rate()
    }

    fn queued(&self) -> usize {
        self.0.queued()
    }

    fn free(&self) -> usize {
        self.0.free()
    }

    fn push(&mut self, frames: &[f32]) {
        let ring = &*self.0;
        let write = ring.write.load(Ordering::Relaxed);
        let room = ring.free();
        let take = frames.len().min(room);
        for (i, f) in frames.iter().take(take).enumerate() {
            let at = write.wrapping_add(i) % RING_FRAMES;
            ring.buf[at].store(f.to_bits(), Ordering::Relaxed);
        }
        ring.write
            .store(write.wrapping_add(take), Ordering::Release);
        if take < frames.len() {
            ring.dropped
                .fetch_add((frames.len() - take) as u64, Ordering::Relaxed);
        }
    }
}

/// The audio thread's own handle on the machine's sound: one ring for the machine's whole life,
/// and whether sound is on.
///
/// The audio thread pulled through the machine itself, and the app's thread replaces the
/// machine whole on a rebuild (Apply, a preset, a store switch) and dropped the old ring: two
/// threads on one `&mut`, with a use-after-free in the gap. The port is shared instead. The app
/// takes one when sound starts and pulls only from it; a rebuild hands the same port to the new
/// machine; and it lives until the last holder lets it go, machine or app.
pub struct AudioPort {
    ring: Arc<Ring>,
    on: AtomicBool,
}

impl AudioPort {
    pub fn new(rate: u32) -> Arc<AudioPort> {
        Arc::new(AudioPort {
            ring: Ring::new(rate),
            on: AtomicBool::new(false),
        })
    }

    /// Fill a callback's buffer, as [`Ring::pull`], and silence the rest: all of it while sound
    /// is off. Returns how many frames were real.
    ///
    /// Silence rather than the last frames repeated: an underrun is a gap, and a consumer that
    /// looped its buffer would play a burst of whatever the game last produced, at full volume,
    /// every time the machine was paused.
    pub fn pull(&self, out: &mut [f32]) -> usize {
        let n = if self.on.load(Ordering::Acquire) {
            self.ring.pull(out)
        } else {
            0
        };
        out[n..].fill(0.0);
        n
    }

    pub fn on(&self) -> bool {
        self.on.load(Ordering::Acquire)
    }

    pub(crate) fn set_on(&self, on: bool) {
        self.on.store(on, Ordering::Release);
    }

    pub(crate) fn ring(&self) -> &Arc<Ring> {
        &self.ring
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_goes_in_comes_out_in_order() {
        let ring = Ring::new(44_100);
        let mut sink = RingSink(Arc::clone(&ring));
        sink.push(&[0.25, -0.5, 1.0]);
        assert_eq!(sink.queued(), 3);

        let mut out = [0.0f32; 4];
        assert_eq!(ring.pull(&mut out), 3, "only what was pushed");
        assert_eq!(&out[..3], &[0.25, -0.5, 1.0]);
        assert_eq!(
            out[3], 0.0,
            "the tail must be left for the caller to silence"
        );
        assert_eq!(sink.queued(), 0);
    }

    /// An empty ring reports nothing rather than repeating the last frames.
    ///
    /// The failure it guards is a loud one: a consumer that trusted a stale count would
    /// play whatever was left in the buffer, which is a burst of the last thing the game
    /// played, at full volume, every time the machine is paused.
    #[test]
    fn an_empty_ring_hands_back_nothing() {
        let ring = Ring::new(44_100);
        let mut out = [7.0f32; 8];
        assert_eq!(ring.pull(&mut out), 0);
        assert_eq!(out, [7.0; 8], "pull must not touch what it did not fill");
    }

    /// A producer running faster than the consumer drops rather than blocking or
    /// overwriting unread frames.
    ///
    /// This is the normal case at any speed above 1x, not an error path: the bridge's
    /// drift servo reads `free()` and resamples to match. What must not happen is a
    /// wrapped write silently corrupting frames the audio thread has not read yet, which
    /// is audible as a click on every wrap.
    #[test]
    fn an_overrun_drops_the_new_frames_and_counts_them() {
        let ring = Ring::new(44_100);
        let mut sink = RingSink(Arc::clone(&ring));
        let batch = vec![1.0f32; RING_FRAMES];
        sink.push(&batch);
        assert_eq!(sink.queued(), RING_FRAMES - 1, "one slot is held back");
        assert_eq!(ring.dropped(), 1);
        assert_eq!(sink.free(), 0);

        sink.push(&[0.5; 100]);
        assert_eq!(ring.dropped(), 101);

        // And the frames that *were* accepted are intact — the overrun did not wrap
        // over them.
        let mut out = vec![0.0f32; RING_FRAMES];
        let got = ring.pull(&mut out);
        assert_eq!(got, RING_FRAMES - 1);
        assert!(
            out[..got].iter().all(|&f| f == 1.0),
            "a wrap corrupted the ring"
        );
    }

    /// The indices wrap past `usize::MAX` without the ring losing its place.
    ///
    /// They count frames for the life of the process, never modulo the buffer, so that
    /// `queued()` is a subtraction rather than a branch. That is only sound if the
    /// subtraction wraps too — which it does, and this pins it, because the failure
    /// would appear once after days of playing and never in a test that did not ask.
    #[test]
    fn the_indices_wrap_without_losing_the_place() {
        let ring = Ring::new(44_100);
        let near = usize::MAX - 2;
        ring.write.store(near, Ordering::Release);
        ring.read.store(near, Ordering::Release);

        let mut sink = RingSink(Arc::clone(&ring));
        sink.push(&[1.0, 2.0, 3.0, 4.0, 5.0]);
        assert_eq!(sink.queued(), 5, "the count wrapped wrong");

        let mut out = [0.0f32; 5];
        assert_eq!(ring.pull(&mut out), 5);
        assert_eq!(out, [1.0, 2.0, 3.0, 4.0, 5.0]);
    }

    /// A flush racing a pull and a push leaves the ring whole: it never holds more than it can,
    /// and a flush with nothing pushed after it leaves nothing to play. `flush` stored the read
    /// index from the app's thread, where a pull could be about to store its own over it, so
    /// the stale tail played on, and a push between the two filled the ring past what it holds.
    #[test]
    fn a_flush_racing_a_pull_and_a_push_keeps_the_ring_whole() {
        let ring = Ring::new(44_100);
        let stop = Arc::new(AtomicBool::new(false));
        let worst = Arc::new(AtomicUsize::new(0));
        let producer = {
            let (ring, stop, worst) = (Arc::clone(&ring), Arc::clone(&stop), Arc::clone(&worst));
            std::thread::spawn(move || {
                let mut sink = RingSink(ring);
                while !stop.load(Ordering::Relaxed) {
                    sink.push(&[1.0; 512]);
                    worst.fetch_max(sink.queued(), Ordering::Relaxed);
                }
            })
        };
        let consumer = {
            let (ring, stop) = (Arc::clone(&ring), Arc::clone(&stop));
            std::thread::spawn(move || {
                let mut out = vec![0.0f32; 300];
                while !stop.load(Ordering::Relaxed) {
                    ring.pull(&mut out);
                }
            })
        };
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < until {
            ring.flush();
        }
        stop.store(true, Ordering::Relaxed);
        producer.join().unwrap();
        consumer.join().unwrap();
        let worst = worst.load(Ordering::Relaxed);
        assert!(
            worst < RING_FRAMES,
            "the ring held {worst} of {RING_FRAMES}"
        );
        ring.flush();
        let mut out = vec![0.0f32; 64];
        assert_eq!(ring.pull(&mut out), 0, "a flush left frames to play");
    }

    /// Flushing drops what is queued without disturbing the producer.
    #[test]
    fn a_flush_empties_the_ring() {
        let ring = Ring::new(22_050);
        let mut sink = RingSink(Arc::clone(&ring));
        sink.push(&[1.0; 64]);
        ring.flush();
        assert_eq!(sink.queued(), 0);
        let mut out = [0.0f32; 8];
        assert_eq!(ring.pull(&mut out), 0);
        // And the ring still works afterwards.
        sink.push(&[0.5; 4]);
        assert_eq!(ring.pull(&mut out), 4);
        assert_eq!(&out[..4], &[0.5; 4]);
    }
}
