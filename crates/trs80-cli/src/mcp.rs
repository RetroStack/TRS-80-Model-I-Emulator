//! `trs80 mcp`: the Model Context Protocol server on stdin and stdout, with the window beside it if
//! asked.

use super::*;

#[derive(Args)]
pub(crate) struct McpArgs {
    #[command(flatten)]
    pub(crate) machine: MachineArgs,
    /// Also open the desktop window, so a person and the agent share one machine.
    #[arg(long)]
    pub(crate) gui: bool,
}

pub(crate) fn mcp(args: McpArgs) -> Result<()> {
    let session = args.machine.session()?;
    // The machine idles at the configured speed — authentic (1x) unless `--speed` said
    // otherwise — because that is what it was spawned at, and each of an agent's runs is
    // turbo-paced individually. Nothing here needs to touch the speed to get that.
    let roms = args.machine.roms()?;
    let mut agent = args.machine.agent(session.clone(), &roms)?;

    if args.gui {
        // The window must own the main thread on macOS, so the protocol server runs
        // beside it. Both hold a handle to the same machine.
        #[cfg(feature = "gui")]
        {
            let roms = args.machine.roms()?;
            let media = args.machine.media_library();
            std::thread::spawn(move || {
                let stdin = std::io::stdin();
                let stdout = std::io::stdout();
                // The window stays open after the client goes, so the protocol side says
                // why it stopped, on stderr with the rest of what a client's log needs.
                let _ = trs80_mcp::serve_logged(
                    &mut agent,
                    stdin.lock(),
                    stdout.lock(),
                    std::io::stderr(),
                );
            });
            // Seeded, but `None` for where to save: this window is a courtesy view onto
            // a process serving a model, and such a process has no business writing a
            // settings file into whatever directory it was launched in.
            let started = args.machine.effective_settings();
            // The window takes the session, so keep a handle for ending it: without
            // one, `--record` and `--serial-log` were lost when the window closed.
            let keep = session.clone();
            let out = trs80_gui::run(
                session,
                roms,
                media,
                started,
                trs80_gui::SaveTo::Off(
                    "it is the window beside `trs80 mcp`, which keeps no settings".into(),
                ),
                kept(&args.machine),
                long_version(),
            )
            .map_err(window_failed);
            end_session(&as_closed(&args.machine, &out), &keep);
            return out.map(|_| ());
        }
        #[cfg(not(feature = "gui"))]
        bail!("this binary was built without the `gui` feature");
    }

    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    // Stderr is the stream an MCP client keeps as the server's log.
    let served =
        trs80_mcp::serve_logged(&mut agent, stdin.lock(), stdout.lock(), std::io::stderr());
    end_session(&args.machine, &session);
    served?;
    Ok(())
}
