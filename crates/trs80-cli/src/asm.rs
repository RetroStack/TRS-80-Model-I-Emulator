//! `trs80 asm` — assemble a file, write it out, or run it on a real machine.

use crate::container::{write_tape, Container};
use crate::{boot, print_screen, MachineArgs};
use anyhow::{bail, Context, Result};
use clap::Args;
use std::path::PathBuf;
use trs80_agent::{Agent, Request, RunReq};
use trs80_host::Speed;
use trs80_tape::pulse::Geometry;

#[derive(Args)]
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
    #[arg(long)]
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
    /// Tape speed for a tape container: 500 (Model I) or 250 (Level I).
    #[arg(long, default_value = "500")]
    pub baud: u32,
}

pub fn asm(args: AsmArgs) -> Result<()> {
    let src = std::fs::read_to_string(&args.source)
        .with_context(|| format!("reading {}", args.source.display()))?;

    let mut opts = trs80_asm::Options {
        origin: match &args.org {
            Some(s) => trs80_agent::encode::parse_addr(s)
                .ok_or_else(|| anyhow::anyhow!("--org {s:?}: hex needs a marker, e.g. 0x7D00"))?
                as u16,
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
        std::fs::read_to_string(dir.join(name)).ok()
    }));

    let asm = trs80_asm::assemble(&src, opts).map_err(|errs| {
        let shown: Vec<String> = errs.iter().take(20).map(|d| d.to_string()).collect();
        let more = errs.len().saturating_sub(shown.len());
        anyhow::anyhow!(
            "{}{}",
            shown.join("\n"),
            if more > 0 {
                format!("\n... and {more} more")
            } else {
                String::new()
            }
        )
    })?;

    for w in &asm.warnings {
        eprintln!("warning: {w}");
    }

    let bytes: usize = asm.image.segments.iter().map(|s| s.bytes.len()).sum();
    let entry = asm.image.entry;
    println!(
        "{}: {bytes} bytes in {} segment(s), {} symbol(s){}",
        args.source.display(),
        asm.image.segments.len(),
        asm.symbols.len(),
        match entry {
            Some(e) => format!(", entry {e:04X}"),
            None => ", no entry point (add END <label>)".into(),
        }
    );

    if let Some(path) = &args.list {
        emit(path, asm.listing.as_bytes())?;
    }
    if let Some(path) = &args.symbols {
        emit(
            path,
            trs80_asm::out::symbol_table(&asm.symbols, entry).as_bytes(),
        )?;
    }

    if let Some(path) = &args.out {
        let fmt = match &args.format {
            Some(f) => Container::parse(f)?,
            None => Container::of_path(path),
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

        let g = geometry(args.baud)?;
        let out = match fmt {
            Container::Bin => {
                let (base, flat) =
                    trs80_asm::out::raw(&asm.image, 0).map_err(|e| anyhow::anyhow!("{e}"))?;
                println!("  raw image based at {base:04X}");
                flat
            }
            Container::Cmd => {
                trs80_asm::out::cmd(&asm.image, &name).map_err(|e| anyhow::anyhow!("{e}"))?
            }
            _ => {
                let segs: Vec<(u16, Vec<u8>)> = asm
                    .image
                    .segments
                    .iter()
                    .map(|s| (s.org, s.bytes.clone()))
                    .collect();
                let entry = entry.ok_or_else(|| {
                    anyhow::anyhow!("a SYSTEM tape needs an entry point; add END <label>")
                })?;
                write_tape(
                    &trs80_tape::file::system_tape(name.as_bytes(), &segs, entry),
                    fmt,
                    g,
                )?
            }
        };
        std::fs::write(path, &out).with_context(|| format!("writing {}", path.display()))?;
        println!("  wrote {} ({} bytes, {fmt:?})", path.display(), out.len());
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
    let session = args.machine.session()?;
    session.set_speed(Speed::Unthrottled);
    boot(&session)?;
    let mut agent =
        Agent::new(session.clone(), &args.machine.roms()?).map_err(|e| anyhow::anyhow!("{e}"))?;

    // Through the same dispatcher an agent uses, so this is not a second
    // implementation that can drift from the one being documented.
    let loaded = agent
        .dispatch(Request::Trs80File(trs80_agent::FileReq {
            op: "load".into(),
            kind: Some("asm".into()),
            source: Some(src.to_string()),
            ..Default::default()
        }))
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    println!("{}", loaded.to_text());

    for text in &args.r#type {
        agent
            .dispatch(Request::Trs80Key(trs80_agent::KeyReq {
                text: Some(crate::unescape(text)),
                echo: Some("none".into()),
                ..Default::default()
            }))
            .map_err(|e| anyhow::anyhow!("{e}"))?;
    }

    // Read the value rather than the sentence it was printed in. This used to split
    // the English on "entry=", with a different parser from the one in main.rs.
    let entry = loaded.entry();
    match entry {
        Some(e) => {
            let out = agent
                .dispatch(Request::Trs80Run(Box::new(RunReq {
                    call: Some(format!("0x{e:04X}")),
                    echo: Some("none".into()),
                    ..Default::default()
                })))
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            println!("{}", out.to_text());
        }
        None => println!("no entry point, so nothing was called; add END <label>"),
    }

    print_screen(&session, &mut std::io::stdout().lock())?;
    session.shutdown();
    Ok(())
}

pub fn geometry(baud: u32) -> Result<Geometry> {
    Ok(match baud {
        500 => Geometry::BAUD_500,
        250 => Geometry::BAUD_250,
        other => bail!("baud must be 500 or 250, got {other}"),
    })
}

/// Write to a file, or to stdout for `-`.
pub fn emit(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    if path.as_os_str() == "-" {
        std::io::Write::write_all(&mut std::io::stdout().lock(), bytes)?;
    } else {
        std::fs::write(path, bytes).with_context(|| format!("writing {}", path.display()))?;
        println!("  wrote {}", path.display());
    }
    Ok(())
}
