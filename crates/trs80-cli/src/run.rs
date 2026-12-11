//! `trs80 run`: boot, load, type, call or start, wait, and print what the machine shows.

use super::*;

/// How long `run` is willing to wait, in milliseconds of emulated time.
///
/// One minute, which is about what a side of tape costs at 500 baud. The agent's own
/// default is ten seconds, sized for an MCP server that must not let one call wedge a
/// long-lived thread; a `trs80 run` is a one-shot whose emulated time is free.
pub(crate) const RUN_WAIT_MS: f64 = 60_000.0;

/// The one wait `run` makes after typing, or `None` if none was asked for.
///
/// Kept separate from `run` so the defaulting is testable without booting a machine.
/// `--ms` on its own deliberately does not produce a request: it has always been a bare
/// cycle advance, and routing it through the agent would add the inferred watchpoint
/// stop and a header line on stdout ahead of the screen dump.
pub(crate) fn wait_request(a: &RunArgs) -> Option<trs80_agent::RunReq> {
    let until = match (&a.until, &a.until_pc) {
        // `until:"pc"` without an address is an error inside the agent, so the address
        // implies the condition. Naming both is allowed and means the same thing.
        (_, Some(_)) => Some("pc".to_string()),
        (u, None) => u.clone(),
    };
    if until.is_none() && a.until_text.is_none() {
        return None;
    }
    Some(trs80_agent::RunReq {
        until,
        until_text: a.until_text.clone(),
        pc: a.until_pc.clone(),
        ms: a.ms,
        timeout_ms: Some(a.timeout_ms.unwrap_or(RUN_WAIT_MS)),
        echo: Some("none".into()),
        ..Default::default()
    })
}

/// The ceiling for the settle after each `--type`, matching the one the wait gets.
///
/// `None` when no wait was asked for, so a command that works today keeps its timing
/// exactly: this only lengthens the settle for someone who has said they are waiting
/// for something.
pub(crate) fn type_timeout(a: &RunArgs) -> Option<f64> {
    let waiting = a.until.is_some() || a.until_text.is_some() || a.until_pc.is_some();
    a.timeout_ms
        .or(if waiting { Some(RUN_WAIT_MS) } else { None })
}

#[derive(Args)]
#[command(after_help = "Examples:
  trs80 run --type 'PRINT 2+2\\n'           boot, type, print the screen
  trs80 run --dos ldos                     boot a disk operating system to its prompt
  trs80 run --load prog.asm --call 0x7D00  assemble, call, show the registers")]
pub(crate) struct RunArgs {
    #[command(flatten)]
    pub(crate) machine: MachineArgs,
    /// Skip the MEM SIZE prompt; leave the machine at cold start.
    #[arg(long)]
    pub(crate) no_boot: bool,
    /// Type this before printing the screen. `\n` is ENTER.
    #[arg(long)]
    r#type: Vec<String>,
    /// Load a BASIC program from a file. It is tokenised and written straight into
    /// memory, which costs no emulated time; `--type-basic` types it instead.
    #[arg(long, value_name = "FILE")]
    pub(crate) basic: Option<PathBuf>,
    /// Type a BASIC program in through the keyboard instead of injecting it. Slower by
    /// about 65 ms of emulated debounce per character, but it works on a machine that
    /// is not sitting at the READY prompt.
    #[arg(long, value_name = "FILE")]
    pub(crate) type_basic: Option<PathBuf>,
    /// Load a file into memory before running. `.asm` or `.z80` is assembled, `.bas`
    /// tokenised, a `.cmd` program loaded, and `.cas`/`.wav`/`.cpt` put in deck 0 for the
    /// machine to CLOAD itself.
    #[arg(long, value_name = "FILE")]
    pub(crate) load: Option<PathBuf>,
    /// Call the machine-code routine at this address and report the registers.
    #[arg(long, value_name = "ADDR")]
    pub(crate) call: Option<String>,
    /// Run this many milliseconds of emulated time after typing.
    #[arg(long)]
    pub(crate) ms: Option<f64>,
    /// Wait after typing until this happens: `idle`, `halt` or `pc`.
    ///
    /// `idle` is the one a tape wants — the machine back at its input loop, which a
    /// SYSTEM load only reaches when the tape has finished. `change` and `input` are
    /// accepted too but return almost at once in a one-shot run, so they are rarely
    /// what you want here. `pc` needs `--until-pc`.
    #[arg(long, value_name = "WHAT")]
    pub(crate) until: Option<String>,
    /// Wait after typing until this text is on the screen.
    ///
    /// Matched against the decoded screen, so it is case-sensitive and a stock machine
    /// is all uppercase. Taken literally: unlike `--type`, `\n` is two characters.
    #[arg(long, value_name = "TEXT")]
    pub(crate) until_text: Option<String>,
    /// Wait after typing until the program counter reaches this address.
    #[arg(long, value_name = "ADDR")]
    pub(crate) until_pc: Option<String>,
    /// Ceiling on the wait, in milliseconds of *emulated* time. Default 60000.
    ///
    /// Emulated, not wall clock: `run` is unthrottled, so a minute of tape goes by in a
    /// fraction of a second. It also caps the settle after each `--type`, which is how a
    /// tape longer than ten seconds finishes at all.
    #[arg(long, value_name = "MS")]
    pub(crate) timeout_ms: Option<f64>,
    /// Suppress the text screen dump.
    #[arg(long)]
    pub(crate) no_screen: bool,
    /// Also print the 128x48 block-graphics layer.
    #[arg(long)]
    pub(crate) blocks: bool,
    /// Also print the full 384x192 raster as ASCII art.
    #[arg(long)]
    pub(crate) pixels: bool,
    /// Write the screen to this file as a PNG.
    #[arg(long, value_name = "FILE")]
    pub(crate) png: Option<PathBuf>,
}

pub(crate) fn run(args: RunArgs) -> Result<()> {
    args.machine.warn_unused_media_dir("run");
    let (session, mut agent) = booted_agent(&args.machine, !args.no_boot)?;
    // The session ends properly whichever way the steps go. A step that failed used to
    // return straight past the teardown, so a tape or disk the machine had already
    // written went down with the error.
    let ran = run_steps(&args, &session, &mut agent);
    end_session(&args.machine, &session);
    // After the screen, because the screen is the diagnostic for a wait that expired —
    // but a failure all the same: a script running `trs80 run --until … && …` must not
    // carry on with a machine that never reached the state it asked for.
    if ran? {
        let ceiling = args.timeout_ms.unwrap_or(RUN_WAIT_MS);
        bail!(
            "the wait expired after {ceiling:.0} ms of emulated time; raise it with \
             --timeout-ms"
        );
    }
    Ok(())
}

/// What `run` does between booting and ending the session. True when a wait expired.
pub(crate) fn run_steps(args: &RunArgs, session: &Session, agent: &mut Agent) -> Result<bool> {
    for (path, forced) in [(&args.basic, Some("bas")), (&args.load, None)] {
        let Some(path) = path else { continue };
        say(&load_file(agent, path, forced)?.0);
    }
    let settle = type_timeout(args);
    if let Some(path) = &args.type_basic {
        let source = read_text(path)?;
        for line in source.lines() {
            type_text(agent, format!("{line}\n"), settle)?;
        }
    }
    for text in &args.r#type {
        type_text(agent, unescape(text), settle)?;
    }
    // The wait, if one was asked for, takes `--ms` with it; otherwise `--ms` keeps the
    // bare cycle advance it has always been.
    let mut timed_out = false;
    match wait_request(args) {
        Some(req) => {
            let out = agent.dispatch(trs80_agent::Request::Trs80Run(Box::new(req)))?;
            // To stderr, so `--no-screen` consumers keep stdout to themselves.
            say(&waited(&out));
            timed_out = out.timed_out();
        }
        None => {
            if let Some(ms) = args.ms {
                session.run(RunRequest::for_cycles(trs80_core::Machine::ms_to_cycles(
                    ms,
                )))?;
            }
        }
    }
    if let Some(addr) = &args.call {
        let out = agent.dispatch(trs80_agent::Request::Trs80Run(Box::new(
            trs80_agent::RunReq {
                call: Some(addr.clone()),
                echo: Some("none".into()),
                ..Default::default()
            },
        )))?;
        println!("{}", for_people(&out));
    }

    let stdout = std::io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    if !args.no_screen {
        print_screen(session, &mut out)?;
    }
    if args.blocks {
        let bmp = session.with(|c| c.machine.video().render_blocks(CellRect::FULL));
        write!(out, "{}", bmp.to_ascii('#', '.'))?;
    }
    if args.pixels || args.png.is_some() {
        let gen = CharGen::new(&args.machine.roms()?).unwrap();
        let bmp = session.with(move |c| c.machine.video().render(&gen, CellRect::FULL));
        if args.pixels {
            write!(out, "{}", bmp.to_ascii('#', ' '))?;
        }
        if let Some(path) = &args.png {
            let png = trs80_agent::encode::png(&bmp, 2)?;
            write_file(path, &png)?;
            // To stderr, like the wait header: stdout is the screen, or nothing at all
            // under `--no-screen`, and a script reading it does not want this line.
            say(&format!("wrote {}", path.display()));
        }
    }
    out.flush()?;
    Ok(timed_out)
}

/// How a wait ended, for a person: when, in emulated time, and whether the time ran out first.
pub(crate) fn waited(out: &trs80_agent::Response) -> String {
    let at = out
        .header
        .split_whitespace()
        .find_map(|t| t.strip_prefix("t="))
        .map_or("?", |t| t.trim_end_matches("ms"));
    if out.timed_out() {
        format!("the wait ran out of time at {at} ms of emulated time")
    } else {
        format!("reached at {at} ms of emulated time")
    }
}
