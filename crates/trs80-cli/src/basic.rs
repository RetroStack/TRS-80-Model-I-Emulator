//! `trs80 basic` — tokenise, detokenise, or inject and run a BASIC program.

use crate::asm::{emit, geometry, level_two_geometry, Status};
use crate::container::{read_tape, write_tape, Container};
use crate::{print_screen, MachineArgs};
use anyhow::{bail, Context, Result};
use clap::{Args, Subcommand};
use std::path::PathBuf;
use trs80_agent::{Agent, Request};
use trs80_basic::Tokens;
use trs80_host::Session;

/// Where a Level II program starts on a 16K machine with no disk system.
///
/// It only affects the next-line links inside the image, and `CLOAD` rebuilds those
/// against wherever the loading machine actually keeps `TXTTAB` (40A4h) — so this is a
/// reasonable default rather than a fact about the file, and `--txttab` overrides it.
const DEFAULT_TXTTAB: u16 = 0x42E9;

#[derive(Args)]
pub struct BasicArgs {
    #[command(subcommand)]
    pub op: BasicOp,
}

#[derive(Subcommand)]
pub enum BasicOp {
    /// Source text to a tokenised program.
    Tokenize(TokenizeArgs),
    /// A tokenised program back to source text.
    Detokenize(DetokenizeArgs),
    /// Write the program into a booted machine's memory and RUN it.
    // Boxed because it carries a whole `MachineArgs` where the other two carry a path:
    // without the indirection every `BasicOp` is as large as the largest one. A `//`
    // comment, not `///` — as rustdoc it became this subcommand's long help, which both
    // told the user about an enum layout and, by being a second paragraph, switched
    // `basic run --help` alone into clap's verbose layout.
    Run(Box<BasicRunArgs>),
}

#[derive(Args)]
pub struct TokenizeArgs {
    /// BASIC source text.
    pub source: PathBuf,
    /// Where to write it. `.bin` is the raw `[TXTTAB, VARTAB)` image; `.cas`, `.wav`
    /// and `.cpt` are tapes as CSAVE writes them. `-` is stdout.
    #[arg(short, long, value_name = "FILE")]
    pub out: PathBuf,
    /// Override the container the extension implies.
    #[arg(long, value_name = "FMT")]
    pub format: Option<String>,
    /// The one-character name CSAVE records on a tape.
    #[arg(long, default_value = "A")]
    pub name: char,
    /// Address the program's line links are built for.
    #[arg(long, value_name = "ADDR")]
    pub txttab: Option<String>,
    /// Tape speed for a tape container: 500. A Level II BASIC tape loads at that speed only,
    /// so 250 (Level I's) is refused.
    #[arg(long, default_value = "500")]
    pub baud: u32,
}

#[derive(Args)]
pub struct DetokenizeArgs {
    /// A raw image or a tape file.
    pub input: PathBuf,
    /// Where to write the source text. `-`, or omitted, is stdout.
    #[arg(short, long, value_name = "FILE")]
    pub out: Option<PathBuf>,
    /// Override the container the extension implies.
    #[arg(long, value_name = "FMT")]
    pub format: Option<String>,
    /// Tape speed for a tape container: 500 (Model I) or 250 (Level I).
    #[arg(long, default_value = "500")]
    pub baud: u32,
}

#[derive(Args)]
pub struct BasicRunArgs {
    #[command(flatten)]
    pub machine: MachineArgs,
    /// BASIC source text.
    pub source: PathBuf,
    /// Type this after the program is in memory. Defaults to `RUN\n`.
    #[arg(long)]
    pub r#type: Vec<String>,
    /// Load the program but do not run it.
    #[arg(long)]
    pub no_run: bool,
}

pub fn basic(args: BasicArgs) -> Result<()> {
    match args.op {
        BasicOp::Tokenize(a) => tokenize(a),
        BasicOp::Detokenize(a) => detokenize(a),
        BasicOp::Run(a) => run(*a),
    }
}

/// The token table is read out of the ROM being shipped, not from a table maintained
/// here, so the CLI and the machine cannot disagree about what a keyword is.
fn tokens() -> Tokens {
    Tokens::from_rom(&trs80_core::Roms::embedded().system).unwrap_or_else(Tokens::level2)
}

fn tokenize(a: TokenizeArgs) -> Result<()> {
    let src = std::fs::read_to_string(&a.source)
        .with_context(|| format!("reading {}", a.source.display()))?;
    let program = trs80_basic::tokenize(&src, &tokens()).map_err(|errs| {
        anyhow::anyhow!(
            "{}",
            errs.iter()
                .take(20)
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        )
    })?;

    let txttab = match &a.txttab {
        Some(s) => trs80_agent::encode::addr("--txttab", s)?,
        None => DEFAULT_TXTTAB,
    };
    let image = program.image_at(txttab);

    let fmt = match &a.format {
        Some(f) => Container::parse(f)?,
        None if a.out.as_os_str() == "-" => Container::Bin,
        None => Container::of_path(&a.out),
    };
    let bytes = match fmt {
        Container::Bin => image,
        Container::Cmd => bail!("a BASIC program is not a /CMD file"),
        tape => write_tape(
            &trs80_tape::file::basic_tape(name_byte(a.name)?, &image),
            tape,
            level_two_geometry(a.baud)?,
        )?,
    };
    let status = Status::around([&a.out]);
    status.say(format_args!(
        "{}: {} line(s), {} bytes at {txttab:04X}",
        a.source.display(),
        program.lines.len(),
        bytes.len()
    ));
    emit(&a.out, &bytes, status)
}

/// The byte CSAVE records for `--name`. A character outside ASCII was cut down to its low
/// eight bits, so `é` was written as E9h without a word.
fn name_byte(name: char) -> Result<u8> {
    if !name.is_ascii_graphic() {
        bail!("--name {name:?} is not a character the machine can type; use a letter or digit");
    }
    Ok(name as u8)
}

fn detokenize(a: DetokenizeArgs) -> Result<()> {
    let raw = std::fs::read(&a.input).with_context(|| format!("reading {}", a.input.display()))?;
    let fmt = match &a.format {
        Some(f) => Container::parse(f)?,
        None => Container::of_path(&a.input),
    };

    // A raw image is the payload directly; a tape has to be un-framed first, and its
    // payload is whatever CSAVE wrote.
    let image = if fmt.is_tape() {
        let stream = read_tape(&raw, fmt, geometry(a.baud)?)?.bytes;
        match trs80_tape::file::parse_tape(&stream) {
            Some(trs80_tape::file::TapeFile::Basic { payload, .. }) => payload,
            Some(trs80_tape::file::TapeFile::System { .. }) => {
                bail!("that is a SYSTEM tape (machine code), not a BASIC program")
            }
            Some(trs80_tape::file::TapeFile::Level1 { .. }) => bail!(
                "that is a Level I tape, and this reads Level II BASIC; \
                 `trs80 tape extract` writes its bytes"
            ),
            _ => bail!("no BASIC program found on that tape"),
        }
    } else {
        raw
    };

    let program = trs80_basic::Program::from_image(&image)?;
    let text = trs80_basic::detokenize(&program, &tokens());
    match &a.out {
        Some(p) => emit(p, text.as_bytes(), Status::around([p])),
        None => {
            print!("{text}");
            Ok(())
        }
    }
}

fn run(a: BasicRunArgs) -> Result<()> {
    let src = std::fs::read_to_string(&a.source)
        .with_context(|| format!("reading {}", a.source.display()))?;
    let (session, mut agent) = crate::booted_agent(&a.machine, true)?;
    // Ended like every other session, whichever way the steps go: this used to end with
    // a bare shutdown, so `--record`, `--serial-log` and `--save-disks` did nothing.
    let ran = run_steps(&a, src, &session, &mut agent);
    crate::end_session(&a.machine, &session);
    ran
}

/// Load the program, run it or type what was asked, and print the screen.
fn run_steps(a: &BasicRunArgs, src: String, session: &Session, agent: &mut Agent) -> Result<()> {
    let loaded = agent.dispatch(Request::Trs80File(trs80_agent::FileReq {
        op: "load".into(),
        kind: Some("bas".into()),
        source: Some(src),
        ..Default::default()
    }))?;
    println!("{}", loaded.to_text());

    let typed: Vec<String> = if !a.r#type.is_empty() {
        a.r#type.iter().map(|t| crate::unescape(t)).collect()
    } else if a.no_run {
        Vec::new()
    } else {
        vec!["RUN\n".into()]
    };
    for text in typed {
        crate::type_text(agent, text, None)?;
    }

    print_screen(session, &mut std::io::stdout().lock())
}
