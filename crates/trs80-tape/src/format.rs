//! Which of the three tape containers a file is, and the one way into and out of each.
//!
//! `trs80-disk` has had this since it had three formats: one `Format` with its names and
//! extensions, one dispatch, one error. The tape side had three free functions with three
//! signatures, and the host and the CLI each kept their own enum, their own extension table and
//! their own copy of the lead-in, dispatching over the same three arms.

use crate::pulse::{Geometry, Pulses, Report};
use crate::{cas, cpt, file, wav, TapeError};
use alloc::vec::Vec;

/// Silence before the first pulse of a tape made from a `.cas` or a `.cpt`, in T-states. A
/// real deck takes a moment to reach speed, and a tape that starts exactly on its first pulse is
/// an arrangement no real machine ever sees. A `.wav` carries its own.
pub const LEAD_IN: u64 = 200_000;

/// A tape container.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    /// The byte stream itself, bits and all, with its leader.
    Cas,
    /// The DAC codes the machine wrote, with their timing.
    Cpt,
    /// A recording.
    Wav,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Cas, Format::Cpt, Format::Wav];

    /// As people write it: `CAS`.
    pub const fn name(self) -> &'static str {
        match self {
            Format::Cas => "CAS",
            Format::Cpt => "CPT",
            Format::Wav => "WAV",
        }
    }

    /// The file extension, without the dot.
    pub const fn extension(self) -> &'static str {
        match self {
            Format::Cas => "cas",
            Format::Cpt => "cpt",
            Format::Wav => "wav",
        }
    }

    /// The container a file extension names, without regard to case, or `None` for one that
    /// is not a tape's.
    pub fn from_extension(ext: &str) -> Option<Format> {
        Format::ALL
            .into_iter()
            .find(|f| f.extension().eq_ignore_ascii_case(ext))
    }

    /// The pulses a file in this container holds.
    ///
    /// Only a `.cas` needs `g`: it holds bytes, and the speed is what turns them into pulses.
    /// `lead_in` is the silence put before a `.cas` or a `.cpt`; a `.wav` is played as it was
    /// recorded.
    pub fn to_pulses(self, bytes: &[u8], g: Geometry, lead_in: u64) -> Result<Pulses, TapeError> {
        Ok(match self {
            Format::Cas => cas::cas_to_pulses(bytes, g, lead_in),
            Format::Cpt => cpt::cpt_to_pulses(bytes, lead_in)?,
            Format::Wav => wav::wav_to_pulses(bytes)?,
        })
    }

    /// A file in this container holding `p`.
    ///
    /// A `.cas` gets its leader back: decoding begins at the sync byte, the only place byte
    /// alignment is knowable, and a `.cas` without one is a file no deck can lock onto.
    /// A tape too long for a `.wav` is refused rather than allocated.
    pub fn from_pulses(self, p: &Pulses, g: Geometry) -> Result<Vec<u8>, TapeError> {
        Ok(match self {
            Format::Cas => file::with_leader(&cas::pulses_to_cas(p, g).0),
            Format::Cpt => cpt::pulses_to_cpt(p, g),
            Format::Wav => wav::pulses_to_wav(p, g)?,
        })
    }

    /// A file in this container holding the tape byte stream `cas`, at `g`'s speed, after
    /// [`LEAD_IN`] of silence. A `.cas` is the stream itself.
    pub fn encode(self, cas: &[u8], g: Geometry) -> Result<Vec<u8>, TapeError> {
        match self {
            Format::Cas => Ok(cas.to_vec()),
            other => other.from_pulses(&cas::cas_to_pulses(cas, g, LEAD_IN), g),
        }
    }

    /// The tape byte stream a file in this container holds, with its leader, and for a
    /// container of pulses what decoding them found.
    pub fn decode(self, bytes: &[u8], g: Geometry) -> Result<Decoded, TapeError> {
        if self == Format::Cas {
            return Ok(Decoded {
                bytes: bytes.to_vec(),
                report: None,
            });
        }
        let pulses = self.to_pulses(bytes, g, 0)?;
        let (stream, report) = cas::pulses_to_cas(&pulses, g);
        Ok(Decoded {
            bytes: file::with_leader(&stream),
            report: Some(report),
        })
    }
}

/// What [`Format::decode`] found.
#[derive(Clone, Debug)]
pub struct Decoded {
    /// The tape byte stream, with its leader: what a `.cas` holds.
    pub bytes: Vec<u8>,
    /// What decoding the pulses found, for a `.cpt` or a `.wav`: the pulse count, the speed,
    /// the dropouts that usually explain a tape that half-loads.
    pub report: Option<Report>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::system_tape;
    use alloc::vec;

    /// Every container is found by its extension, in any case, and nothing else is a tape.
    #[test]
    fn a_tape_container_is_found_by_its_extension() {
        for f in Format::ALL {
            assert_eq!(Format::from_extension(f.extension()), Some(f));
            assert_eq!(
                Format::from_extension(&f.extension().to_ascii_uppercase()),
                Some(f)
            );
        }
        assert_eq!(Format::from_extension("Cpt"), Some(Format::Cpt));
        for not in ["dsk", "cmd", "bin", "", "cass"] {
            assert_eq!(Format::from_extension(not), None, "{not}");
        }
    }

    /// A tape written into each container reads back as the same byte stream, at both speeds:
    /// what the host and the CLI each did with their own copies of these three arms.
    #[test]
    fn every_container_gives_back_the_stream_it_was_given() {
        let stream = system_tape(b"HELLO", &[(0x7D00, vec![0x3E, 0x2A, 0xC9])], 0x7D00);
        for g in [Geometry::BAUD_500, Geometry::BAUD_250] {
            for f in Format::ALL {
                let file = f.encode(&stream, g).expect("encodes");
                let back = f.decode(&file, g).expect("decodes");
                assert_eq!(back.bytes, stream, "{} at {} baud", f.name(), g.baud());
                assert_eq!(back.report.is_some(), f != Format::Cas, "{}", f.name());
            }
        }
    }

    /// A file of pulses that is cut short is refused with a reason, a `.wav` as well as a
    /// `.cpt`: the two used to answer with different error types.
    #[test]
    fn a_truncated_container_is_refused_with_one_error_type() {
        let stream = system_tape(b"HELLO", &[(0x7D00, vec![0xC9])], 0x7D00);
        let cpt = Format::Cpt.encode(&stream, Geometry::BAUD_500).unwrap();
        let wav = Format::Wav.encode(&stream, Geometry::BAUD_500).unwrap();
        let refused: [(Format, &[u8]); 2] = [
            (Format::Cpt, &cpt[..cpt.len() - 1]),
            (Format::Wav, &wav[..12]),
        ];
        for (f, short) in refused {
            let e: TapeError = f.decode(short, Geometry::BAUD_500).expect_err(f.name());
            assert!(!alloc::format!("{e}").is_empty());
        }
    }
}
