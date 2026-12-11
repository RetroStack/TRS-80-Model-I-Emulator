//! `trs80 gui` and a bare `trs80`: the desktop window, and what it hands back when it closes.

use super::*;

#[derive(Args, Default)]
pub(crate) struct GuiArgs {
    #[command(flatten)]
    pub(crate) machine: MachineArgs,
    /// Load a file into memory before the window opens. `.asm` or `.z80` is assembled,
    /// `.bas` tokenised, a `.cmd` program loaded, and `.cas`/`.wav`/`.cpt` put in deck 0 to
    /// be CLOADed. This
    /// is the quick way to try a program: injecting it costs no emulated time,
    /// against the minute a tape takes to play in at 500 baud.
    #[arg(long, value_name = "FILE")]
    pub(crate) load: Option<PathBuf>,
    /// Start executing here instead of at the BASIC prompt. With `--load` of a
    /// `.asm`, leave the address off to use the program's own `END` entry.
    #[arg(long, value_name = "ADDR", num_args = 0..=1, default_missing_value = "")]
    pub(crate) start: Option<String>,
}

#[cfg(feature = "gui")]
pub(crate) fn gui(args: GuiArgs) -> Result<()> {
    let session = args.machine.session()?;
    let roms = args.machine.roms()?;

    if args.load.is_some() || args.start.is_some() {
        // Boot and inject flat out, then hand the window a machine paced the way
        // it was asked for. A game is unplayable at anything but real speed, and
        // a tape at 500 baud takes a minute of it -- which is the whole reason
        // to put the program straight into memory instead.
        let configured = args.machine.speed()?;
        session.set_speed(Speed::Unthrottled);
        boot(&session)?;

        let mut agent = args.machine.agent(session.clone(), &roms)?;
        let mut entry = None;
        if let Some(path) = &args.load {
            let (out, at) = load_file(&mut agent, path, None)?;
            say(&out);
            entry = at;
        }

        if let Some(at) = &args.start {
            let pc = if at.is_empty() {
                entry.ok_or_else(|| {
                    anyhow::anyhow!(
                        "--start with no address needs a program that names its own \
                         entry point; give the address, e.g. --start 0x7000"
                    )
                })?
            } else {
                trs80_agent::encode::addr("--start", at)?
            };
            // Through the dispatcher, like `--load` above: the window and an agent
            // then cannot disagree about what starting a program means.
            agent.dispatch(trs80_agent::Request::Trs80Run(Box::new(
                trs80_agent::RunReq {
                    start: Some(format!("0x{pc:04X}")),
                    ms: Some(0.0),
                    echo: Some("none".into()),
                    ..Default::default()
                },
            )))?;
            say(&format!("starting at {pc:04X}"));
        }
        session.set_speed(configured);
    }

    // The window takes the session, so keep a handle for the teardown.
    let keep = session.clone();
    let media = args.machine.media_library();
    let started = args.machine.effective_settings();
    let save_to = args.machine.save_to();
    let out = trs80_gui::run(
        session,
        roms,
        media,
        started,
        save_to,
        trs80_gui::Keep {
            // A `.asm` on `--load` is in the machine already; the window shows it in its editor.
            source: args
                .load
                .clone()
                .filter(|p| trs80_host::media::program_kind(p) == Some("asm")),
            ..kept(&args.machine)
        },
        long_version(),
    )
    .map_err(window_failed);
    end_session(&as_closed(&args.machine, &out), &keep);
    out.map(|_| ())
}

/// The machine flags as the window left them.
///
/// `--save-disks` is only where the window's "Write modified disks back" tick starts.
/// Teardown went by the flag as typed, so unticking it in the window and closing still
/// wrote every modified disk back.
///
/// What the window already kept on its way out, the recording and the serial log, is not
/// written a second time.
#[cfg(feature = "gui")]
pub(crate) fn as_closed(m: &MachineArgs, closed: &Result<trs80_gui::Closed>) -> MachineArgs {
    let mut m = m.clone();
    if let Ok(closed) = closed {
        m.save_disks = Some(closed.save_disks);
        if closed.recording_kept {
            m.record = None;
        }
        if closed.serial_log_kept {
            m.serial_log = None;
        }
        m.disks_said = closed.disks_said;
    }
    m
}

/// What the window is to keep on its way out: on macOS, Cmd-Q ends the process from inside
/// it, and the teardown after [`trs80_gui::run`] never runs.
#[cfg(feature = "gui")]
pub(crate) fn kept(m: &MachineArgs) -> trs80_gui::Keep {
    trs80_gui::Keep {
        record: m.record.clone(),
        serial_log: m.serial_log.clone(),
        source: None,
    }
}

#[cfg(not(feature = "gui"))]
pub(crate) fn gui(_args: GuiArgs) -> Result<()> {
    // Reached by `trs80 gui` and by a bare `trs80`, so it has to say what to run instead
    // rather than only what is missing — a headless build is the one an agent, a server
    // or a container has, and every one of those has something better to do than open a
    // window it does not have.
    bail!(
        "this binary was built without the `gui` feature, so there is no window to open. \
         Use `trs80 mcp` for an agent, `trs80 serve` for a browser view, or `trs80 run` \
         for one-shot output"
    )
}

/// A window that could not open, with what to use instead. Without a display (over SSH, or
/// in a container built with the feature on) eframe's error is a toolkit string that says
/// nothing about what to do next. `gui` and `mcp --gui` both say this.
#[cfg(feature = "gui")]
pub(crate) fn window_failed(e: impl std::fmt::Display) -> anyhow::Error {
    anyhow::anyhow!(
        "{e}\ncould not open a window. Without a display, use `trs80 mcp` for an agent, \
         `trs80 serve` for a browser view, or `trs80 run` for one-shot output"
    )
}
