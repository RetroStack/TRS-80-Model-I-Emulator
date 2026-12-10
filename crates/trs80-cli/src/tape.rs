//! `trs80 tape` — convert between containers, inspect a tape, or pull a file off one.

use crate::asm::{emit, geometry, Status};
use crate::container::{read_tape, write_tape, Container};
use anyhow::{bail, Context, Result};
use clap::{Args, Subcommand};
use std::path::{Path, PathBuf};
use trs80_tape::file::TapeFile;

#[derive(Args)]
pub struct TapeArgs {
    #[command(subcommand)]
    pub op: TapeOp,
}

#[derive(Subcommand)]
pub enum TapeOp {
    /// Rewrite a tape in another container. Format follows each extension.
    Convert(ConvertArgs),
    /// Say what is on a tape, and how healthy the signal is.
    Info(InfoArgs),
    /// Decode a tape to a BASIC source file or a raw machine-code image.
    Extract(ExtractArgs),
}

#[derive(Args)]
pub struct ConvertArgs {
    /// The tape to read. Its container follows the extension.
    pub input: PathBuf,
    /// Where to write it. Its container follows the extension too, so this is what
    /// decides the conversion.
    pub output: PathBuf,
    /// Tape speed for a tape container: 500 (Model I) or 250 (Level I).
    #[arg(long, default_value = "500")]
    pub baud: u32,
}

#[derive(Args)]
pub struct InfoArgs {
    /// The tape to inspect.
    pub input: PathBuf,
    /// Tape speed for a tape container: 500 (Model I) or 250 (Level I).
    #[arg(long, default_value = "500")]
    pub baud: u32,
}

#[derive(Args)]
pub struct ExtractArgs {
    /// The tape to pull a file off.
    pub input: PathBuf,
    /// `.bas` detokenises a BASIC program; `.bin` writes machine code at its load
    /// address. `-` is stdout.
    #[arg(short, long, value_name = "FILE")]
    pub out: PathBuf,
    /// Tape speed for a tape container: 500 (Model I) or 250 (Level I).
    #[arg(long, default_value = "500")]
    pub baud: u32,
}

pub fn tape(args: TapeArgs) -> Result<()> {
    match args.op {
        TapeOp::Convert(a) => convert(a),
        TapeOp::Info(a) => info(a),
        TapeOp::Extract(a) => extract(a),
    }
}

/// Read any container down to the byte stream a tape carries.
fn stream(path: &Path, baud: u32) -> Result<(Vec<u8>, Container)> {
    let fmt = Container::of_path(path)?;
    if !fmt.is_tape() {
        bail!("{} is not a tape container", path.display());
    }
    let most = match fmt {
        Container::Wav => trs80_host::files::WAV_MOST,
        _ => trs80_host::files::TAPE_MOST,
    };
    let raw = trs80_host::files::read_at_most(path, most)
        .with_context(|| format!("reading {}", path.display()))?;
    Ok((read_tape(&raw, fmt, geometry(baud)?)?.bytes, fmt))
}

fn convert(a: ConvertArgs) -> Result<()> {
    let (bytes, from) = stream(&a.input, a.baud)?;
    let to = Container::of_path(&a.output)?;
    if !to.is_tape() {
        bail!("{} is not a tape container", a.output.display());
    }
    let out = write_tape(&bytes, to, geometry(a.baud)?)?;
    crate::write_file(&a.output, &out)?;
    println!(
        "{} ({}) -> {} ({}), {} bytes of tape data",
        a.input.display(),
        from.name(),
        a.output.display(),
        to.name(),
        bytes.len()
    );
    Ok(())
}

fn info(a: InfoArgs) -> Result<()> {
    let raw = crate::read_file(&a.input)?;
    let fmt = Container::of_path(&a.input)?;
    if !fmt.is_tape() {
        bail!("{} is not a tape container", a.input.display());
    }
    println!(
        "{} — {}, {} bytes on disk",
        a.input.display(),
        fmt.name(),
        raw.len()
    );

    let g = geometry(a.baud)?;
    // Decoded once: the report comes back with the stream. It was decoded a second time here.
    let decoded = read_tape(&raw, fmt, g)?;
    let bytes = decoded.bytes;
    println!("  {} bytes of tape data", bytes.len());

    // The decode report is what turns "it will not load" into something actionable,
    // so it is printed whether or not the file parses as a known format.
    if let Some(report) = &decoded.report {
        println!("  {} pulses, {report}", report.pulses);
    }

    match trs80_tape::file::parse_tape(&bytes) {
        Some(TapeFile::Basic { name, payload }) => {
            println!(
                "  BASIC program \"{}\", {} bytes",
                name as char,
                payload.len()
            );
            if let Ok(p) = trs80_basic::Program::from_image(&payload) {
                println!(
                    "  {} line(s), first {}",
                    p.lines.len(),
                    p.lines.first().map(|l| l.number).unwrap_or(0)
                );
            }
        }
        Some(TapeFile::System {
            name,
            records,
            entry,
        }) => {
            let total: usize = records.iter().map(|r| r.data.len()).sum();
            println!(
                "  SYSTEM file \"{}\", {} record(s), {total} bytes",
                String::from_utf8_lossy(&name).trim_end(),
                records.len()
            );
            for r in &records {
                println!(
                    "    {:04X}..{:04X}  {} bytes{}",
                    r.addr,
                    r.addr.wrapping_add(r.data.len() as u16),
                    r.data.len(),
                    if r.checksum_ok() {
                        ""
                    } else {
                        "  BAD CHECKSUM"
                    }
                );
            }
            match entry {
                Some(e) => println!("  entry {e:04X}"),
                None => println!("  no transfer record: the tape is truncated"),
            }
        }
        Some(TapeFile::Level1 { start, data }) => {
            let last = start.wrapping_add(data.len() as u16).wrapping_sub(1);
            println!(
                "  Level I program, {} bytes at {start:04X}-{last:04X}, sum good",
                data.len()
            );
            println!("  load it on a Level I machine with CLOAD");
        }
        Some(TapeFile::Unknown(b)) => {
            println!("  leader and sync found, but the contents are not a known format");
            println!("  first bytes: {:02X?}", &b[..b.len().min(16)]);
        }
        None => println!("  no leader and sync found — this may not be a TRS-80 tape"),
    }
    Ok(())
}

fn extract(a: ExtractArgs) -> Result<()> {
    let (bytes, _) = stream(&a.input, a.baud)?;
    // `.bas` asks for source; so does `-`, since text is what piping to a terminal
    // can possibly mean and a raw image down stdout is never what was wanted.
    let want_source = a.out.as_os_str() == "-"
        || a.out
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("bas"))
            .unwrap_or(false);

    match trs80_tape::file::parse_tape(&bytes) {
        Some(TapeFile::Basic { payload, .. }) => {
            let out = if want_source {
                let tokens = trs80_basic::Tokens::from_rom(&trs80_core::Roms::embedded().system)
                    .unwrap_or_else(trs80_basic::Tokens::level2);
                let p = trs80_basic::Program::from_image(&payload)?;
                trs80_basic::detokenize(&p, &tokens).into_bytes()
            } else {
                payload
            };
            emit(&a.out, &out, Status::around([&a.out]))
        }
        Some(TapeFile::System { records, .. }) => {
            if want_source && a.out.as_os_str() != "-" {
                bail!("that is machine code, not BASIC; write it to a .bin instead");
            }
            if a.out.as_os_str() == "-" {
                bail!("that is machine code; give -o a .bin path rather than stdout");
            }
            let (base, flat) = flatten(&records)?;
            let status = Status::around([&a.out]);
            status.say(format_args!(
                "  machine code based at {base:04X}, {} bytes",
                flat.len()
            ));
            emit(&a.out, &flat, status)
        }
        Some(TapeFile::Level1 { start, data }) => {
            if a.out.as_os_str() == "-" {
                bail!("that is a Level I program; give -o a .bin path rather than stdout");
            }
            if want_source {
                bail!("that is a Level I program, not Level II BASIC; write it to a .bin instead");
            }
            let status = Status::around([&a.out]);
            status.say(format_args!(
                "  Level I program at {start:04X}, {} bytes",
                data.len()
            ));
            emit(&a.out, &data, status)
        }
        // `info` distinguishes these two and names what it found; extract used to
        // answer both with one sentence, so a tape that decoded perfectly but held an
        // unknown format looked identical to one that is not a TRS-80 tape at all.
        Some(TapeFile::Unknown(b)) => bail!(
            "leader and sync found, but the contents are not a BASIC, SYSTEM or Level I file \
             (first bytes {:02X?}); `trs80 tape info {}` prints what is there",
            &b[..b.len().min(8)],
            a.input.display()
        ),
        None => bail!(
            "no leader and sync found, so there is nothing to extract; if this is a \
             tape, check --baud — 500 is the Model I rate and 250 is Level I"
        ),
    }
}

/// A SYSTEM tape's records as one image, so the file means "these bytes at this address" rather
/// than a record structure the caller has to reassemble. Flattened as the assembler flattens
/// its own output, gaps filled with zeros, so the two agree: records that overlap are refused,
/// where a later one used to overwrite an earlier one without a word.
fn flatten(records: &[trs80_tape::SystemRecord]) -> Result<(u16, Vec<u8>)> {
    let image = trs80_asm::Image {
        segments: records
            .iter()
            .map(|r| trs80_asm::Segment {
                org: r.addr,
                bytes: r.data.clone(),
            })
            .collect(),
        entry: None,
    };
    trs80_asm::out::raw(&image, 0).map_err(|e| anyhow::anyhow!("the tape's records: {e}"))
}

#[cfg(test)]
mod flat_tests {
    use super::*;
    use trs80_tape::SystemRecord;

    fn record(addr: u16, data: &[u8]) -> SystemRecord {
        SystemRecord {
            addr,
            data: data.to_vec(),
            checksum: 0,
        }
    }

    /// A SYSTEM tape flattens as the assembler's own image does: gaps filled with zeros, and
    /// records that overlap refused. It was flattened by hand, where a later record silently
    /// overwrote an earlier one.
    #[test]
    fn a_system_tape_flattens_as_an_image_does() {
        let (base, flat) = flatten(&[record(0x7D00, &[1, 2]), record(0x7D04, &[3])]).unwrap();
        assert_eq!((base, flat), (0x7D00, vec![1, 2, 0, 0, 3]));
        let e = flatten(&[record(0x7D00, &[1, 2, 3]), record(0x7D01, &[9])])
            .unwrap_err()
            .to_string();
        assert!(e.contains("7D01"), "{e}");
    }
}
