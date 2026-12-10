//! `trs80 asm` — assemble a file, write it out, or run it on a real machine.

use crate::container::{write_tape, Container};
use crate::{print_screen, MachineArgs};
use anyhow::{bail, Result};
use clap::Args;
use std::path::PathBuf;
use trs80_agent::{Agent, Request, RunReq};
use trs80_host::Session;
use trs80_tape::pulse::Geometry;

#[derive(Args)]
#[command(after_help = "The machine's flags, from Machine to Settings, apply only with --run.")]
pub struct AsmArgs {
    #[command(flatten)]
    pub machine: MachineArgs,
    /// Source file. EDTASM and modern syntax are both accepted and detected.
    pub source: PathBuf,
    /// Write the assembled program here. The container follows the extension:
    /// `.bin` raw bytes, `.cmd` a disk command file, `.cas`/`.wav`/`.cpt` a SYSTEM tape.
    #[arg(short, long, value_name = "FILE")]
    pub out: Option<PathBuf>,
    /// Override the container the output extension implies.
    #[arg(long, value_name = "FMT")]
    pub format: Option<String>,
    /// Where code starts when the source has no ORG. Hex needs a marker: 0x7D00.
    #[arg(long, value_name = "ADDR")]
    pub org: Option<String>,
    /// Name recorded in a /CMD or SYSTEM container. Defaults to the source file's stem.
    #[arg(long, value_name = "NAME")]
    pub name: Option<String>,
    /// Write the assembly listing here, or to stdout with `-`.
    #[arg(long, value_name = "FILE")]
    pub list: Option<PathBuf>,
    /// Write the symbol table here, or to stdout with `-`.
    #[arg(long, value_name = "FILE")]
    pub symbols: Option<PathBuf>,
    /// Assemble straight into a booted machine and call the entry point, then print the
    /// registers and the screen. Nothing is written to disk.
    #[arg(long)]
    pub run: bool,
    /// With --run, type this before calling. `\n` is ENTER.
    #[arg(long)]
    pub r#type: Vec<String>,
    /// Tape speed for a tape container: 500. A SYSTEM tape loads at that speed only, so 250
    /// (Level I's) is refused.
    #[arg(long, default_value = "500")]
    pub baud: u32,
}

pub fn asm(args: AsmArgs) -> Result<()> {
    let src = crate::read_text(&args.source)?;
    // Each of these only shapes what another flag asks for, and alone was ignored in silence.
    // Said rather than refused, so a command that worked still does.
    for (alone, flag, needs) in [
        (!args.r#type.is_empty() && !args.run, "--type", "--run"),
        (
            args.format.is_some() && args.out.is_none(),
            "--format",
            "-o",
        ),
        (args.name.is_some() && args.out.is_none(), "--name", "-o"),
        (args.baud != 500 && args.out.is_none(), "--baud", "-o"),
    ] {
        if alone {
            eprintln!("trs80: {flag} has no effect without {needs}");
        }
    }

    let mut opts = trs80_asm::Options {
        origin: match &args.org {
            Some(s) => trs80_agent::encode::addr("--org", s)?,
            None => trs80_asm::Options::default().origin,
        },
        include: None,
    };
    // INCLUDE resolves against the source file's own directory, which is the only
    // interpretation that lets a source tree be moved without editing it. The crate
    // stays free of `std::fs` — it asks through this closure.
    let dir = args
        .source
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .to_path_buf();
    opts.include = Some(Box::new(move |name: &str| {
        let path = dir.join(name);
        crate::read_text(&path).map_err(|e| format!("{e:#}"))
    }));

    // Printed here rather than returned, so anyhow does not add its own `Error:` in
    // front of a diagnostic that already says `error:` — `Error: line 1: error: …` read
    // as though something had gone wrong twice. A file with twenty errors is also not
    // one error, and a list of them is not the shape anyhow's single-line-plus-causes
    // rendering is for.
    let asm = match trs80_asm::assemble(&src, opts) {
        Ok(a) => a,
        Err(errs) => {
            for d in errs.iter().take(20) {
                eprintln!("{d}");
            }
            let more = errs.len().saturating_sub(20);
            if more > 0 {
                eprintln!("... and {more} more");
            }
            bail!(
                "{} did not assemble ({} error{})",
                args.source.display(),
                errs.len(),
                if errs.len() == 1 { "" } else { "s" }
            );
        }
    };

    for w in &asm.warnings {
        eprintln!("{w}");
    }

    let bytes: usize = asm.image.segments.iter().map(|s| s.bytes.len()).sum();
    let entry = asm.image.entry;
    let status = Status::around(args.list.iter().chain(&args.symbols));
    status.say(format_args!(
        "{}: {bytes} bytes in {} segment(s), {} symbol(s){}",
        args.source.display(),
        asm.image.segments.len(),
        asm.symbols.len(),
        match entry {
            Some(e) => format!(", entry {e:04X}"),
            None => format!(", no entry point ({})", trs80_asm::NO_ENTRY_HINT),
        }
    ));

    if let Some(path) = &args.list {
        emit(path, asm.listing.as_bytes(), status)?;
    }
    if let Some(path) = &args.symbols {
        emit(
            path,
            trs80_asm::out::symbol_table(&asm.symbols, entry).as_bytes(),
            status,
        )?;
    }

    if let Some(path) = &args.out {
        let fmt = match &args.format {
            Some(f) => Container::parse(f)?,
            None => Container::of_path(path)?,
        };
        let name = args
            .name
            .clone()
            .or_else(|| {
                args.source
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_ascii_uppercase())
            })
            .unwrap_or_else(|| "PROG".into());

        let out = match fmt {
            Container::Bin => {
                let (base, flat) = trs80_asm::out::raw(&asm.image, 0)?;
                status.say(format_args!("  raw image based at {base:04X}"));
                flat
            }
            Container::Cmd => trs80_asm::out::cmd(&asm.image, &name)?,
            _ => {
                let segs: Vec<(u16, Vec<u8>)> = asm
                    .image
                    .segments
                    .iter()
                    .map(|s| (s.org, s.bytes.clone()))
                    .collect();
                let entry = entry.ok_or_else(|| {
                    anyhow::anyhow!(
                        "a SYSTEM tape needs an entry point; {}",
                        trs80_asm::NO_ENTRY_HINT
                    )
                })?;
                write_tape(
                    &trs80_tape::file::system_tape(name.as_bytes(), &segs, entry),
                    fmt,
                    level_two_geometry(args.baud)?,
                )?
            }
        };
        crate::write_file(path, &out)?;
        status.say(format_args!(
            "  wrote {} ({} bytes, {})",
            path.display(),
            out.len(),
            fmt.name()
        ));
    }

    if args.run {
        run_it(&args, &src)?;
    } else if args.out.is_none() && args.list.is_none() && args.symbols.is_none() {
        println!("  (nothing written: pass -o, --list, --symbols or --run)");
    }
    Ok(())
}

/// Assemble into a booted machine and call the entry point.
fn run_it(args: &AsmArgs, src: &str) -> Result<()> {
    args.machine.warn_unused_media_dir("asm --run");
    let (session, mut agent) = crate::booted_agent(&args.machine, true)?;
    // Ended like every other session, whichever way the steps go: this used to end with
    // a bare shutdown, so `--record`, `--serial-log` and `--save-disks` did nothing.
    let ran = call_it(args, src, &session, &mut agent);
    crate::end_session(&args.machine, &session);
    ran
}

/// Load the source, type what was asked, call the entry point and print the screen.
fn call_it(args: &AsmArgs, src: &str, session: &Session, agent: &mut Agent) -> Result<()> {
    // Through the same dispatcher an agent uses, so this is not a second
    // implementation that can drift from the one being documented.
    let loaded = agent.dispatch(Request::Trs80File(trs80_agent::FileReq {
        op: "load".into(),
        kind: Some("asm".into()),
        source: Some(src.to_string()),
        ..Default::default()
    }))?;
    println!("{}", crate::for_people(&loaded));

    for text in &args.r#type {
        crate::type_text(agent, crate::unescape(text), None)?;
    }

    // Read the value rather than the sentence it was printed in. This used to split
    // the English on "entry=", with a different parser from the one in main.rs.
    let entry = loaded.entry();
    match entry {
        Some(e) => {
            let out = agent.dispatch(Request::Trs80Run(Box::new(RunReq {
                call: Some(format!("0x{e:04X}")),
                echo: Some("none".into()),
                ..Default::default()
            })))?;
            println!("{}", crate::for_people(&out));
        }
        None => println!(
            "no entry point, so nothing was called; {}",
            trs80_asm::NO_ENTRY_HINT
        ),
    }

    print_screen(session, &mut std::io::stdout().lock())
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
