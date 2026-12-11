//! How a session ends and the steps every machine-bearing subcommand shares: boot it, type
//! into it, load a file into it, print its screen, then write back what it was told to keep.

use super::*;

/// Write out what the machine sent over the serial line, if `--serial-log` asked.
///
/// The flag is on the shared machine arguments, so `run`, `gui`, `mcp`, `serve` and
/// `tool` all advertise it — and only `run` used to read it, so on the other four it
/// parsed, was validated, and wrote nothing.
pub(crate) fn save_serial_log(m: &MachineArgs, session: &Session) {
    let Some(path) = &m.serial_log else {
        return;
    };
    let to = path.clone();
    let before = written_at(path);
    // `try_with`: at teardown a machine thread that has stopped is an outcome to say, not a
    // panic, and not a silence either.
    match session.try_with(move |ctx| ctx.serial.save_and_say(&to)) {
        Ok(said) => {
            eprintln!("trs80: {said}");
            said_replaced(path, before);
        }
        Err(e) => eprintln!(
            "trs80: the serial transcript for {} was not saved: {e}",
            path.display()
        ),
    }
}

/// Everything that has to happen before a session goes away.
///
/// There used to be no such place. `run`, `mcp` and `tool` each ended with their own
/// `save_serial_log` then `shutdown`, `serve` called neither, and nothing anywhere wrote
/// a disk back — so `trs80 run --disk0 d.dmk` discarded every sector the machine wrote,
/// silently. Collecting it here is what makes "the session ended" mean one thing.
///
/// Nothing in here returns `Err` for a failure to save. The run itself already
/// succeeded, and turning a completed emulation into a failed command because a
/// transcript could not be written helps nobody; the failures are printed instead.
pub(crate) fn teardown(m: &MachineArgs, session: &Session) {
    save_serial_log(m, session);
    save_recording(m, session);
    save_or_warn_about_disks(m, session);
}

/// End a session: save what the flags asked to keep, then stop the machine.
///
/// Every subcommand that runs a machine ends through here. They used to spell out the
/// two calls each, and the ones that did not (`asm --run`, `basic run`, `mcp --gui`)
/// were exactly the ones whose `--record`, `--serial-log` and `--save-disks` did
/// nothing.
pub(crate) fn end_session(m: &MachineArgs, session: &Session) {
    teardown(m, session);
    session.shutdown();
}

/// Write out what `--record` captured.
///
/// An empty capture is a warning, not a failure. `trs80 run --record out.cas` where the
/// program never touched the cassette port is a run that worked; turning it into a
/// failed command would make the flag unusable in any script that does not know in
/// advance whether the machine will write.
pub(crate) fn save_recording(m: &MachineArgs, session: &Session) {
    let Some(path) = &m.record else {
        return;
    };
    let to = path.clone();
    let before = written_at(path);
    match session.try_with(move |ctx| ctx.tape.save_and_say(&to)) {
        Ok(said) => {
            eprintln!("trs80: {said}");
            said_replaced(path, before);
        }
        // Said: returning without a word left the take unsaved and nobody told.
        Err(e) => eprintln!(
            "trs80: the recording for {} was not saved: {e}",
            path.display()
        ),
    }
}

/// Write the disks back if asked, and say what was left unsaved if not.
///
/// The warning is not conditional on the flag. Losing an hour of TRSDOS work is the
/// complaint this exists to answer, and a flag nobody knows about does not answer it —
/// being told the work is about to be dropped does.
pub(crate) fn save_or_warn_about_disks(m: &MachineArgs, session: &Session) {
    // A window that closed has already done both, in its own words.
    if m.disks_said {
        return;
    }
    // `try_with`, not `with`: this runs at teardown and on the GUI's exit path, where a
    // machine thread that has already stopped is an ordinary outcome, not a panic.
    if m.saves_disks() {
        let results = match session.try_with(|ctx| {
            let Ctx { disk, machine, .. } = ctx;
            disk.flush_all(machine)
                // The error is rendered here: `DiskError` is not `Send`-friendly to
                // carry back out, and the drive number is what the message needs.
                .into_iter()
                .map(|(drive, r)| (drive, r.map_err(|e| e.to_string())))
                .collect::<Vec<_>>()
        }) {
            Ok(results) => results,
            // Said, as the window says it: returning without a word left the disks unsaved
            // and nobody told.
            Err(e) => {
                eprintln!("trs80: could not write disks back: {e}");
                return;
            }
        };
        // "drive 0", as the window and every other message spell it.
        for (drive, r) in results {
            match r {
                Ok(true) => eprintln!("trs80: drive {drive} written back"),
                Ok(false) => {}
                Err(e) => eprintln!("trs80: drive {drive} could not be saved: {e}"),
            }
        }
        return;
    }

    // No flag: name what is being dropped, and how to keep it next time.
    let view = session.view();
    let dirty: Vec<usize> = view
        .disk
        .drives
        .iter()
        .enumerate()
        .filter_map(|(d, slot)| slot.as_ref().filter(|s| s.dirty).map(|_| d))
        .collect();
    if let Some(line) = unsaved_disks_said(m, &dirty) {
        eprintln!("trs80: {line}");
    }
}

/// What teardown says about drives written to and not saved: nothing when there are none, or
/// when a closing window has already said it.
pub(crate) fn unsaved_disks_said(m: &MachineArgs, dirty: &[usize]) -> Option<String> {
    if m.disks_said || dirty.is_empty() {
        return None;
    }
    let which: Vec<String> = dirty.iter().map(|d| format!("drive {d}")).collect();
    Some(format!(
        "{} was written to and is being discarded; pass --save-disks to write it back to the \
         file it came from",
        which.join(", ")
    ))
}

/// A session at full speed with the machine booted, and an agent over it.
///
/// Four subcommands wanted exactly this and wrote it out; the only thing that varied was
/// whether `--no-boot` skipped the boot. `serve` is not one of them — it restores the
/// configured speed afterwards, because it goes on to run interactively.
pub(crate) fn booted_agent(m: &MachineArgs, boot_it: bool) -> Result<(Session, Agent)> {
    let session = m.session()?;
    // Headless runs have no reason to be paced.
    session.set_speed(Speed::Unthrottled);
    if boot_it {
        boot(&session)?;
    }
    let agent = m.agent(session.clone(), &m.roms()?)?;
    Ok((session, agent))
}

/// Type something at the machine, through the dispatcher an agent would use.
///
/// Four sites spelled out the same `KeyReq`. Echo is off because the caller prints the
/// screen when it is done, and the intermediate frames are noise.
/// `timeout_ms` caps the settle the key request does after the keystrokes land. `None`
/// leaves the agent's own ten-second default, which is the right ceiling for typing at
/// a prompt and far too short for a tape: a `SYSTEM` load is about forty seconds of
/// emulated time, and `settle_idle` gives up on an exhausted budget without a word.
pub(crate) fn type_text(
    agent: &mut Agent,
    text: impl Into<String>,
    timeout_ms: Option<f64>,
) -> Result<()> {
    agent.dispatch(trs80_agent::Request::Trs80Key(trs80_agent::KeyReq {
        text: Some(text.into()),
        echo: Some("none".into()),
        timeout_ms,
        ..Default::default()
    }))?;
    Ok(())
}

/// The 64-column screen in a box, the way every subcommand shows it.
pub(crate) fn print_screen(session: &Session, out: &mut impl Write) -> Result<()> {
    let text = session.screen_text(CellRect::FULL, TextEncoding::Unicode, false);
    writeln!(out, "+{}+", "-".repeat(64))?;
    for line in text.lines() {
        writeln!(out, "|{line}|")?;
    }
    writeln!(out, "+{}+", "-".repeat(64))?;
    out.flush()?;
    Ok(())
}

/// Get the machine to a usable state: BASIC's prompt, or whatever the disk boots into.
pub(crate) fn boot(session: &Session) -> Result<()> {
    if session.with(|c| c.machine.config().ei.is_some_and(|e| e.disk.fitted)) {
        return boot_disk(session);
    }
    boot_basic(session)
}

/// A disk machine never prints MEM SIZE: the ROM jumps straight into sector 0. Wait for
/// the loader to be entered, then let whatever it loaded settle.
pub(crate) fn boot_disk(session: &Session) -> Result<()> {
    session.run(RunRequest::until(
        StopSet::new().with(Stop::Pc(0x4200)),
        trs80_core::Machine::ms_to_cycles(4000.0),
    ))?;
    session.run(RunRequest::until(
        StopSet::new().with(Stop::Idle {
            quiet_cycles: trs80_core::CYCLES_PER_FRAME * 30,
        }),
        trs80_core::Machine::ms_to_cycles(8000.0),
    ))?;
    Ok(())
}

/// Answer the memory-size prompt and wait for BASIC.
///
/// The prompt is not the same on every ROM: Level II said `MEMORY SIZE?` until v1.3
/// shortened it to `MEM SIZE?`, Level I has no prompt at all, and the diagnostic ROM
/// never reaches BASIC. Waiting on `SIZE?` covers the two that ask, and racing it
/// against `READY` covers the one that does not.
pub(crate) fn boot_basic(session: &Session) -> Result<()> {
    let screen = |needle: &str| Stop::ScreenContains {
        rect: CellRect::FULL,
        needle: needle.into(),
    };
    session.run(RunRequest::until(
        StopSet::new().with(screen("SIZE?")).with(screen("READY")),
        trs80_core::Machine::ms_to_cycles(4000.0),
    ))?;
    let asked = session
        .screen_text(CellRect::FULL, TextEncoding::Ascii, false)
        .contains("SIZE?");
    if !asked {
        return Ok(());
    }
    let end = session.with(|c| {
        c.machine
            .type_text("\n", &TypingTiming::SAFE, trs80_core::InputSource::Script)
    });
    let now = session.with(|c| c.machine.cycles());
    session.run(RunRequest::for_cycles(end.saturating_sub(now) + 1000))?;
    session.run(RunRequest::until(
        StopSet::new().with(screen("READY")),
        trs80_core::Machine::ms_to_cycles(4000.0),
    ))?;
    Ok(())
}

/// Which loader an extension asks for, or why there is none.
///
/// One table, in `trs80-host`, shared with the window's drop handler and the media
/// library. This used to be a second copy of it here, held in step by a test that
/// hard-coded the answers a third time and could not see this function at all.
pub(crate) fn load_kind(path: &Path) -> Result<&'static str> {
    let media = trs80_host::Media::of_path(path);
    match (&media, media.load_kind(path)) {
        // A disk goes in a drive, not into memory.
        (trs80_host::Media::Disk, _) => bail!(
            "{}: that is a disk image. Put it in a drive with --disk0",
            path.display()
        ),
        (_, Some(kind)) => Ok(kind),
        // A `.bin` used to be treated as a tape, which meant it was put in the deck and
        // reported as "loaded" while doing nothing at all. Why a file cannot load is the
        // library's sentence, so the two cannot disagree.
        (other, None) => bail!(
            "{}: {}",
            path.display(),
            other.why_not().unwrap_or_default()
        ),
    }
}

/// Load one file into a booted machine, choosing how by its extension unless
/// told. Everything goes through the same dispatcher an agent uses, so
/// `--load prog.asm` and `trs80_file load kind:"asm"` cannot drift apart.
/// Returns what to print, and the entry point if the file had one.
pub(crate) fn load_file(
    agent: &mut Agent,
    path: &Path,
    forced: Option<&str>,
) -> Result<(String, Option<u16>)> {
    let kind = match forced {
        Some(k) => k,
        None => load_kind(path)?,
    };
    // A path typed on the command line means what the shell meant by it, whatever its
    // kind: relative to the working directory, `..` included. Sent to the agent as typed,
    // it was looked up under `--file-root` and refused for climbing out of it, while the
    // `.asm` beside it was read from here.
    let typed;
    let path = if path.is_absolute() {
        path
    } else {
        typed = std::env::current_dir()
            .context("finding the working directory")?
            .join(path);
        typed.as_path()
    };
    let mut req = trs80_agent::FileReq {
        op: "load".into(),
        kind: Some(kind.into()),
        ..Default::default()
    };
    // Tape goes in a deck by path; source is read here so a relative path means
    // what the shell meant by it.
    if kind == "asm" || kind == "bas" {
        req.source = Some(read_text(path)?);
        let out = agent.dispatch(trs80_agent::Request::Trs80File(req))?;
        return Ok((for_people(&out), out.entry()));
    }

    // The other four kinds are opened by the agent, and `Root::resolve` refuses an
    // absolute path — so `--load /somewhere/game.cas` failed, and failed even when
    // `--file-root` named that very directory. A file the user typed on their own
    // command line is not a sandbox escape: `--file-root` is there to confine what the
    // *model* can reach, and the window already takes this position for its own file
    // dialog. So the path, made absolute above, is loaded through an agent rooted at the
    // file's own parent, which is the trick `App::load_program` uses for the same reason.
    // The root is put back whichever way that goes: the next call is someone else's.
    let out = agent.file_at(path, req)?;
    Ok((for_people(&out), out.entry()))
}
