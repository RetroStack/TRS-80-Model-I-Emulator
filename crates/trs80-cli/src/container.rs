//! Choosing and writing a tape container.
//!
//! Three subcommands need the same decision — which of `.cas`, `.wav` and `.cpt` a
//! path means, and how to get a byte stream into it — so it lives here rather than
//! three times over.

use anyhow::{bail, Result};
use std::path::{Path, PathBuf};
use trs80_tape::pulse::Geometry;
use trs80_tape::Format;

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

    /// The tape containers by `trs80-tape`'s table, the flat images by this one.
    ///
    /// Anything else is refused, naming what is known. It was read as a tape, so `tape info
    /// notes.txt` decoded a text file as one, and `-o prog` wrote a tape nobody asked for.
    pub fn of_path(path: &Path) -> Result<Container> {
        let ext = path.extension().and_then(|e| e.to_str());
        if let Some(tape) = ext.and_then(Format::from_extension) {
            return Ok(Container::of_tape(tape));
        }
        match trs80_host::media::extension(path).as_str() {
            "cmd" => Ok(Container::Cmd),
            "bin" | "rom" | "obj" => Ok(Container::Bin),
            _ => anyhow::bail!(
                "{}: the name does not say what it holds; use .cas, .cpt or .wav for a tape, \
                 .cmd for a /CMD program, or .bin, .rom or .obj for a flat image",
                path.display()
            ),
        }
    }

    /// A tape container, as one of these.
    pub fn of_tape(f: Format) -> Container {
        match f {
            Format::Cas => Container::Cas,
            Format::Cpt => Container::Cpt,
            Format::Wav => Container::Wav,
        }
    }

    /// The tape container this is, or `None` for a flat image.
    pub fn tape(self) -> Option<Format> {
        match self {
            Container::Cas => Some(Format::Cas),
            Container::Cpt => Some(Format::Cpt),
            Container::Wav => Some(Format::Wav),
            Container::Bin | Container::Cmd => None,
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
        self.tape().is_some()
    }
}

/// Put a finished tape byte stream into the container the caller asked for.
///
/// `.cas` *is* the byte stream — that is the whole of the format — so the other two
/// are reached by rendering it as pulses first, through the one encoder every source
/// in the workspace goes through.
pub fn write_tape(bytes: &[u8], to: Container, g: Geometry) -> Result<Vec<u8>> {
    match to.tape() {
        Some(f) => Ok(f.encode(bytes, g)?),
        None => bail!("{} is not a tape container", to.name()),
    }
}

/// Read any tape container back to its byte stream, with its leader, and what decoding found.
pub fn read_tape(bytes: &[u8], from: Container, g: Geometry) -> Result<trs80_tape::Decoded> {
    match from.tape() {
        Some(f) => Ok(f.decode(bytes, g)?),
        None => bail!("{} is not a tape container", from.name()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three places in this workspace map a file extension onto a format, and they
    /// answer three different questions: which agent `kind` loads a file
    /// (`session.rs::load_file`), which container is written out (here), and which tape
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
            let here = Container::of_path(&path).unwrap();
            let there = trs80_host::tape_format_of(&path);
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
            Container::of_path(std::path::Path::new("A.WAV")).unwrap(),
            Container::Wav
        );
        assert_eq!(
            Container::of_path(std::path::Path::new("A.Cpt")).unwrap(),
            Container::Cpt
        );
        // And one it does not know is refused, naming the ones it does: it was read as a
        // tape, so `tape info notes.txt` decoded a text file as one.
        for name in ["notes.txt", "A.unknown", "no-extension"] {
            let e = Container::of_path(std::path::Path::new(name))
                .unwrap_err()
                .to_string();
            assert!(
                e.contains(name) && e.contains(".cas") && e.contains(".cmd"),
                "{e}"
            );
        }
    }
}

pub fn geometry(baud: u32) -> Result<Geometry> {
    Ok(match baud {
        500 => Geometry::BAUD_500,
        250 => Geometry::BAUD_250,
        other => bail!("baud must be 500 or 250, got {other}"),
    })
}

/// The speed for a tape framed as Level II frames one, a BASIC or a SYSTEM tape: 500 baud
/// only. At 250, Level I's speed, such a tape loads on neither machine: Level II reads 500,
/// and Level I's `CLOAD` takes a frame of its own, with no `D3` markers and no records. Both
/// writers used to write it without a word.
pub fn level_two_geometry(baud: u32) -> Result<Geometry> {
    if baud == 250 {
        bail!(
            "--baud 250 is Level I's speed, and this writes a Level II tape, which loads at \
             500 baud only (Level I's CLOAD reads a different format); leave out --baud"
        );
    }
    geometry(baud)
}

/// Write to a file, or to stdout for `-`.
pub fn emit(path: &std::path::Path, bytes: &[u8], status: Status) -> Result<()> {
    if path.as_os_str() == "-" {
        std::io::Write::write_all(&mut std::io::stdout().lock(), bytes)?;
    } else {
        crate::write_file(path, bytes)?;
        status.say(format_args!("  wrote {}", path.display()));
    }
    Ok(())
}

/// Where a subcommand's status lines go.
///
/// Stdout, unless an output named `-` is sending data down it: then stderr, so the data
/// comes out clean. `basic tokenize p.bas -o - > p.bin` wrote a file that began with the
/// summary line, and `asm x.asm --symbols -` printed the summary above the table.
#[derive(Clone, Copy)]
pub struct Status {
    to_stderr: bool,
}

impl Status {
    /// For a command writing to `outputs`.
    pub fn around<'a>(outputs: impl IntoIterator<Item = &'a PathBuf>) -> Status {
        Status {
            to_stderr: outputs.into_iter().any(|p| p.as_os_str() == "-"),
        }
    }

    pub fn say(self, line: impl std::fmt::Display) {
        if self.to_stderr {
            eprintln!("{line}");
        } else {
            println!("{line}");
        }
    }
}
