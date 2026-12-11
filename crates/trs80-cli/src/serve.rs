//! `trs80 serve`: the machine behind a web page, and the link that opens it.

use super::*;

#[derive(Args)]
#[command(after_help = "Examples:
  trs80 serve                              the screen at http://127.0.0.1:8080
  trs80 serve --allow-upload               and accept files from the page
  trs80 serve --bind 0.0.0.0:8080          other computers too, each with the printed token")]
pub(crate) struct ServeArgs {
    #[command(flatten)]
    pub(crate) machine: MachineArgs,
    /// Address to listen on.
    #[arg(long, default_value = "127.0.0.1:8080")]
    pub(crate) bind: String,
    /// Skip the MEM SIZE prompt; leave the machine at cold start.
    #[arg(long)]
    pub(crate) no_boot: bool,
    /// Accept files sent from the browser page, and offer them beside the media library.
    ///
    /// Off by default: this is the only thing the server does that writes to your
    /// filesystem. An upload always needs this run's token, even on loopback — unlike
    /// every other route, which loopback alone is enough for.
    #[arg(long)]
    pub(crate) allow_upload: bool,
    /// Where uploads are written. On its own, uploads come from this machine only; with
    /// `--allow-upload`, from the page wherever it is opened.
    ///
    /// Without it they go to a directory under the system temp dir, emptied at the
    /// start of every run — an upload is a thing you are doing now, not a collection.
    #[arg(long, value_name = "DIR")]
    pub(crate) upload_dir: Option<PathBuf>,
    /// Say each request on stderr: method, path, status, and why for a refusal. Never a
    /// token or a body. The screen and tool calls, which the page polls, only when they fail.
    #[arg(long)]
    pub(crate) log_requests: bool,
}

impl ServeArgs {
    /// Whether an upload may come from off this machine: `--allow-upload` alone says so.
    /// `--upload-dir` on its own takes uploads from loopback only; with both they come from
    /// the page wherever it is opened. It read as true whenever uploads were on at all, so the
    /// refusal the server has for off-loopback uploads could never be given.
    pub(crate) fn remote_uploads(&self) -> bool {
        self.allow_upload
    }
}

pub(crate) fn serve(args: ServeArgs) -> Result<()> {
    let session = args.machine.session()?;
    if !args.no_boot {
        let was = session.with(|c| c.speed());
        session.set_speed(Speed::Unthrottled);
        boot(&session)?;
        session.set_speed(was);
    }
    let listener = std::net::TcpListener::bind(&args.bind).with_context(|| {
        format!(
            "binding {}; pass --bind with another address or port",
            args.bind
        )
    })?;
    let addr = listener.local_addr()?;
    let keep = session.clone();

    // Uploads, when asked for. The directory joins the media search path rather than
    // being reachable by a route of its own: a file that arrives is then offered by the
    // same picker as everything else, and loaded by the same audited call.
    let uploads = match (args.allow_upload, &args.upload_dir) {
        (_, Some(dir)) => Some(
            trs80_http::UploadDir::at(dir)
                .with_context(|| format!("upload directory {}", dir.display()))?,
        ),
        (true, None) => Some(trs80_http::UploadDir::scratch().context("upload directory")?),
        (false, None) => None,
    };

    // The agent is built here, not inside the server, because this is where
    // `--file-root` is known. The server used to build its own and reach the working
    // directory instead — while the banner below printed the root the user asked for.
    let mut agent = args.machine.agent(session, &args.machine.roms()?)?;
    if let Some(up) = &uploads {
        let library = args
            .machine
            .agent_media_library()
            .unwrap_or_default()
            .with_dir(up.path());
        agent = agent.with_media(library);
    }
    let mut server = trs80_http::Server::with_agent(agent);
    if args.log_requests {
        server = server.with_log(|line| eprintln!("trs80: {line}"));
    }
    if let Some(up) = uploads {
        println!("uploads are written to {}", up.path().display());
        server = server.with_uploads(up, args.remote_uploads());
    }
    // Off-loopback, the token is the only way in — and the server must not hand it out
    // itself, or the gate means nothing. So it is printed here, and the URL carries it:
    // the operator copies a link that works, rather than being told a header to set by
    // hand in a browser that cannot set one.
    if !server.has_token() {
        eprintln!(
            "trs80: there was no randomness for an access token, so only loopback requests \
             are answered and uploads from elsewhere are refused"
        );
    }
    if addr.ip().is_loopback() {
        println!("{}", link_line(addr, None));
    } else {
        println!("{}", link_line(addr, Some(server.token())));
        eprintln!(
            "trs80: {} is not loopback — anyone with that link can drive this machine \
             and read and write files under {}.",
            addr.ip(),
            args.machine.root()?.path().display(),
        );
        eprintln!(
            "trs80: the link is plain http, so the token and every keystroke cross the network \
             unencrypted. Use it on a network you trust, or leave serve on loopback and reach it \
             through an SSH tunnel (ssh -L {port}:127.0.0.1:{port} this-machine).",
            port = addr.port(),
        );
        let into = server
            .uploads_path()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        if args.remote_uploads() {
            eprintln!("trs80: uploads are on, so they can also write files into {into}.");
        } else if args.upload_dir.is_some() {
            eprintln!(
                "trs80: uploads into {into} are taken from this machine only; \
                 --allow-upload takes them from anywhere the page is opened."
            );
        }
    }
    eprintln!("trs80: Ctrl-C stops the server and ends the session");
    // The server runs until Ctrl-C or SIGTERM, and then the session ends like any other.
    // Nothing caught either before, so the process died in the accept loop and the
    // teardown after it never ran: `--save-disks`, `--record` and `--serial-log` did
    // nothing. A second signal leaves at once, for a teardown that is stuck.
    let stop = server.stopper(&listener)?;
    let mut asked = false;
    let caught = ctrlc::set_handler(move || {
        if asked {
            std::process::exit(130);
        }
        asked = true;
        eprintln!("trs80: ending the session; press Ctrl-C again to leave without saving");
        stop.stop();
    });
    if let Err(e) = caught {
        eprintln!(
            "trs80: cannot catch Ctrl-C ({e}), so stopping this server will not save what \
             --save-disks, --record or --serial-log ask for"
        );
    }
    let served = server.serve(listener);
    end_session(&args.machine, &keep);
    served?;
    Ok(())
}

/// The line `serve` prints for its address: a link that works when pasted. A wildcard bind,
/// `0.0.0.0` or `::`, is no address a browser can open, so its line says what goes there.
pub(crate) fn link_line(addr: std::net::SocketAddr, token: Option<&str>) -> String {
    // An empty token is none: a run whose randomness failed has no link that works.
    let link = match token.filter(|t| !t.is_empty()) {
        Some(t) => format!("http://{addr}/?token={t}"),
        None => format!("http://{addr}"),
    };
    let swap = if addr.ip().is_unspecified() {
        format!(" (put this machine's address in place of {})", addr.ip())
    } else {
        String::new()
    };
    format!("{link} — live screen and POST /tool{swap}")
}
