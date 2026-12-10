//! TRS-80 cassette codecs: pulse timelines, containers, and tape file framing.
//!
//! # One representation, three containers
//!
//! The machine can perceive exactly one thing about a tape: the instants at which the
//! read circuit's one-shot fires. Everything a container carries — DAC codes in a
//! `.CPT`, PCM samples in a `.WAV`, packed bits in a `.CAS` — is reduced to a
//! [`Pulses`] timeline before it reaches the emulator, so there is one detector and
//! three sources rather than three subtly different decoders.
//!
//! # No file I/O, and no floating point
//!
//! `no_std` here is not a portability aspiration. Integer arithmetic throughout makes
//! the WAV decoder **bit-exactly reproducible**, so "this recording decodes to these
//! 1,247,993 pulses" is a testable assertion rather than something that drifts with
//! the host's floating-point behaviour. Callers hand in bytes; reading files is the
//! host's business.
//!
//! # Geometry
//!
//! Every constant in [`Geometry`] was *measured* by running the ROM's own write-byte
//! routine and reading off the port `FF` transitions — see
//! `trs80-core/tests/cassette.rs`, which keeps the measurement as a regression guard.
//! None of it is hand-derived from T-state tables.

#![no_std]

extern crate alloc;

#[cfg(test)]
extern crate std;

pub mod cas;
pub mod cpt;
pub mod file;
pub mod format;
pub mod pulse;
pub mod tone;
pub mod wav;

pub use cas::{cas_to_pulses, pulses_to_cas};
pub use cpt::{cpt_to_pulses, pulses_to_cpt};
pub use file::{basic_tape, level1_tape, parse_tape, system_tape, SystemRecord, TapeFile};
pub use format::{Decoded, Format, LEAD_IN};
pub use pulse::{pulses_from_levels, Bits, Geometry, Pulses, Report};
pub use tone::{describe, segment, Segment};
pub use wav::{pulses_to_wav, wav_to_pulses, WavError};

/// Why a tape stream could not be read.
///
/// The disk side of this project settled the same question first: all three of its
/// containers return `Result<_, ImageError>` and refuse a file that ends mid-structure,
/// each with a test pinning the error. The tape containers did not agree with each other
/// — `wav` returned a `Result` and `cpt` returned its steps and stopped early. A tape
/// that is silently short is the same failure a short disk image would be, and the
/// reason to have a name for it is that nothing downstream can tell otherwise.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TapeError {
    /// The stream ends in the middle of a record.
    Truncated { at: usize },
    /// A `.wav` that is not a RIFF/WAVE file at all.
    NotRiff,
    /// A `.wav` with no fmt chunk.
    NoFormatChunk,
    /// A `.wav` whose fmt chunk is shorter than the 16 bytes that describe the samples: its
    /// size.
    ShortFormatChunk(u32),
    /// A `.wav` with no data chunk.
    NoDataChunk,
    /// A `.wav` in an encoding this reader does not decode.
    Unsupported { bits: u16, format: u16 },
    /// A `.wav` that ends inside the chunk that starts at `at`.
    WavTruncated { at: usize },
    /// A `.cpt` whose timeline runs past what a count of T-states can hold.
    Overflow,
    /// A tape too long for a `.wav`, which counts its samples in 32 bits.
    TooLong { samples: u64 },
}

impl core::fmt::Display for TapeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            TapeError::Truncated { at } => {
                write!(f, "the tape ends partway through a record at byte {at}")
            }
            TapeError::NotRiff => write!(f, "not a RIFF/WAVE file"),
            TapeError::NoFormatChunk => write!(f, "the WAV file has no fmt chunk"),
            TapeError::ShortFormatChunk(n) => write!(
                f,
                "the WAV file's fmt chunk is {n} bytes, too short to describe its samples \
                 (it needs 16)"
            ),
            TapeError::NoDataChunk => write!(f, "the WAV file has no data chunk"),
            TapeError::Unsupported { bits, format } => write!(
                f,
                "the WAV file is {bits}-bit {}, which cannot be read; 8-, 16-, 24- or 32-bit \
                 PCM, 32- or 64-bit float, and 8-bit A-law or µ-law can",
                wav::format_name(*format)
            ),
            TapeError::WavTruncated { at } => {
                write!(f, "the WAV file ends partway through a chunk at byte {at}")
            }
            TapeError::Overflow => f.write_str("the tape's timing runs past what can be counted"),
            TapeError::TooLong { samples } => write!(
                f,
                "the tape would take {samples} samples, more than a .wav can hold"
            ),
        }
    }
}

impl core::error::Error for TapeError {}

/// The Model I's Z80A clock. Tape position is measured in these T-states.
pub const CPU_HZ: u64 = 1_774_080;

/// The two-bit DAC's output in millivolts, indexed by port `FF` bits 1:0.
///
/// From the machine's schematics: rest is 0.46 V rather than zero, and the excursion
/// about it is asymmetric. D1 dominates, so code 3 is the same 0 V as code 2.
pub const LEVEL_MV: [i16; 4] = [460, 850, 0, 0];

/// The byte a leader is made of.
pub const LEADER_BYTE: u8 = 0x00;
/// How many of them `0284h` writes. **255, not the 256 every document claims** —
/// the ROM's loop is `LD B,0FFh` with the `XOR A` outside it.
///
/// This is the Level II figure, and it is the default everything here writes. Level I
/// writes [`LEADER_LEN_LEVEL1`].
pub const LEADER_LEN: usize = 255;
/// How many Level I writes, at `0F4Bh`: `LD A,80h` counting down with `DEC A`.
///
/// A different loop shape from Level II's `DJNZ`, and a different answer — 128 against
/// 255. Both are read off the ROM images in `roms/`, not taken from documentation.
pub const LEADER_LEN_LEVEL1: usize = 128;
/// The sync byte that ends a leader, found by a **bit-aligned** search at `0296h`.
pub const SYNC_BYTE: u8 = 0xA5;
