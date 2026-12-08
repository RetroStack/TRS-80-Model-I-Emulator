//! Choosing and writing a tape container.
//!
//! Three subcommands need the same decision — which of `.cas`, `.wav` and `.cpt` a
//! path means, and how to get a byte stream into it — so it lives here rather than
//! three times over.

use anyhow::{bail, Result};
use std::path::Path;
use trs80_tape::pulse::Geometry;
use trs80_tape::{cas, cpt, wav};

/// Silence before the first pulse, matching what `trs80-host` gives an inserted tape:
/// a real deck takes a moment to reach speed, and a file that starts exactly on its
/// first pulse is an arrangement no real machine ever sees.
const LEAD_IN: u64 = 200_000;

/// What a file name means. Not the same question as `trs80-host`'s `Format`, which
/// only distinguishes the three tape containers; this also covers the flat images an
/// assembler produces.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Container {
    /// A tape: bits and pulses, with a leader.
    Cas,
    Wav,
    Cpt,
    /// Raw bytes at an origin, with no framing at all.
    Bin,
    /// The disk `/CMD` container.
    Cmd,
}

impl Container {
    /// The container as people write it, for messages: `CAS`, `/CMD`.
    pub fn name(self) -> &'static str {
        match self {
            Container::Cas => "CAS",
            Container::Wav => "WAV",
            Container::Cpt => "CPT",
            Container::Bin => "BIN",
            Container::Cmd => "/CMD",
        }
    }

    pub fn of_path(path: &Path) -> Container {
        match path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref()
        {
            Some("wav") => Container::Wav,
            Some("cpt") => Container::Cpt,
            Some("cmd") => Container::Cmd,
            Some("bin" | "rom" | "obj") => Container::Bin,
            _ => Container::Cas,
        }
    }

    pub fn parse(name: &str) -> Result<Container> {
        Ok(match name.to_ascii_lowercase().as_str() {
            "cas" => Container::Cas,
            "wav" => Container::Wav,
            "cpt" => Container::Cpt,
            "bin" | "raw" => Container::Bin,
            "cmd" => Container::Cmd,
            // `raw` was accepted and never advertised.
            other => bail!("unknown format {other:?}; try cas, wav, cpt, bin, cmd or raw"),
        })
    }

    pub fn is_tape(self) -> bool {
        matches!(self, Container::Cas | Container::Wav | Container::Cpt)
    }
}

/// Put a finished tape byte stream into the container the caller asked for.
///
/// `.cas` *is* the byte stream — that is the whole of the format — so the other two
/// are reached by rendering it as pulses first, through the one encoder every source
/// in the workspace goes through.
pub fn write_tape(bytes: &[u8], to: Container, g: Geometry) -> Result<Vec<u8>> {
    Ok(match to {
        Container::Cas => bytes.to_vec(),
        Container::Wav => wav::pulses_to_wav(&cas::cas_to_pulses(bytes, g, LEAD_IN), g),
        Container::Cpt => cpt::pulses_to_cpt(&cas::cas_to_pulses(bytes, g, LEAD_IN), g),
        Container::Bin | Container::Cmd => bail!("{to:?} is not a tape container"),
    })
}

/// Read any tape container back to its byte stream.
pub fn read_tape(bytes: &[u8], from: Container, g: Geometry) -> Result<Vec<u8>> {
    let pulses = match from {
        Container::Cas => return Ok(bytes.to_vec()),
        Container::Wav => wav::wav_to_pulses(bytes)?,
        Container::Cpt => cpt::cpt_to_pulses(bytes, 0)?,
        Container::Bin | Container::Cmd => bail!("{from:?} is not a tape container"),
    };
    // Decoding begins at the sync byte, so the leader has to be put back or the
    // stream would be written out as a file no deck could lock onto.
    Ok(trs80_tape::file::with_leader(
        &cas::pulses_to_cas(&pulses, g).0,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three places in this workspace map a file extension onto a format, and they
    /// answer three different questions: which agent `kind` loads a file
    /// (`main.rs::load_file`), which container is written out (here), and which tape
    /// codec the deck uses (`trs80_host::TapeFormat`). They are not redundant — the
    /// CLI deliberately refuses to *load* a `.bin` that it will happily *write*,
    /// because a raw image carries no address to load it at — but where they overlap
    /// they must agree, or a tape written as one thing is read back as another.
    /// `.cmd` used to be in that sentence too, until `trs80_asm::out::read_cmd` gave
    /// it a reader.
    #[test]
    fn the_tape_extensions_mean_the_same_thing_everywhere() {
        use trs80_host::TapeFormat;
        for (ext, want) in [
            ("cas", TapeFormat::Cas),
            ("wav", TapeFormat::Wav),
            ("cpt", TapeFormat::Cpt),
        ] {
            let path = std::path::PathBuf::from(format!("tape.{ext}"));
            let here = Container::of_path(&path);
            let there = TapeFormat::of_path(&path);
            assert_eq!(there, want, "trs80-host maps .{ext} elsewhere");
            let equivalent = match here {
                Container::Cas => TapeFormat::Cas,
                Container::Wav => TapeFormat::Wav,
                Container::Cpt => TapeFormat::Cpt,
                other => panic!(".{ext} is {other:?} here but a tape in trs80-host"),
            };
            assert_eq!(equivalent, there, ".{ext} disagrees between the two tables");
        }
    }

    /// Case is not significant in either table, and both fall back to a tape.
    #[test]
    fn extensions_are_matched_without_regard_to_case() {
        assert_eq!(
            Container::of_path(std::path::Path::new("A.WAV")),
            Container::Wav
        );
        assert_eq!(
            Container::of_path(std::path::Path::new("A.Cpt")),
            Container::Cpt
        );
        assert_eq!(
            Container::of_path(std::path::Path::new("A.unknown")),
            Container::Cas
        );
    }
}
