//! A small HTTP front-end: the same tool dispatcher as MCP and the CLI, plus a live
//! view of the screen in a browser.
//!
//! Written against the standard library rather than a web framework. The surface is
//! six routes and the machine already has a thread of its own, so a thread per
//! connection is the right shape and costs nothing in dependencies.
//!
//! | route | |
//! |---|---|
//! | `GET /` | a page that polls the screen and renders it |
//! | `GET /screen.png` | the current screen as a PNG |
//! | `GET /screen.txt` | the current screen as text |
//! | `GET /version` | which build is answering |
//! | `POST /tool` | one tool call, JSON in and JSON out |
//! | `POST /upload` | a file from the page, into the upload folder, when uploads are on |

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use trs80_agent::{encode, Agent, Body};
use trs80_core::{CellRect, Roms, TextEncoding};
use trs80_host::{diag, Session};

/// Largest request body accepted. A tool call is a few hundred bytes of JSON; a
/// megabyte is generous and still small enough that claiming it costs nothing.
const MAX_BODY: usize = 1 << 20;
/// Most header lines read before giving up on finding the blank one.
const MAX_HEADERS: usize = 100;
/// Longest single request or header line. `MAX_HEADERS` bounds how many lines are read
/// and this bounds how long one may be: without it a peer sending one line and never a
/// newline grows a `String` until the allocator gives up, and an allocation failure is an
/// abort that takes the machine thread with it. Measured before the cap: a single 150 MB
/// header line took this process from 4.6 MB resident to 157 MB, before any auth check.
const MAX_LINE: u64 = 8 << 10;
/// The most connections answered at once. Each takes a thread before anything checks who it
/// is from, so with no limit anyone who could reach the port could open threads until the
/// process could make no more. The bundled page holds two or three; a script, a few more.
const MAX_CONNECTIONS: usize = 64;
/// How long a request's head — its request line and headers — may take to arrive, all told.
/// The read timeout below is per read, and a peer sending a line now and then never trips it.
const HEAD_TIME: Duration = Duration::from_secs(10);
/// How long any one read or write may wait once the head is in.
const IO_TIME: Duration = Duration::from_secs(30);
/// What a request that panicked is told. The panic itself is on stderr; the usual cause is the
/// machine thread having gone, after which every call that reads the machine panics.
const STOPPED: &str =
    "internal error: the emulated machine stopped; restart the server (details on stderr)";

pub mod upload;
pub use upload::{UploadDir, MAX_UPLOAD};

const PAGE: &str = include_str!("view.html");
/// Lowercase, for the same reason `TOKEN_HEADER` is.
const FILENAME_HEADER: &str = "x-trs80-filename:";
/// Lowercase, because header names are matched case-insensitively.
const TOKEN_HEADER: &str = "x-trs80-token:";

/// A token for this run, from the operating system's randomness.
///
/// Hashes seeded once per thread and then incremented would be correlated between
/// calls, which is not a property to build an access check on.
fn mint_token() -> String {
    let mut bytes = [0u8; 16];
    // Empty means "there is no token", which `may_call` treats as refusing every
    // off-loopback call. It must never mean "the token is the empty string", or a caller
    // sending no header at all would match it.
    if getrandom::fill(&mut bytes).is_err() {
        return String::new();
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether a request is local: it came from this machine, and it names this machine.
///
/// Both halves, and the first is the one that holds. The `Host` header is written by the
/// client, so on its own it proved nothing: a LAN peer of `serve --bind 0.0.0.0` that sent
/// `Host: 127.0.0.1` was let through with no token. The peer's address comes from the kernel.
/// The `Host` half stays because it is the DNS-rebinding defence: a page rebound to
/// 127.0.0.1 arrives from loopback but still names its own domain.
///
/// A local proxy or port-forwarder in front of this server makes everything it carries
/// arrive from loopback, and so counts as local; the README says so.
fn is_local(peer: Option<IpAddr>, host: &str) -> bool {
    peer.is_some_and(|ip| ip.to_canonical().is_loopback()) && is_loopback(host)
}

/// Whether a `Host` header names the loopback interface.
///
/// Fails closed: anything not recognised is treated as remote.
fn is_loopback(host: &str) -> bool {
    // Strip a trailing `:port` without cutting into a bare IPv6 literal.
    let name = match host.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()) => h,
        _ => host,
    };
    let name = name.trim_start_matches('[').trim_end_matches(']');
    name.eq_ignore_ascii_case("localhost")
        || name
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

pub struct Server {
    agent: Arc<Mutex<Agent>>,
    /// Minted per run and handed to the page this server serves, so a caller that did
    /// not get it from us cannot drive the machine. See [`Server::may_call`].
    token: String,
    /// Where `POST /upload` writes, when uploads are turned on at all.
    ///
    /// `None` is the default: this is the only route that puts bytes on the operator's
    /// filesystem, so it exists only when someone asked for it.
    uploads: Option<UploadDir>,
    /// Whether an upload may arrive from anywhere but loopback.
    ///
    /// `--bind 0.0.0.0` is already deliberate, and this keeps its meaning from silently
    /// growing from "drive this machine" to "write files here".
    remote_uploads: bool,
    /// Set by a [`Stop`] to end [`Server::serve`].
    stopping: Arc<AtomicBool>,
    /// Connections being answered now, against [`MAX_CONNECTIONS`].
    open: Arc<AtomicUsize>,
    /// How long a request's head may take; [`HEAD_TIME`] but for tests.
    head_time: Duration,
    /// Where each answered request is told, when the operator asked: method, path, status,
    /// and why for a refusal. Never a query, a header or a body, which is where tokens ride.
    log: Option<LogSink>,
}

/// Where [`Server::with_log`] tells each request.
type LogSink = Box<dyn Fn(&str) + Send + Sync>;

thread_local! {
    /// What this connection asked and was answered, for the request log. Each connection has
    /// a thread of its own, so this is that connection's.
    static ASKED: std::cell::RefCell<(String, String)> = const {
        std::cell::RefCell::new((String::new(), String::new()))
    };
    static ANSWERED: std::cell::RefCell<(u16, String)> = const {
        std::cell::RefCell::new((0, String::new()))
    };
}

/// One of the [`MAX_CONNECTIONS`] places, given back when the connection's thread ends.
struct Slot(Arc<AtomicUsize>);

impl Slot {
    fn take(open: &Arc<AtomicUsize>) -> Option<Slot> {
        if open.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            open.fetch_sub(1, Ordering::SeqCst);
            return None;
        }
        Some(Slot(Arc::clone(open)))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The socket a request is read from, with the time by which its head must be in.
///
/// Each read is given only what is left of that time, so a head trickling in a byte or a
/// line at a time is cut off when the time is up, not thirty seconds after the last byte.
struct Timed {
    stream: TcpStream,
    until: Option<Instant>,
}

impl Read for Timed {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if let Some(until) = self.until {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "the request head took too long",
                ));
            }
            self.stream.set_read_timeout(Some(left))?;
        }
        self.stream.read(buf)
    }
}

/// Whether this is the first accept failure of its kind, which is the one worth reporting:
/// out of file descriptors, `accept` fails at once and again on every turn of the loop.
fn first_of_its_kind(
    seen: &mut std::collections::HashSet<std::io::ErrorKind>,
    kind: std::io::ErrorKind,
) -> bool {
    seen.insert(kind)
}

/// Ends a running [`Server::serve`] from another thread, such as a signal handler.
///
/// `serve` used to loop for as long as the process lived, so nothing written after it ran:
/// `trs80 serve` never wrote a disk back or saved a recording, whatever its flags said.
#[derive(Clone)]
pub struct Stop {
    flag: Arc<AtomicBool>,
    /// Where to connect to wake an `accept` that is waiting for a client.
    wake: SocketAddr,
}

impl Stop {
    /// Stop accepting. `serve` returns once the connection that wakes it arrives;
    /// requests already being answered finish on their own threads.
    pub fn stop(&self) {
        self.flag.store(true, Ordering::SeqCst);
        // `accept` blocks until someone connects, so connect.
        let _ = TcpStream::connect_timeout(&self.wake, std::time::Duration::from_secs(1));
    }
}

/// The address that reaches a listener bound to `addr`.
///
/// A listener on every interface (`0.0.0.0`, `::`) is reached through loopback:
/// connecting to the unspecified address works on some systems and not on others.
fn wake_addr(mut addr: SocketAddr) -> SocketAddr {
    if addr.ip().is_unspecified() {
        addr.set_ip(match addr.ip() {
            IpAddr::V4(_) => Ipv4Addr::LOCALHOST.into(),
            IpAddr::V6(_) => Ipv6Addr::LOCALHOST.into(),
        });
    }
    addr
}

impl Server {
    /// A server over an agent the caller has already configured.
    ///
    /// The caller builds the agent because the caller is the only one that knows where
    /// the file tool may reach. Building one here meant `trs80 serve` silently used the
    /// working directory and ignored `--file-root` — the one front end that did.
    pub fn with_agent(agent: Agent) -> Self {
        // One `Agent`, and everything goes through it. The two screen routes used to
        // rebuild the picture from a `Session` and a `CharGen` of their own, though the
        // agent already held both and produced identical bytes.
        Server {
            agent: Arc::new(Mutex::new(agent)),
            token: mint_token(),
            uploads: None,
            remote_uploads: false,
            stopping: Arc::new(AtomicBool::new(false)),
            open: Arc::new(AtomicUsize::new(0)),
            head_time: HEAD_TIME,
            log: None,
        }
    }

    /// A shorter time for a request's head, so a test need not wait ten seconds.
    #[cfg(test)]
    fn with_head_time(mut self, head_time: Duration) -> Self {
        self.head_time = head_time;
        self
    }

    /// The agent, even after a request panicked while holding it. Every later request used
    /// to panic on the poisoned lock and close without a reply.
    fn agent(&self) -> MutexGuard<'_, Agent> {
        self.agent.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A handle that ends [`Server::serve`] on `listener` when told to.
    pub fn stopper(&self, listener: &TcpListener) -> std::io::Result<Stop> {
        Ok(Stop {
            flag: Arc::clone(&self.stopping),
            wake: wake_addr(listener.local_addr()?),
        })
    }

    /// Where uploads land, if they are on.
    pub fn uploads_path(&self) -> Option<&std::path::Path> {
        self.uploads.as_ref().map(|u| u.path())
    }

    /// Accept files at `POST /upload`, writing them into `dir`.
    ///
    /// `remote` additionally allows an upload from off loopback; without it such a
    /// request is refused and names the flag that would permit it.
    /// Tell `sink` about every request answered: method, path, status, and why for a
    /// refusal. Off unless asked for. The screen and `/tool`, which the page asks for several
    /// times a second, are told only when they fail, or they would bury everything else.
    /// `trs80 serve --log-requests`.
    pub fn with_log(mut self, sink: impl Fn(&str) + Send + Sync + 'static) -> Self {
        self.log = Some(Box::new(sink));
        self
    }

    pub fn with_uploads(mut self, dir: UploadDir, remote: bool) -> Self {
        self.uploads = Some(dir);
        self.remote_uploads = remote;
        self
    }

    /// A server over the working directory, for a caller with no opinion.
    ///
    /// Only the tests and the README's example call it: `trs80 serve` builds its agent, root and
    /// media library itself and hands them to [`Server::with_agent`].
    pub fn new(session: Session, roms: &Roms) -> Result<Self, trs80_agent::ToolError> {
        Ok(Server::with_agent(Agent::new(session, roms)?))
    }

    /// The token this run's page carries. A caller reaching the server by any name but
    /// loopback must present it on `/tool`.
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Whether this run has a token: not when the randomness source failed, which leaves
    /// off-loopback calls and uploads refused.
    pub fn has_token(&self) -> bool {
        !self.token.is_empty()
    }

    /// Whether a request may see this machine at all.
    ///
    /// Every route is gated on this, not just `POST /tool`. `GET /` used to be open,
    /// which defeated the whole scheme: the page it serves carries the token, so anyone
    /// who could reach the socket could fetch it and then make tool calls with it. And
    /// `/screen.txt` and `/screen.png` were open too, handing out a live picture of the
    /// machine to any peer that asked.
    ///
    /// The token is accepted from the query string as well as the header because an
    /// `<img>` tag cannot send a header — the page's own picture requests are plain
    /// GETs the browser makes, so a header-only gate would refuse every frame.
    fn may_view(&self, peer: Option<IpAddr>, host: &str, token: &str) -> Result<(), String> {
        // `self.token` is empty only when the randomness source failed. An absent
        // header is also empty, so comparing the two would make that case *allow*
        // everything — the token has to be checked for existence separately, or the
        // failure of the entropy source becomes the removal of the check.
        if !is_local(peer, host) && (self.token.is_empty() || token != self.token) {
            // The Host it refused, quoted, and the token link only for a run that printed
            // one: a loopback run prints none, and a proxy that rewrites Host sent people to
            // look for it.
            return Err(format!(
                "Host {:?} is not loopback, and this server answers loopback only: reach it at \
                 127.0.0.1 or localhost, or with the ?token= link it printed at startup, if it \
                 printed one",
                host.chars().take(100).collect::<String>()
            ));
        }
        Ok(())
    }

    /// Whether a `POST /tool` may proceed.
    ///
    /// The `Host` header is the name the *client* used, and that is the thing DNS
    /// rebinding controls: a page served from `attacker.example`, whose DNS is rebound
    /// to 127.0.0.1, reaches this socket — but the browser still sends
    /// `Host: attacker.example`, and its `Origin` matches that same name. Comparing the
    /// two therefore proves nothing, which is what the previous check did.
    ///
    /// So loopback is established from `Host` itself. Requests arriving under any other
    /// name — a rebound domain, or a LAN peer when the user deliberately bound a public
    /// interface — must carry this run's token instead, which only the page we served
    /// has. The `Origin` check still runs on top, to keep another page on the same host
    /// from posting here.
    fn may_call(
        &self,
        peer: Option<IpAddr>,
        host: &str,
        origin: &str,
        token: &str,
    ) -> Result<(), String> {
        self.may_view(peer, host, token)?;
        if !origin.is_empty()
            && origin != format!("http://{host}")
            && origin != format!("https://{host}")
        {
            return Err("cross-origin POST refused".to_string());
        }
        Ok(())
    }

    /// Serve until the listener is closed or a [`Stop`] says so. One thread per
    /// connection, at most 64 of them.
    ///
    /// A tool call holds the agent for as long as it runs — ten seconds of emulated time by
    /// default, longer if the call asks — and every other request that needs the agent,
    /// screen reads included, waits for it.
    pub fn serve(self, listener: TcpListener) -> std::io::Result<()> {
        let me = Arc::new(self);
        let mut seen = std::collections::HashSet::new();
        for stream in listener.incoming() {
            // Before anything else: the connection that woke this loop is the stop's own,
            // not a client to answer.
            if me.stopping.load(Ordering::SeqCst) {
                break;
            }
            let stream = match stream {
                Ok(stream) => stream,
                Err(e) => {
                    // Retried at once, a failure that repeats — no file descriptors left —
                    // spun a core with nothing said. Said once, and slowed down.
                    if first_of_its_kind(&mut seen, e.kind()) {
                        diag::warn(format!("serve: cannot accept a connection: {e}"));
                    }
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
            };
            // Over the cap, closed unanswered: dropping it is the close.
            let Some(slot) = Slot::take(&me.open) else {
                diag::debug(|| "http connection closed: too many open at once");
                continue;
            };
            // A connection that opens and then says nothing would otherwise hold its
            // thread for as long as it liked. The thread-per-connection shape is
            // deliberate (see the module header); an idle one costing nothing is not.
            let _ = stream.set_read_timeout(Some(IO_TIME));
            let _ = stream.set_write_timeout(Some(IO_TIME));
            let me = Arc::clone(&me);
            // `thread::spawn` panics when no thread can be made, which ended `serve` and
            // skipped everything after it, disk write-back included. A connection that
            // cannot have a thread is closed instead: the failed spawn drops it.
            let spawned = std::thread::Builder::new()
                .name("trs80-http".into())
                .spawn(move || {
                    let _slot = slot;
                    me.answer(stream);
                });
            if let Err(e) = spawned {
                diag::warn(format!(
                    "serve: cannot start a thread for a connection: {e}"
                ));
            }
        }
        Ok(())
    }

    /// Answer one connection, and say so with a 500 if answering it panicked.
    fn answer(&self, stream: TcpStream) {
        let spare = stream.try_clone().ok();
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.handle(stream)));
        let mut ended = None;
        match ran {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                diag::debug(|| format!("http connection ended: {e}"));
                ended = Some(e.to_string());
            }
            Err(_) => {
                if let Some(mut s) = spare {
                    let _ = reply(&mut s, 500, "text/plain; charset=utf-8", STOPPED.as_bytes());
                }
            }
        }
        if let Some(log) = &self.log {
            let (method, path) = ASKED.with(|a| a.borrow().clone());
            let (status, why) = ANSWERED.with(|a| a.borrow().clone());
            // The page asks for these several times a second, so they are told when they fail.
            let polled =
                status < 400 && matches!(path.as_str(), "/screen.png" | "/screen.txt" | "/tool");
            match (status, ended) {
                (0, Some(e)) if !method.is_empty() => {
                    log(&format!("http {method} {path} unanswered: {e}"))
                }
                (0, _) => {}
                _ if polled => {}
                (_, _) if why.is_empty() => log(&format!("http {method} {path} {status}")),
                (_, _) => log(&format!("http {method} {path} {status}: {why}")),
            }
        }
    }

    fn handle(&self, mut stream: TcpStream) -> std::io::Result<()> {
        let mut reader = BufReader::new(Timed {
            stream: stream.try_clone()?,
            until: Some(Instant::now() + self.head_time),
        });
        let head = read_head(&mut reader, &stream)?;
        // The head's deadline stands until a route lets the request in (`allowed`), so a
        // refused body drained below is bounded by it too.
        let (method, path, len) = (head.method.as_str(), head.path.as_str(), head.len);

        // A length that cannot be read leaves no way to tell where the body ends, so nothing
        // is read: refused, and the connection closed.
        if head.bad_len {
            return refuse(&mut stream, 400, b"Content-Length is not a number");
        }

        // An over-large claim is refused before anything reads it, and before the access
        // gate below, which would otherwise have to drain it in order to answer. The cap
        // is per route rather than global: an upload carries a disk image, and `/tool`
        // has no business accepting one.
        let cap = if path == "/upload" {
            MAX_UPLOAD
        } else {
            MAX_BODY
        };
        if len > cap {
            // An upload says what its limit is, as the page can repeat it.
            let why = if path == "/upload" {
                upload::UploadError::TooLarge.to_string()
            } else {
                format!(
                    "body too large: a call may be at most {} MB",
                    MAX_BODY >> 20
                )
            };
            return refuse(&mut stream, 413, why.as_bytes());
        }
        // Chunked bodies are parsed nowhere here, and `Content-Length` is absent from
        // one — so a chunked upload would read zero bytes, write an empty file and
        // report success. Refuse it rather than accept it wrongly.
        if head.chunked {
            return refuse(
                &mut stream,
                411,
                b"send a Content-Length; chunked is not read here",
            );
        }
        // And an upload with no length at all would write an empty file the same way.
        if method == "POST" && path == "/upload" && !head.has_len {
            return refuse(&mut stream, 411, b"an upload needs a Content-Length");
        }

        // Before the route: every one of these reveals or drives the machine.
        if let Err(why) = self.may_view(head.peer, &head.host, &head.token) {
            return drain_and_refuse(&mut stream, (&mut reader).take(len as u64), 403, &why);
        }

        match (method, path) {
            ("GET", "/") => self.page(&mut stream),
            ("GET", "/version") => self.version(&mut stream),
            ("GET", "/screen.txt") => self.screen_txt(&mut stream),
            ("GET", "/screen.png") => self.screen_png(&mut stream),
            ("POST", "/tool") => self.tool(&mut stream, &mut reader, &head),
            ("POST", "/upload") => self.upload(&mut stream, &mut reader, &head),
            _ => reply(&mut stream, 404, "text/plain", b"not found"),
        }
    }

    /// `GET /`: the page, with this run's token, the upload limit and the typeable keys written
    /// into it.
    fn page(&self, stream: &mut TcpStream) -> std::io::Result<()> {
        reply(
            stream,
            200,
            "text/html; charset=utf-8",
            PAGE.replace("{{TOKEN}}", &self.token)
                .replace("{{MAX_UPLOAD}}", &MAX_UPLOAD.to_string())
                .replace("{{TYPEABLE}}", &js_string(trs80_core::Key::typeable()))
                .as_bytes(),
        )
    }

    /// `GET /version`: which build is answering, for someone chasing a page that says
    /// "disconnected". Behind the same check as the rest: it says what this machine runs.
    fn version(&self, stream: &mut TcpStream) -> std::io::Result<()> {
        reply(
            stream,
            200,
            "application/json",
            serde_json::json!({"name": "trs80", "version": env!("CARGO_PKG_VERSION")})
                .to_string()
                .as_bytes(),
        )
    }

    /// `GET /screen.txt`: the screen as text.
    fn screen_txt(&self, stream: &mut TcpStream) -> std::io::Result<()> {
        let text = self
            .agent()
            .session
            .screen_text(CellRect::FULL, TextEncoding::Unicode, false);
        reply(stream, 200, "text/plain; charset=utf-8", text.as_bytes())
    }

    /// `GET /screen.png`: the screen as a picture, at twice its size.
    fn screen_png(&self, stream: &mut TcpStream) -> std::io::Result<()> {
        let bmp = self.agent().screen_bitmap(CellRect::FULL);
        match encode::png(&bmp, 2) {
            Ok(png) => reply(stream, 200, "image/png", &png),
            Err(e) => reply(stream, 500, "text/plain", e.to_string().as_bytes()),
        }
    }

    /// `POST /tool`: one agent call, answered as JSON.
    fn tool(
        &self,
        stream: &mut TcpStream,
        reader: &mut BufReader<Timed>,
        head: &Head,
    ) -> std::io::Result<()> {
        let len = head.len;
        // A tool call drives the real machine and reads and writes files, so who
        // is allowed to make one is decided before the body is even read.
        // Host and token were settled before the route; this adds the
        // `Origin` check, which only applies to a browser POST.
        if let Err(why) = self.may_call(head.peer, &head.host, &head.origin, &head.token) {
            return drain_and_refuse(stream, (&mut *reader).take(len as u64), 403, &why);
        }
        allowed(reader)?;
        let mut body = vec![0u8; len];
        reader.read_exact(&mut body)?;
        let text = String::from_utf8_lossy(&body).to_string();
        let out = {
            let mut agent = self.agent();
            match agent.dispatch_json(&text) {
                Ok(r) => {
                    let body = match &r.body {
                        Body::Text(t) => serde_json::json!({"text": t}),
                        Body::Image { mime, base64 } => {
                            serde_json::json!({"image": base64, "mime": mime})
                        }
                        Body::Empty => serde_json::json!({}),
                    };
                    let mut out = serde_json::json!({"header": r.header, "body": body});
                    // Structured values travel alongside the prose rather
                    // than instead of it, so a client can read either.
                    if let Some(data) = r.data {
                        out["data"] = data;
                    }
                    out
                }
                Err(e) => serde_json::json!({"error": e.to_string()}),
            }
        };
        reply(stream, 200, "application/json", out.to_string().as_bytes())
    }

    /// `POST /upload`: a file into the uploads folder, behind the token on every address.
    fn upload(
        &self,
        stream: &mut TcpStream,
        reader: &mut BufReader<Timed>,
        head: &Head,
    ) -> std::io::Result<()> {
        let len = head.len;
        let Some(uploads) = &self.uploads else {
            return drain_and_refuse(
                stream,
                (&mut *reader).take(len as u64),
                403,
                "this server was not started with uploads. Restart it with \
                     `trs80 serve --allow-upload`",
            );
        };
        // Unlike every other route, loopback is not enough. `may_view` lets any
        // loopback request through with no token, which for reading a screen is
        // the accepted model and for writing a file is not: it would let any
        // process on this machine put bytes on the disk.
        if self.token.is_empty() || head.token != self.token {
            return drain_and_refuse(
                stream,
                (&mut *reader).take(len as u64),
                403,
                "an upload needs this run's token, even on loopback",
            );
        }
        if let Err(why) = self.may_call(head.peer, &head.host, &head.origin, &head.token) {
            return drain_and_refuse(stream, (&mut *reader).take(len as u64), 403, &why);
        }
        if !is_local(head.peer, &head.host) && !self.remote_uploads {
            return drain_and_refuse(
                stream,
                (&mut *reader).take(len as u64),
                403,
                "uploads from off loopback need `trs80 serve --allow-upload`",
            );
        }
        allowed(reader)?;
        let mut body = (&mut *reader).take(len as u64);
        match uploads.accept(&head.filename, len, &mut body) {
            Ok(path) => {
                // Always said: it is the one thing this server writes to disk.
                let from = head.peer.map(|ip| ip.to_string()).unwrap_or_default();
                diag::warn(format!(
                    "serve: saved {} ({len} bytes) from {from}",
                    path.display()
                ));
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
                    .to_string();
                reply(
                    stream,
                    200,
                    "application/json",
                    serde_json::json!({ "name": name }).to_string().as_bytes(),
                )
            }
            Err(e) => {
                // Whatever was not read is drained, as for every refusal.
                let code = match e {
                    upload::UploadError::TooLarge | upload::UploadError::Spent => 413,
                    upload::UploadError::Exists => 409,
                    _ => 400,
                };
                drain_and_refuse(stream, body, code, &e.to_string())
            }
        }
    }
}

/// A request's line and headers, as `handle` reads them before any route.
struct Head {
    method: String,
    /// The route. The query is not part of it.
    path: String,
    /// Who is asking, from the kernel rather than from anything the request says.
    peer: Option<IpAddr>,
    /// What `Content-Length` claims. Absent and unreadable are told apart from zero: read as 0,
    /// either made an empty file of an upload and reported success, and gave `/tool` an empty
    /// body.
    len: usize,
    has_len: bool,
    bad_len: bool,
    /// With `host`, what says whether a browser POST came from our own page or someone else's.
    origin: String,
    host: String,
    /// This run's token, from its header, or else from the query string.
    token: String,
    filename: String,
    chunked: bool,
}

/// Read the request line and the headers, within the head's deadline.
fn read_head(reader: &mut BufReader<Timed>, stream: &TcpStream) -> std::io::Result<Head> {
    let mut line = String::new();
    (&mut *reader).take(MAX_LINE).read_line(&mut line)?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("/");
    // The query is not part of the route. Matching the raw target meant
    // `/screen.png?1730000000000` reached the 404 arm — and that is exactly what
    // the bundled page requests, cache-busting every frame, so its picture had
    // never once loaded.
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let path = path.to_string();
    // For the request log: the route, never the query, which is where the token rides.
    ASKED.with(|a| *a.borrow_mut() = (diag::clean(&method), diag::clean(&path)));
    // Who is asking, from the kernel rather than from anything the request says.
    let peer = stream.peer_addr().ok().map(|a| a.ip());
    // Not the two the page polls several times a second, which would bury everything
    // else; and never the query, which is where the run token rides.
    if !matches!(path.as_str(), "/screen.png" | "/screen.txt") {
        trs80_host::diag::debug(|| {
            let (method, path) = (diag::clean(&method), diag::clean(&path));
            let from = peer.map(|ip| ip.to_string()).unwrap_or_default();
            format!("http {method} {path} from {from}")
        });
    }

    // Bounded in count as well as in what is read: a peer that never sends a blank line
    // would otherwise keep this thread reading for as long as it cared to.
    let mut len = 0usize;
    let mut has_len = false;
    let mut bad_len = false;
    let mut origin = String::new();
    let mut host = String::new();
    let mut token = String::new();
    let mut filename = String::new();
    let mut chunked = false;
    for _ in 0..MAX_HEADERS {
        let mut h = String::new();
        if (&mut *reader).take(MAX_LINE).read_line(&mut h)? == 0 || h.trim().is_empty() {
            break;
        }
        let lower = h.to_ascii_lowercase();
        if let Some(v) = lower.strip_prefix("content-length:") {
            match v.trim().parse() {
                Ok(n) => {
                    len = n;
                    has_len = true;
                }
                Err(_) => bad_len = true,
            }
        } else if let Some(v) = lower.strip_prefix("origin:") {
            origin = v.trim().to_string();
        } else if let Some(v) = lower.strip_prefix("host:") {
            host = v.trim().to_string();
        } else if lower.starts_with(TOKEN_HEADER) {
            // Not lowercased: the value is compared byte for byte.
            token = h[TOKEN_HEADER.len()..].trim().to_string();
        } else if lower.starts_with(FILENAME_HEADER) {
            filename = h[FILENAME_HEADER.len()..].trim().to_string();
        } else if let Some(v) = lower.strip_prefix("transfer-encoding:") {
            chunked = v.trim().eq_ignore_ascii_case("chunked");
        }
    }
    // A header if the caller can set one, the query string if it cannot. The header
    // wins so that a page carrying both is not weakened by a stale URL.
    if token.is_empty() {
        token = query_token(query);
    }
    Ok(Head {
        method,
        path,
        peer,
        len,
        has_len,
        bad_len,
        origin,
        host,
        token,
        filename,
        chunked,
    })
}

/// Let a request that passed every check send its body at its own pace: only the per-read
/// timeout from here on.
///
/// Until then the head's deadline stands, over the drain of a refused body as well. A refusal
/// drains first, so the explanation is not lost to a reset, and under the per-read timeout a
/// peer refused at the door could trickle a claimed body and keep a connection as long as it
/// liked — enough of them used up the connection cap for everyone.
fn allowed(reader: &mut BufReader<Timed>) -> std::io::Result<()> {
    reader.get_mut().until = None;
    reader.get_ref().stream.set_read_timeout(Some(IO_TIME))
}

/// `token` from a query string, if it is there.
///
/// Deliberately tiny: this is not a general query parser, and the only key it knows is
/// the one that has to survive an `<img src>` the browser builds itself.
fn query_token(query: &str) -> String {
    query
        .split('&')
        .find_map(|kv| kv.strip_prefix("token="))
        .unwrap_or("")
        .to_string()
}

/// Reply to a request that is being turned away.
///
/// Same bytes as [`reply`], named separately so a refusal reads as one at the call site.
/// It does not drain: the two callers do that themselves, because only they know how
/// much body the request claimed and whether it is safe to read — the 413 gate runs
/// first precisely so that an unbounded claim is refused without being read at all.
/// Bytes as the inside of a single-quoted script string. `<` is escaped too, so nothing in
/// it can close the `<script>` it sits in.
fn js_string(bytes: impl Iterator<Item = u8>) -> String {
    let mut out = String::new();
    for b in bytes {
        match b {
            b'\\' => out.push_str("\\\\"),
            b'\'' => out.push_str("\\'"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            b'<' => out.push_str("\\x3C"),
            0x20..=0x7E => out.push(b as char),
            _ => out.push_str(&format!("\\x{b:02X}")),
        }
    }
    out
}

/// Refuse a request whose body has not been read, after reading what is left of it.
///
/// Closing a socket with unread data sends RST, and an RST discards whatever the peer has not
/// yet read — so the client would lose the very explanation being sent. The body is bounded by
/// its Content-Length, which was held to the limits before any route.
fn drain_and_refuse(
    stream: &mut TcpStream,
    mut body: impl Read,
    status: u16,
    why: &str,
) -> std::io::Result<()> {
    let _ = std::io::copy(&mut body, &mut std::io::sink());
    refuse(stream, status, why.as_bytes())
}

fn refuse(stream: &mut TcpStream, status: u16, body: &[u8]) -> std::io::Result<()> {
    trs80_host::diag::debug(|| {
        let why = diag::clean(&String::from_utf8_lossy(body));
        format!("http {status}: {why}")
    });
    reply(stream, status, "text/plain", body)
}

/// Every status this server sends, by name. "Error" covered three of them, 403, 413 and 500,
/// and later 409, and a client logging the status line learned only that something had gone
/// wrong, not whether it was refused, too big, or broken.
fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        411 => "Length Required",
        413 => "Payload Too Large",
        500 => "Internal Server Error",
        _ => "Error",
    }
}

fn reply(stream: &mut TcpStream, status: u16, mime: &str, body: &[u8]) -> std::io::Result<()> {
    // For the request log: the status, and for a refusal its reason, which these bodies are.
    ANSWERED.with(|a| {
        let why = if status >= 400 {
            diag::clean(String::from_utf8_lossy(body).lines().next().unwrap_or(""))
        } else {
            String::new()
        };
        *a.borrow_mut() = (status, why);
    });
    let reason = reason(status);
    // Built whole, then written once. `write!` emits a syscall per piece of the format
    // string, so a peer that resets the connection mid-reply could receive a fragment as
    // short as `HTTP/1.1 ` — which is what a client saw when a refusal raced an RST.
    //
    // The last four on every reply: no site may frame the page, which on loopback carries the
    // token, and click its buttons for whoever is looking at it; no body is read as anything
    // but its type; and no address of it goes out in a referrer.
    let mut out = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: {mime}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         Connection: close\r\n\
         X-Frame-Options: DENY\r\n\
         Content-Security-Policy: frame-ancestors 'none'\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Referrer-Policy: no-referrer\r\n\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    stream.write_all(&out)?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use trs80_core::{MachineConfig, Roms};
    use trs80_host::Speed;

    /// `serve` returns once asked to stop, so what follows it runs: in `trs80 serve` that
    /// is the teardown that writes disks back and saves recordings.
    #[test]
    fn a_stopped_server_returns_from_serve() {
        let session = Session::spawn(
            MachineConfig::base_16k(),
            Roms::embedded(),
            Speed::Unthrottled,
        )
        .unwrap();
        let server = Server::new(session.clone(), &Roms::embedded()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let stop = server.stopper(&listener).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(server.serve(listener).is_ok());
        });
        stop.stop();
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(10)),
            Ok(true),
            "serve went on accepting after it was stopped"
        );
        session.shutdown();
    }

    /// A server bound to every interface is woken through loopback, which is always
    /// reachable; connecting to the unspecified address does not work everywhere.
    /// `GET /version` names the build, behind the same check as every route. With the request
    /// log on, a refusal is one line naming the route and why, and never the token it carried.
    /// Nothing named the build, and a refusal was told only to the client.
    #[test]
    fn the_version_is_answered_and_a_refusal_is_logged_without_its_token() {
        let session = Session::spawn(
            MachineConfig::base_16k(),
            Roms::embedded(),
            Speed::Unthrottled,
        )
        .unwrap();
        let lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let kept = Arc::clone(&lines);
        let server = Server::new(session.clone(), &Roms::embedded())
            .unwrap()
            .with_log(move |line: &str| kept.lock().unwrap().push(line.to_string()));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || server.serve(listener));
        let get = |path: &str, host: &str| -> String {
            let mut s = TcpStream::connect(addr).unwrap();
            write!(s, "GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
            let mut out = Vec::new();
            let _ = s.read_to_end(&mut out);
            String::from_utf8_lossy(&out).into_owned()
        };

        let v = get("/version", "127.0.0.1");
        assert!(v.starts_with("HTTP/1.1 200"), "{v}");
        let version = format!("\"version\":\"{}\"", env!("CARGO_PKG_VERSION"));
        assert!(v.contains(&version), "{v}");

        // Not loopback by its Host, so a token is needed, and this one is a guess.
        let refused = get("/version?token=guessed-token", "evil.example");
        assert!(refused.starts_with("HTTP/1.1 403"), "{refused}");
        let mut said = Vec::new();
        for _ in 0..100 {
            said = lines.lock().unwrap().clone();
            if said.iter().any(|l| l.contains(" 403")) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let refusals: Vec<&String> = said.iter().filter(|l| l.contains(" 403")).collect();
        assert_eq!(refusals.len(), 1, "{said:?}");
        assert!(refusals[0].contains("GET /version"), "{said:?}");
        assert!(
            !said.iter().any(|l| l.contains("guessed-token")),
            "{said:?}"
        );
        session.shutdown();
    }

    /// On a touchscreen the page's buttons and picker are at least 44 px tall, and its help
    /// text is at least 4.5:1 against the page. They were about 27 px and 4.1:1.
    #[test]
    fn the_page_is_sized_for_fingers_and_its_help_can_be_read() {
        let coarse = PAGE
            .split("@media (pointer: coarse)")
            .nth(1)
            .expect("a rule for touchscreens");
        assert!(coarse.contains("min-height: 44px"), "{coarse}");
        let colour = |name: &str| -> [f64; 3] {
            let at = PAGE.find(&format!("{name}: #")).expect(name) + name.len() + 3;
            let hex = &PAGE[at..at + 6];
            let mut c = [0.0; 3];
            for (i, v) in c.iter_mut().enumerate() {
                let x = f64::from(u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()) / 255.0;
                *v = if x <= 0.03928 {
                    x / 12.92
                } else {
                    ((x + 0.055) / 1.055).powf(2.4)
                };
            }
            c
        };
        let lum = |c: [f64; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let (fg, bg) = (lum(colour("--faint")), lum(colour("--ground")));
        let ratio = (fg.max(bg) + 0.05) / (fg.min(bg) + 0.05);
        assert!(ratio >= 4.5, "the help text is {ratio:.2}:1");
        assert!(
            PAGE.contains("color: var(--faint)"),
            "the help text uses it"
        );
    }

    #[test]
    fn a_wildcard_bind_is_woken_through_loopback() {
        assert_eq!(
            wake_addr("0.0.0.0:8080".parse().unwrap()),
            "127.0.0.1:8080".parse().unwrap()
        );
        assert_eq!(
            wake_addr("[::]:8080".parse().unwrap()),
            "[::1]:8080".parse().unwrap()
        );
        assert_eq!(
            wake_addr("192.168.1.5:8080".parse().unwrap()),
            "192.168.1.5:8080".parse().unwrap()
        );
    }

    /// Every status the server sends has its phrase: 409 went out as "409 Error".
    #[test]
    fn every_status_has_its_phrase() {
        for status in [200, 400, 403, 404, 409, 411, 413, 500] {
            assert_ne!(reason(status), "Error", "{status}");
        }
        assert_eq!(reason(409), "Conflict");
    }

    /// The loopback refusal names the Host it refused and says the token link is only for a
    /// run that printed one: it sent people to a link a loopback run never prints. And a
    /// server says whether it has a token at all.
    #[test]
    fn a_refused_host_is_named() {
        let session = Session::spawn(
            MachineConfig::base_16k(),
            Roms::embedded(),
            Speed::Unthrottled,
        )
        .unwrap();
        let server = Server::new(session.clone(), &Roms::embedded()).unwrap();
        let lan: Option<std::net::IpAddr> = Some("192.168.1.5".parse().unwrap());
        let why = server.may_view(lan, "attacker.example", "").unwrap_err();
        assert!(why.contains("attacker.example"), "{why}");
        assert!(why.contains("if it printed one"), "{why}");
        assert!(!why.contains(server.token()), "{why}");
        assert!(server.has_token());
        session.shutdown();
    }

    #[test]
    fn the_routes_answer() {
        let session = Session::spawn(
            MachineConfig::base_16k(),
            Roms::embedded(),
            Speed::Unthrottled,
        )
        .unwrap();
        let server = Server::new(session.clone(), &Roms::embedded()).unwrap();
        let token = server.token().to_string();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || server.serve(listener));

        // Bytes, not a String: a PNG body is not valid UTF-8. `Host` is loopback here,
        // which is the ordinary case; the refusals are exercised below.
        let get_as = |path: &str, host: &str| -> Vec<u8> {
            use std::net::TcpStream;
            let mut s = TcpStream::connect(addr).unwrap();
            write!(s, "GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
            let mut out = Vec::new();
            let _ = s.read_to_end(&mut out);
            out
        };
        let get = |path: &str| get_as(path, "127.0.0.1");
        let contains =
            |hay: &[u8], needle: &str| hay.windows(needle.len()).any(|w| w == needle.as_bytes());
        assert!(contains(&get("/"), "<title>"));
        let png = get("/screen.png");
        assert!(contains(&png, "200 OK"));
        assert!(contains(&png, "image/png"));
        assert!(contains(&png, "PNG"), "the body should really be a PNG");
        assert!(contains(&get("/nope"), "404"));

        // The query string is not part of the route. The bundled page cache-busts every
        // frame — `img.src = '/screen.png?' + Date.now()` — so matching the raw target
        // sent its picture to the 404 arm, and the view had never once rendered.
        let busted = get("/screen.png?1730000000000");
        assert!(contains(&busted, "200 OK"), "a cache-buster is not a route");
        assert!(contains(&busted, "PNG"));

        // Nothing is readable off-loopback without the token — least of all `/`, which
        // carries the token itself. Serving that page to anyone who asked handed out the
        // key to every other route.
        for path in ["/", "/screen.png", "/screen.txt"] {
            let out = get_as(path, "attacker.example");
            assert!(contains(&out, "403"), "{path} was served off-loopback");
            assert!(
                !contains(&out, &token),
                "{path} leaked this run's token off-loopback"
            );
        }
        // And with the token in the query, because an <img> cannot send a header.
        let by_query = get_as(&format!("/screen.png?token={token}"), "attacker.example");
        assert!(
            contains(&by_query, "200 OK"),
            "a query token should be taken"
        );

        // A tool call over HTTP is the same call the MCP server would make. Post it
        // three ways: no Origin (curl), our own Origin (the bundled page), and a
        // foreign Origin (a hostile page) — only the last is refused.
        let cpu = r#"{"tool":"trs80_state","what":["cpu"]}"#;
        let post = |extra: &str| post_tool(addr, &format!("Host: {addr}\r\n{extra}"), cpu);
        assert!(
            post("").contains("PC="),
            "no Origin is a non-browser caller"
        );
        assert!(
            post(&format!("Origin: http://{addr}\r\n")).contains("PC="),
            "our own page is same-origin"
        );
        let foreign = post("Origin: http://evil.example\r\n");
        assert!(
            foreign.contains("403"),
            "a foreign Origin is refused: {foreign}"
        );
        assert!(!foreign.contains("PC="), "and reaches no tool: {foreign}");

        // DNS rebinding. A page served from `attacker.example`, whose name has been
        // rebound to 127.0.0.1, reaches this socket; the browser then sends both a Host
        // and an Origin naming that domain. They match each other, which is why
        // comparing the two let this through — the name is simply not ours.
        let rebound = post_tool(
            addr,
            "Host: attacker.example\r\nOrigin: http://attacker.example\r\n",
            cpu,
        );
        assert!(rebound.contains("403"), "rebound Host allowed: {rebound}");
        assert!(!rebound.contains("PC="), "and reached a tool: {rebound}");

        // The same request from the page we actually served carries this run's token,
        // which is how a deliberate non-loopback bind stays usable.
        let with_token = post_tool(
            addr,
            &format!("Host: attacker.example\r\nX-TRS80-Token: {token}\r\n"),
            cpu,
        );
        assert!(with_token.contains("PC="), "token rejected: {with_token}");

        // And the page carries it, or the browser view could never call anything.
        let page = String::from_utf8_lossy(&get("/")).into_owned();
        assert!(page.contains(&token), "the served page has no token in it");
        assert!(!page.contains("{{"), "a placeholder was not substituted");
        // The page's size check uses the server's own cap, not a copy of it.
        assert!(
            page.contains(&format!("Number('{MAX_UPLOAD}')")),
            "the page does not carry the upload cap"
        );
        session.shutdown();
    }

    /// The page's own keystrokes reach the machine.
    ///
    /// The payload here is copied from `view.html`, not composed for the test: the page
    /// is the only caller that sends `settle:"none"`, and it sends it because the
    /// default waits for the machine to go quiet — up to ten emulated seconds — while
    /// holding the one lock `/screen.png` is fetched through. What has to be pinned is
    /// that the keystroke still lands *without* that wait, which it does because
    /// `trs80_key` schedules the presses and runs past them in a single mailbox turn.
    #[test]
    fn keystrokes_from_the_page_reach_the_machine() {
        let session = Session::spawn(
            MachineConfig::base_16k(),
            Roms::embedded(),
            Speed::Unthrottled,
        )
        .unwrap();
        let server = Server::new(session.clone(), &Roms::embedded()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || server.serve(listener));

        let call = |body: &str| post_tool(addr, &format!("Host: {addr}\r\n"), body);

        call(r#"{"tool":"trs80_run","reset":"hard","until_text":"MEM SIZE"}"#);
        call(r#"{"tool":"trs80_key","text":"\n","until_text":"READY"}"#);

        // Verbatim from the page.
        let typed =
            call(r#"{"tool":"trs80_key","text":"PRINT 2+2\n","settle":"none","echo":"none"}"#);
        assert!(typed.contains("200 OK"), "{typed}");
        // The reply's JSON, read as JSON. This used to look for the text `\"text\"`,
        // backslashes included, which no reply contains: the key is not escaped inside
        // its own document. So the assertion held whatever came back.
        let screen_in = |reply: &str| -> Option<String> {
            let (_, json) = reply.split_once("\r\n\r\n").expect("a head, then a body");
            let json: serde_json::Value = serde_json::from_str(json).expect("a JSON body");
            json["body"]["text"].as_str().map(str::to_string)
        };
        assert_eq!(
            screen_in(&typed),
            None,
            "echo:\"none\" still returned a screen: {typed}"
        );

        // Nothing was waited for, so wait now — this is the 200 ms poll's job on the
        // real page. It asks for no particular echo, so it gets the default, the last few
        // lines, and that makes it the control for the assertion above: this reply does
        // carry a screen, with the answer on it.
        let idle = call(r#"{"tool":"trs80_run","until":"idle"}"#);
        assert!(
            screen_in(&idle).is_some_and(|screen| screen.contains(" 4")),
            "a reply that echoes should carry the screen: {idle}"
        );

        let mut s = std::net::TcpStream::connect(addr).unwrap();
        write!(s, "GET /screen.txt HTTP/1.1\r\nHost: {addr}\r\n\r\n").unwrap();
        let mut screen = String::new();
        let _ = s.read_to_string(&mut screen);
        assert!(screen.contains("PRINT 2+2"), "not typed:\n{screen}");
        assert!(screen.contains(" 4"), "not evaluated:\n{screen}");

        // A named key travels on its own. `text` and `keys` in one request are
        // scheduled from the same cycle and would overlap, which is why the page keeps
        // them in separate queue items.
        let broke = call(r#"{"tool":"trs80_key","keys":["BREAK"],"settle":"none","echo":"none"}"#);
        assert!(broke.contains("200 OK"), "{broke}");
        assert!(!broke.contains("error"), "{broke}");

        session.shutdown();
    }

    /// The two literals in the page that decide whether typing is usable at all.
    ///
    /// Brittle on purpose and kept to the minimum: dropping `settle` back to its
    /// default would freeze the picture for up to ten emulated seconds per keystroke,
    /// and the failure would look like a slow emulator rather than a wrong flag.
    #[test]
    fn the_page_types_without_settling() {
        assert!(PAGE.contains("trs80_key"), "the page cannot send a key");
        assert!(
            PAGE.contains("settle: 'none'"),
            "the page would wait for the machine on every keystroke"
        );
        assert!(
            PAGE.contains("echo: 'none'"),
            "the page echoes the screen per key"
        );
    }

    /// "Load and start" sends the entry point as an address the agent reads.
    ///
    /// The page posted `start: r.data.entry`, a JSON number, and `start` takes a string, so
    /// the call was refused and the page ignored the refusal: the program sat loaded and
    /// stopped without a word. `toString(16)` writes lower case, which the agent takes.
    #[test]
    fn the_page_starts_a_program_with_an_address_the_agent_reads() {
        let start = "start: '0x' + r.data.entry.toString(16)";
        assert!(PAGE.contains(start), "the page does not send `{start}`");

        let session = Session::spawn(
            MachineConfig::base_16k(),
            Roms::embedded(),
            Speed::Unthrottled,
        )
        .unwrap();
        let mut agent = Agent::new(session.clone(), &Roms::embedded()).unwrap();
        let ok = agent.dispatch_json(r#"{"tool":"trs80_run","start":"0x7d00","ms":0}"#);
        assert!(ok.is_ok_and(|r| r.header.contains("started=7D00")));
        let refused = agent.dispatch_json(r#"{"tool":"trs80_run","start":32000,"ms":0}"#);
        assert!(
            refused.is_err(),
            "a number is not the form the page must send"
        );
        session.shutdown();
    }

    /// With uploads on, the control for sending a file shows even when the list is empty.
    ///
    /// It sits inside the media panel, which opened only for a list with something in it,
    /// so `trs80 serve --allow-upload` over an empty folder could never receive its first
    /// file. Read from the page's two functions, since nothing here runs its script.
    #[test]
    fn the_page_offers_uploads_over_an_empty_list() {
        let body = |name: &str| {
            let from = PAGE
                .find(&format!("async function {name}()"))
                .unwrap_or_else(|| panic!("the page has no {name}"));
            let rest = &PAGE[from..];
            &rest[..rest.find("\n  }\n").expect("the function ends")]
        };
        assert!(
            body("probeUpload").contains("mediaBox.hidden = false"),
            "an open upload route does not open the panel it sits in"
        );
        assert!(
            !body("loadLibrary").contains("!r.data.items.length) return"),
            "an empty list still leaves the panel shut"
        );
    }

    /// The page types exactly the characters a key types: the server fills the set in from the
    /// core's key table, where the page kept a hand copy, and spells it so the script reads it
    /// back byte for byte.
    #[test]
    fn the_page_types_exactly_what_a_key_types() {
        let served = js_string(trs80_core::Key::typeable());
        // Read back as the page's script reads its string literal.
        let mut back = Vec::new();
        let mut chars = served.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                back.push(c as u8);
                continue;
            }
            match chars.next().unwrap() {
                'n' => back.push(b'\n'),
                'r' => back.push(b'\r'),
                't' => back.push(b'\t'),
                'x' => {
                    let hex: String = chars.by_ref().take(2).collect();
                    back.push(u8::from_str_radix(&hex, 16).unwrap());
                }
                other => back.push(other as u8),
            }
        }
        let want: Vec<u8> = (0..128u8)
            .filter(|&b| trs80_core::Key::from_ascii(b).is_some())
            .collect();
        assert_eq!(back, want, "{served}");
        assert!(
            !served.contains('<'),
            "no `</script>` can be spelled: {served}"
        );
        assert!(
            PAGE.contains("new Set('{{TYPEABLE}}'.split(''))"),
            "the page takes the set it is given"
        );
    }

    /// The page's script declares no name twice at its top level.
    ///
    /// `const send` (the upload row) and `function send` (the key queue) shared the one
    /// script scope. That is an early SyntaxError, so the browser ran none of the script:
    /// no picture, no typing, no media list, no upload. The test above only greps for
    /// literals, so it stayed green. This checks every declaration at the script's own
    /// indent, which is two spaces.
    #[test]
    fn the_page_script_declares_no_name_twice() {
        let script = PAGE
            .split_once("<script>")
            .and_then(|(_, rest)| rest.split_once("</script>"))
            .map(|(body, _)| body)
            .expect("the page has a script");
        let mut seen = std::collections::HashMap::new();
        for (n, line) in script.lines().enumerate() {
            let Some(top) = line.strip_prefix("  ").filter(|l| !l.starts_with(' ')) else {
                continue;
            };
            let top = top.strip_prefix("async ").unwrap_or(top);
            let Some(rest) = ["const ", "let ", "var ", "function "]
                .iter()
                .find_map(|kw| top.strip_prefix(kw))
            else {
                continue;
            };
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
                .collect();
            if let Some(first) = seen.insert(name.clone(), n + 1) {
                panic!("`{name}` is declared at script lines {first} and {}", n + 1);
            }
        }
        assert!(seen.contains_key("tool"), "the scan found no declarations");
    }

    /// The page has the machine's own controls: Reset, which a disk needs to boot, Power and
    /// Pause. It told someone who inserted a disk to reset it, and had only BREAK and CLEAR.
    #[test]
    fn the_page_can_reset_power_and_pause_the_machine() {
        for button in [r#"id="reset""#, r#"id="power""#, r#"id="pause""#] {
            assert!(PAGE.contains(button), "the page has no {button}");
        }
        for call in [
            "reset: 'soft'",
            "reset: 'hard'",
            "pause: true",
            "pause: false",
        ] {
            assert!(PAGE.contains(call), "the page never sends {call}");
        }
        assert!(
            PAGE.contains("then press Reset to boot it"),
            "the disk hint"
        );
        assert!(!PAGE.contains("then reset to boot it"), "the old disk hint");
    }

    /// Someone who cannot see the picture can have the screen read: a button fetches the
    /// text the server already serves at `/screen.txt` into a region a screen reader
    /// announces. The page only ever drew the screen as an image with one fixed label.
    #[test]
    fn the_page_reads_its_screen_aloud_on_request() {
        assert!(PAGE.contains(r#"id="read""#), "no Read screen button");
        assert!(
            PAGE.contains("'/screen.txt?token='"),
            "the text screen is never fetched"
        );
        assert!(
            PAGE.contains(r#"id="readout""#) && PAGE.contains(r#"aria-live="polite""#),
            "nowhere a screen reader would announce it"
        );
    }

    /// A phone can send the arrows: its soft keyboard has no Tab and no arrow keys, and the
    /// page had no buttons for them, so a game steered by arrows could not be played. The
    /// field over the screen and the media picker are 16 px, below which iOS Safari zooms
    /// the page on every tap.
    #[test]
    fn a_phone_can_press_the_arrows_without_the_page_zooming() {
        for label in ["Up arrow", "Down arrow", "Left arrow", "Right arrow"] {
            assert!(
                PAGE.contains(&format!(r#"aria-label="{label}""#)),
                "no {label} button"
            );
        }
        for rule in [
            "#kbd { font-size: 16px }",
            "#media select { font-size: 16px }",
        ] {
            assert!(PAGE.contains(rule), "missing {rule}");
        }
        assert!(
            !PAGE.contains("user-scalable"),
            "zoom stays the reader's to choose"
        );
    }

    /// A refusal reads as one. The page parsed every answer as JSON, so a plain-text 403 (a
    /// restarted server wanting its new token) threw, and the page said "disconnected" for
    /// as long as it stayed open. The debugger's two stops are named too, and an upload says
    /// what it was stored as.
    #[test]
    fn the_page_tells_a_refusal_from_a_lost_connection() {
        assert!(
            PAGE.contains("if (!r.ok)"),
            "tool() never checks the status"
        );
        assert!(
            PAGE.contains("open the new link it printed"),
            "no advice for a 403"
        );
        assert!(
            PAGE.contains("console.warn("),
            "a failure leaves no trace in the console"
        );
        for state in [
            "breakpoint: 'stopped at a breakpoint'",
            "watch: 'stopped by a watchpoint'",
        ] {
            assert!(PAGE.contains(state), "STATE lacks {state}");
        }
        assert!(PAGE.contains("'sent as '"), "the stored name is never said");
    }

    /// If the randomness source fails there is no token, and an absent header is also
    /// empty — so a check written as "does the header match" would let everything
    /// through at the moment it was most needed.
    #[test]
    fn a_server_with_no_token_refuses_every_off_loopback_call() {
        let session = Session::spawn(
            MachineConfig::base_16k(),
            Roms::embedded(),
            Speed::Unthrottled,
        )
        .unwrap();
        let mut server = Server::new(session.clone(), &Roms::embedded()).unwrap();
        server.token = String::new();

        let here = Some(std::net::IpAddr::from([127, 0, 0, 1]));
        assert!(server.may_call(here, "attacker.example", "", "").is_err());
        assert!(server
            .may_call(here, "attacker.example", "", "anything")
            .is_err());
        // Loopback still works: losing the token closes the door it guards, not the
        // one the user is standing at.
        assert!(server.may_call(here, "127.0.0.1:8080", "", "").is_ok());
        session.shutdown();
    }

    /// A peer off this machine is remote whatever `Host` it sends.
    ///
    /// "Local" used to be decided by the `Host` header alone, and the client writes that. Under
    /// `serve --bind 0.0.0.0`, anyone on the network who sent `Host: 127.0.0.1` was let through
    /// with no token: the page, with the token in it, and every tool call.
    #[test]
    fn a_peer_off_this_machine_needs_the_token_whatever_host_it_names() {
        let session = Session::spawn(
            MachineConfig::base_16k(),
            Roms::embedded(),
            Speed::Unthrottled,
        )
        .unwrap();
        let server = Server::new(session.clone(), &Roms::embedded()).unwrap();
        let lan: Option<std::net::IpAddr> = Some("192.168.1.5".parse().unwrap());
        let here: Option<std::net::IpAddr> = Some("127.0.0.1".parse().unwrap());
        let mapped: Option<std::net::IpAddr> = Some("::ffff:127.0.0.1".parse().unwrap());

        assert!(server.may_view(lan, "127.0.0.1:8080", "").is_err());
        assert!(server.may_call(lan, "127.0.0.1:8080", "", "").is_err());
        assert!(
            server
                .may_call(lan, "127.0.0.1:8080", "", server.token())
                .is_ok(),
            "with the token it is let in, as before"
        );
        // A loopback peer is still local, under either spelling of its address.
        assert!(server.may_call(here, "127.0.0.1:8080", "", "").is_ok());
        assert!(server.may_call(mapped, "localhost:8080", "", "").is_ok());
        // And a loopback peer naming another host is still remote: the rebinding defence.
        assert!(server.may_call(here, "attacker.example", "", "").is_err());
        // No address at all is remote: fail closed.
        assert!(server.may_view(None, "127.0.0.1", "").is_err());
        session.shutdown();
    }

    #[test]
    fn loopback_is_recognised_by_name_and_by_address() {
        for yes in [
            "127.0.0.1:8080",
            "127.0.0.1",
            "localhost:8080",
            "LOCALHOST",
            "[::1]:8080",
            "127.9.9.9",
        ] {
            assert!(is_loopback(yes), "{yes} should be loopback");
        }
        // A bare, unbracketed `::1` is not a well-formed Host header value, and the
        // port-stripping cannot tell its colons apart from a port separator. It fails
        // closed, which is the direction to fail in.
        for no in [
            "attacker.example",
            "attacker.example:8080",
            "192.168.1.4:8080",
            "0.0.0.0:8080",
            "",
            "::1",
        ] {
            assert!(!is_loopback(no), "{no} should not be loopback");
        }
    }

    /// POST `body` to `/tool` with `headers` (each line ending in CRLF), and read the whole reply.
    fn post_tool(addr: std::net::SocketAddr, headers: &str, body: &str) -> String {
        let mut s = TcpStream::connect(addr).unwrap();
        write!(
            s,
            "POST /tool HTTP/1.1\r\n{headers}Content-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    /// A refusal's words arrive whole even when the body they refuse was never read.
    ///
    /// A refused POST is answered before its body is read, and closing a socket with unread
    /// bytes in it sends a reset that discards whatever reply the peer has not read yet. So the
    /// body is drained first, and a client that sent a large one still reads why it was refused.
    #[test]
    fn a_refusal_arrives_whole_after_a_body_nobody_read() {
        let (_session, addr) = served(|s| s);
        // More than the sockets between the two ends hold, sent from its own thread as a client
        // would while it waits for the answer.
        let len = MAX_BODY;
        let mut s = TcpStream::connect(addr).unwrap();
        write!(
            s,
            "POST /tool HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://evil.example\r\n\
             Content-Length: {len}\r\n\r\n"
        )
        .unwrap();
        let mut sender = s.try_clone().unwrap();
        let body = std::thread::spawn(move || {
            let chunk = vec![b'x'; 16 << 10];
            for _ in 0..len / chunk.len() {
                if sender.write_all(&chunk).is_err() {
                    break;
                }
            }
        });
        let mut out = String::new();
        let read = s.read_to_string(&mut out);
        body.join().unwrap();
        read.unwrap_or_else(|e| panic!("the answer was lost: {e}"));
        assert!(out.starts_with("HTTP/1.1 403"), "{:.200}", out);
        assert!(
            out.ends_with("\r\n\r\ncross-origin POST refused"),
            "the explanation was lost: {:?}",
            &out[out.len().saturating_sub(200)..]
        );
    }

    /// A served machine on a loopback port, with `adjust` applied to the server first.
    fn served(adjust: impl FnOnce(Server) -> Server) -> (Session, std::net::SocketAddr) {
        let session = Session::spawn(
            MachineConfig::base_16k(),
            Roms::embedded(),
            Speed::Unthrottled,
        )
        .unwrap();
        let server = adjust(Server::new(session.clone(), &Roms::embedded()).unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || server.serve(listener));
        (session, addr)
    }

    /// Every reply, the page's, a frame's, a tool call's and a refusal's, says it is not to be
    /// framed, sniffed or named in a referrer. Any site could frame the page, which on loopback
    /// carries the token, and click its buttons and keyboard for whoever was looking at it.
    #[test]
    fn every_reply_refuses_to_be_framed_sniffed_or_referred() {
        let (session, addr) = served(|s| s);
        let mut replies: Vec<(String, String)> = ["/", "/screen.png", "/screen.txt", "/nowhere"]
            .iter()
            .map(|p| (p.to_string(), get_text(addr, p)))
            .collect();
        let body = r#"{"tool":"trs80_state"}"#;
        let mut s = TcpStream::connect(addr).unwrap();
        let _ = write!(
            s,
            "POST /tool HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        replies.push(("/tool".into(), String::from_utf8_lossy(&out).into_owned()));
        for (path, reply) in &replies {
            let head = reply.split("\r\n\r\n").next().unwrap_or_default();
            for header in [
                "X-Frame-Options: DENY",
                "Content-Security-Policy: frame-ancestors 'none'",
                "X-Content-Type-Options: nosniff",
                "Referrer-Policy: no-referrer",
            ] {
                assert!(head.contains(header), "{path} lacks {header}:\n{head}");
            }
        }
        session.shutdown();
    }

    fn get_text(addr: std::net::SocketAddr, path: &str) -> String {
        let mut s = TcpStream::connect(addr).unwrap();
        let _ = write!(s, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        String::from_utf8_lossy(&out).into_owned()
    }

    /// Whether the server closed `s`, rather than leaving it waiting, within its timeout.
    fn closed_by_server(s: &mut TcpStream) -> bool {
        let mut out = Vec::new();
        match s.read_to_end(&mut out) {
            Ok(_) => true,
            Err(e) => !matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ),
        }
    }

    /// A connection beyond the cap is closed at once, and the server serves on.
    ///
    /// Every connection took a thread of its own before anything checked who it was from,
    /// with no limit, so anyone who could reach the port could open threads until the
    /// process could make no more.
    #[test]
    fn connections_beyond_the_cap_are_closed_and_the_server_lives_on() {
        let (session, addr) = served(|s| s);
        let idle: Vec<TcpStream> = (0..MAX_CONNECTIONS)
            .map(|_| TcpStream::connect(addr).unwrap())
            .collect();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let mut extra = TcpStream::connect(addr).unwrap();
        extra
            .set_read_timeout(Some(std::time::Duration::from_secs(2)))
            .unwrap();
        assert!(
            closed_by_server(&mut extra),
            "the connection over the cap was kept waiting"
        );

        drop(idle);
        let answered = (0..50).any(|_| {
            let ok = get_text(addr, "/screen.txt").contains("200 OK");
            if !ok {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            ok
        });
        assert!(answered, "the server stopped serving");
        session.shutdown();
    }

    /// A request head that arrives a line at a time is cut off after a fixed time.
    ///
    /// The thirty-second timeout applied to each read, so a peer sending a header line now
    /// and then held its thread for as long as it cared to.
    #[test]
    fn a_head_that_trickles_in_is_cut_off() {
        let (session, addr) = served(|s| s.with_head_time(std::time::Duration::from_millis(300)));
        let mut s = TcpStream::connect(addr).unwrap();
        let mut w = s.try_clone().unwrap();
        std::thread::spawn(move || {
            let _ = w.write_all(b"GET /screen.txt HTTP/1.1\r\n");
            for _ in 0..60 {
                std::thread::sleep(std::time::Duration::from_millis(50));
                if w.write_all(b"X-Slow: 1\r\n").is_err() {
                    break;
                }
            }
        });
        s.set_read_timeout(Some(std::time::Duration::from_secs(2)))
            .unwrap();
        assert!(
            closed_by_server(&mut s),
            "the trickling head was waited for"
        );
        session.shutdown();
    }

    /// A tool call on a machine that has stopped gets a 500 that says so, every time.
    ///
    /// The call panicked on the connection's thread, which poisoned the agent's lock, and
    /// every later request panicked on `lock().unwrap()` and closed without a reply.
    #[test]
    fn a_stopped_machine_answers_500_and_the_server_goes_on() {
        let (session, addr) = served(|s| s);
        session.shutdown();
        for _ in 0..2 {
            let cpu = r#"{"tool":"trs80_state","what":["cpu"]}"#;
            let out = post_tool(addr, &format!("Host: {addr}\r\n"), cpu);
            assert!(out.contains("500"), "{out}");
            assert!(out.contains("machine stopped"), "{out}");
        }
    }

    /// An accept that fails is reported once for each kind of failure, not once a turn.
    #[test]
    fn an_accept_error_is_reported_once_per_kind() {
        let mut seen = std::collections::HashSet::new();
        assert!(first_of_its_kind(&mut seen, std::io::ErrorKind::Other));
        assert!(!first_of_its_kind(&mut seen, std::io::ErrorKind::Other));
        assert!(first_of_its_kind(
            &mut seen,
            std::io::ErrorKind::ConnectionAborted
        ));
    }

    /// An upload with no length is refused with 411, and a length that is not a number with
    /// 400, and neither leaves a file.
    ///
    /// A missing or unreadable `Content-Length` was read as 0, so an upload made an empty
    /// file and reported success, and `/tool` answered about an empty body.
    #[test]
    fn an_upload_needs_a_length_that_is_a_number() {
        let session = Session::spawn(
            MachineConfig::base_16k(),
            Roms::embedded(),
            Speed::Unthrottled,
        )
        .unwrap();
        let mut folder = std::env::temp_dir();
        folder.push(format!("trs80-len-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let server = Server::new(session.clone(), &Roms::embedded())
            .unwrap()
            .with_uploads(UploadDir::at(&folder).unwrap(), false);
        let token = server.token().to_string();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || server.serve(listener));

        let send = |length: &str| -> String {
            let mut s = TcpStream::connect(addr).unwrap();
            write!(
                s,
                "POST /upload HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Trs80-Token: {token}\r\n\
                 X-Trs80-Filename: game.cas\r\n{length}\r\n"
            )
            .unwrap();
            let mut out = String::new();
            let _ = s.read_to_string(&mut out);
            out
        };
        let missing = send("");
        assert!(missing.starts_with("HTTP/1.1 411"), "{missing}");
        let garbled = send("Content-Length: x\r\n");
        assert!(garbled.starts_with("HTTP/1.1 400"), "{garbled}");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&folder);
        session.shutdown();
    }

    /// A refused request cannot hold its connection by sending its body slowly.
    ///
    /// A refusal drains the body first, so the explanation is not lost to a reset. That drain
    /// ran on the thirty-second per-read timeout, so a peer refused at the door could trickle
    /// a claimed body a byte at a time and keep one of the connections for as long as it
    /// liked; enough of them used up the cap for everyone. The head's deadline now stands
    /// until a request is allowed in.
    #[test]
    fn a_refused_request_cannot_trickle_its_body() {
        let (session, addr) = served(|s| s.with_head_time(std::time::Duration::from_millis(300)));
        let mut s = TcpStream::connect(addr).unwrap();
        write!(
            s,
            "POST /tool HTTP/1.1\r\nHost: attacker.example\r\nContent-Length: 1000\r\n\r\n"
        )
        .unwrap();
        let mut w = s.try_clone().unwrap();
        std::thread::spawn(move || {
            for _ in 0..100 {
                std::thread::sleep(std::time::Duration::from_millis(50));
                if w.write_all(b"x").is_err() {
                    break;
                }
            }
        });
        s.set_read_timeout(Some(std::time::Duration::from_secs(2)))
            .unwrap();
        assert!(
            closed_by_server(&mut s),
            "a refused request held its connection"
        );
        session.shutdown();
    }
}
