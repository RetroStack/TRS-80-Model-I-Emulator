//! Fetching over HTTPS without linking anything that does it.
//!
//! A transfer shells out to whatever the machine already has: curl, then wget, then, on
//! Windows, PowerShell. This project hand-wrote its HTTP *server* rather than take a
//! dependency, and `--no-default-features` exists so a headless build links nothing outside
//! libc; a TLS stack to fetch a few files would undo both. `scripts/install-binary.sh` probes
//! curl then wget for the same reason.
//!
//! Every transfer has a time limit and temporary files of its own, so several can run at once
//! on different threads and none can keep a caller waiting for ever. The URL is never part of
//! a command a shell reads: curl gets it after `--url`, wget after `--`, and PowerShell from an
//! environment variable, so a URL that came from somewhere else cannot become an option or a
//! second command.
//!
//! [`Downloader::exchange`] is the other kind of transfer: a call to a web API, whose answer
//! matters whatever its status, and which may carry a secret such as an API key. Only curl can
//! make one, because only curl reads its headers from standard input. A header in an argument
//! is on show to every process on the machine through `ps`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

/// Whether a transfer shows its progress, and so how long it is given.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Progress {
    /// A progress bar on the terminal, for a command someone is watching. Five minutes, since
    /// they can see it moving and stop it.
    Bar,
    /// Nothing on the terminal, for work in the background; what went wrong comes back in the
    /// error. Thirty seconds, since nobody is watching it.
    Quiet,
}

impl Progress {
    /// How long a transfer shown this way is given, in seconds.
    pub fn seconds(self) -> u32 {
        match self {
            Progress::Bar => 300,
            Progress::Quiet => 30,
        }
    }
}

/// A program this machine already has that can fetch a URL.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Downloader {
    Curl,
    Wget,
    PowerShell,
}

/// Why a transfer did not bring anything back.
#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    /// The message carries the cause, so it is not offered again as `source()`.
    #[error("{tool} could not be run: {err}")]
    Run {
        tool: &'static str,
        err: std::io::Error,
    },
    /// The tool ran and failed. `why` is the last thing it said, when it said anything.
    #[error("could not fetch {url}{}", why.as_deref().map(|w| format!(": {w}")).unwrap_or_default())]
    Failed { url: String, why: Option<String> },
    /// The answer was larger than the most the caller would take.
    #[error("the answer from {url} is larger than the {most} bytes it may be")]
    TooLarge { url: String, most: u64 },
    /// [`Downloader::exchange`] was asked of a tool that cannot carry headers privately.
    #[error("this needs curl, which this machine does not have")]
    NeedsCurl,
    /// A header's name or value would have ended the header early and begun another.
    #[error("a request header cannot hold a line break")]
    Header,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// One call to a web API, for [`Downloader::exchange`].
///
/// Unlike [`Downloader::get`], whose error status is a failure with nothing to read, this
/// brings back whatever the server answered. A refused key, a rate limit and an overloaded
/// server all come back as an error status with a body saying which, and a caller has to tell
/// them apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Http {
    pub method: Method,
    pub url: String,
    /// Headers that may be shown or kept: a content type, an API version. A body needs its
    /// content type named here, or curl calls it a form.
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    /// Seconds the whole exchange may take.
    pub timeout: u32,
    /// Whether a redirect is followed. Never for an exchange that carries a secret, whatever
    /// this says: the secret would go wherever the redirect pointed.
    pub follow: bool,
    /// Whether plain `http://` may be used, for a server on this machine or this network.
    /// Otherwise only `https://` is.
    pub cleartext: bool,
    /// The most the answer may be, in bytes: past it the exchange fails rather than fill
    /// memory.
    pub max_bytes: u64,
}

/// The most [`Downloader::get`] and [`Downloader::post`] bring back: a DOS's archive or a
/// store title is a fraction of this.
pub const FETCH_MOST: u64 = 64 << 20;

/// Read what a transfer left in `file`, if it is no larger than `most`. Measured before it is
/// read, so an answer past the ceiling never reaches memory, whether or not the tool honoured
/// the ceiling itself: curl cannot when the length is not given up front.
fn read_at_most(file: &Path, most: u64, url: &str) -> Result<Vec<u8>, FetchError> {
    if std::fs::metadata(file)?.len() > most {
        return Err(FetchError::TooLarge {
            url: url.to_string(),
            most,
        });
    }
    Ok(std::fs::read(file)?)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Method {
    Get,
    Post,
}

/// What a server answered: its status, and its body, an error's included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

/// The first downloader this machine has, if it has any.
pub fn downloader() -> Option<Downloader> {
    let has = |cmd: &str, probe: &[&str]| {
        Command::new(cmd)
            .args(probe)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };
    if has("curl", &["--version"]) {
        Some(Downloader::Curl)
    } else if has("wget", &["--version"]) {
        Some(Downloader::Wget)
    } else if cfg!(windows) && has("powershell", &["-Command", "$PSVersionTable"]) {
        Some(Downloader::PowerShell)
    } else {
        None
    }
}

impl Downloader {
    pub fn name(self) -> &'static str {
        match self {
            Downloader::Curl => "curl",
            Downloader::Wget => "wget",
            Downloader::PowerShell => "PowerShell",
        }
    }

    /// GET `url`.
    pub fn get(self, url: &str, progress: Progress) -> Result<Vec<u8>, FetchError> {
        self.fetch(url, None, progress)
    }

    /// POST `body` to `url`, as `application/octet-stream`, and bring back what it answers.
    pub fn post(self, url: &str, body: &[u8], progress: Progress) -> Result<Vec<u8>, FetchError> {
        self.fetch(url, Some(body), progress)
    }

    /// Make one call to a web API, and bring back its status and body whatever the status.
    ///
    /// `secret` holds headers that must not be seen: an API key, a bearer token. They and the
    /// rest of the headers reach curl on its standard input, never in an argument. The body
    /// goes through a file only this user can read, and so does what comes back.
    ///
    /// An error is a transfer that did not happen: no connection, a timeout, a refused
    /// redirect. A server that answered, with any status at all, is a [`Reply`].
    pub fn exchange(self, http: &Http, secret: &[(String, String)]) -> Result<Reply, FetchError> {
        let started = std::time::Instant::now();
        let answer = self
            .exchange_once(http, secret)
            .map_err(|e| named(e, &http.url));
        crate::diag::debug(|| {
            let method = match http.method {
                Method::Get => "GET",
                Method::Post => "POST",
            };
            let place = crate::diag::place(&http.url);
            let ms = started.elapsed().as_millis();
            match &answer {
                Ok(reply) => format!("fetch {method} {place}: {} in {ms} ms", reply.status),
                Err(e) => format!(
                    "fetch {method} {place}: failed in {ms} ms: {}",
                    crate::diag::scrub(&e.to_string())
                ),
            }
        });
        answer
    }

    fn exchange_once(self, http: &Http, secret: &[(String, String)]) -> Result<Reply, FetchError> {
        if self != Downloader::Curl {
            return Err(FetchError::NeedsCurl);
        }
        let headers = header_lines(&http.headers, secret)?;
        let (out, _) = Temp::create("out")?;
        let sent = match &http.body {
            Some(bytes) => {
                let (file, mut handle) = Temp::create("body")?;
                handle.write_all(bytes)?;
                Some(file)
            }
            None => None,
        };
        let mut command = curl_exchange(
            http,
            !secret.is_empty(),
            &out.0,
            sent.as_ref().map(|f| f.0.as_path()),
        );
        let done =
            run_with_input(&mut command, headers.as_bytes()).map_err(|err| FetchError::Run {
                tool: self.name(),
                err,
            })?;
        let failed = |why: Option<String>| FetchError::Failed {
            url: http.url.clone(),
            why,
        };
        if !done.status.success() {
            return Err(failed(last_said(&[&done.stderr])));
        }
        let status = String::from_utf8_lossy(&done.stdout)
            .trim()
            .parse::<u16>()
            .map_err(|_| failed(Some("no status came back".to_string())))?;
        Ok(Reply {
            status,
            body: read_at_most(&out.0, http.max_bytes, &http.url)?,
        })
    }

    fn fetch(
        self,
        url: &str,
        body: Option<&[u8]>,
        progress: Progress,
    ) -> Result<Vec<u8>, FetchError> {
        let started = std::time::Instant::now();
        let answer = self
            .fetch_once(url, body, progress)
            .map_err(|e| named(e, url));
        crate::diag::debug(|| {
            let method = if body.is_some() { "POST" } else { "GET" };
            let (tool, place) = (self.name(), crate::diag::place(url));
            let ms = started.elapsed().as_millis();
            match &answer {
                Ok(bytes) => format!(
                    "fetch {method} {place} with {tool}: {} bytes in {ms} ms",
                    bytes.len()
                ),
                Err(e) => format!(
                    "fetch {method} {place} with {tool}: failed in {ms} ms: {}",
                    crate::diag::scrub(&e.to_string())
                ),
            }
        });
        answer
    }

    fn fetch_once(
        self,
        url: &str,
        body: Option<&[u8]>,
        progress: Progress,
    ) -> Result<Vec<u8>, FetchError> {
        // To a file rather than stdout: PowerShell has no clean binary stdout, and a transfer
        // that stopped early is easier to spot as a short file than as a short pipe. Both
        // files are made here, new and private, so the tool writes into one that is ours: a
        // name it made up itself, or a plain write, followed a link planted in a shared
        // temp folder.
        let (out, _) = Temp::create("out")?;
        let sent = match body {
            Some(bytes) => {
                let (file, mut handle) = Temp::create("body")?;
                handle.write_all(bytes)?;
                Some(file)
            }
            None => None,
        };
        let mut command = self.command(url, &out.0, sent.as_ref().map(|f| f.0.as_path()), progress);
        // A few seconds past the tool's own limit, so the tool's message wins when it keeps
        // to it, and the clock when it does not.
        let limit = std::time::Duration::from_secs(u64::from(progress.seconds()) + 5);
        let run = run_within(&mut command, progress == Progress::Quiet, limit);
        let (status, said) = match run.map_err(|err| FetchError::Run {
            tool: self.name(),
            err,
        })? {
            Some(done) => done,
            None => {
                return Err(FetchError::Failed {
                    url: url.to_string(),
                    why: Some(format!(
                        "{} was stopped after {} seconds with no answer",
                        self.name(),
                        limit.as_secs()
                    )),
                })
            }
        };
        if !status.success() {
            return Err(FetchError::Failed {
                url: url.to_string(),
                why: last_said(&[&said]),
            });
        }
        read_at_most(&out.0, FETCH_MOST, url)
    }

    /// What the tool is asked to do for one transfer.
    fn command(self, url: &str, out: &Path, body: Option<&Path>, progress: Progress) -> Command {
        let seconds = progress.seconds().to_string();
        match self {
            Downloader::Curl => {
                let mut c = Command::new("curl");
                // First, or it does nothing: curl would read ~/.curlrc, where one line can turn
                // on redirects to anywhere, or a trace that writes the transfer to a file.
                c.arg("-q");
                // `-f` fails on an HTTP error rather than saving the error page as the answer.
                c.args(["-fL", "--max-time", &seconds]);
                // An https download stays https, through every redirect. Only https: a local
                // `file://` stays possible, which is how the offline test reaches it.
                if url.starts_with("https://") {
                    c.args(["--proto", "=https", "--proto-redir", "=https"]);
                }
                c.arg(match progress {
                    Progress::Bar => "--progress-bar",
                    Progress::Quiet => "-sS",
                });
                if let Some(body) = body {
                    let mut from = std::ffi::OsString::from("@");
                    from.push(body);
                    c.arg("--data-binary").arg(from);
                    c.args(["-H", "Content-Type: application/octet-stream"]);
                }
                c.arg("-o").arg(out).arg("--url").arg(url);
                c
            }
            Downloader::Wget => {
                let mut c = Command::new("wget");
                // Not `-q`, which hid the line that says why: `ERROR 404: Not Found`.
                c.arg("-nv");
                if progress == Progress::Bar {
                    c.arg("--show-progress");
                }
                // `--timeout` is for each network operation, and wget tries twenty times by
                // default, waiting between: once, so an unreachable server is given up on.
                c.arg(format!("--timeout={seconds}")).arg("--tries=1");
                if let Some(body) = body {
                    let mut from = std::ffi::OsString::from("--post-file=");
                    from.push(body);
                    c.arg(from);
                    c.arg("--header=Content-Type: application/octet-stream");
                }
                c.arg("-O").arg(out).arg("--").arg(url);
                c
            }
            Downloader::PowerShell => {
                let mut script = String::new();
                // Its progress display slows the transfer itself badly, and nobody sees it here.
                if progress == Progress::Quiet {
                    script.push_str("$ProgressPreference = 'SilentlyContinue'; ");
                }
                // In a `try`, so a failure says its exception's message: the last line of an
                // error record, which is what is read, is `+ FullyQualifiedErrorId : …`.
                script.push_str(
                    "try { Invoke-WebRequest -UseBasicParsing -Uri $env:TRS80_FETCH_URL \
                     -OutFile $env:TRS80_FETCH_OUT -TimeoutSec ",
                );
                script.push_str(&seconds);
                if body.is_some() {
                    script.push_str(
                        " -Method Post -InFile $env:TRS80_FETCH_BODY \
                         -ContentType 'application/octet-stream'",
                    );
                }
                script.push_str(
                    " } catch { [Console]::Error.WriteLine($_.Exception.Message); exit 1 }",
                );
                let mut c = Command::new("powershell");
                c.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
                c.env("TRS80_FETCH_URL", url).env("TRS80_FETCH_OUT", out);
                if let Some(body) = body {
                    c.env("TRS80_FETCH_BODY", body);
                }
                c
            }
        }
    }
}

/// The headers of an exchange as curl reads them from standard input: one a line, the secret
/// ones last.
///
/// `Expect:` with nothing after it stops curl asking leave to send a large body and then waiting
/// a second for an answer that many servers never give.
/// An io failure on this side of a transfer (a temporary file, the tool's output), said as a
/// fetch of `url` that did not happen rather than as bare io text. The query is left off, as
/// `diag` leaves it off, in case it carries something private.
fn named(e: FetchError, url: &str) -> FetchError {
    match e {
        FetchError::Io(source) => FetchError::Failed {
            url: crate::diag::place(url),
            why: Some(source.to_string()),
        },
        other => other,
    }
}

fn header_lines(
    plain: &[(String, String)],
    secret: &[(String, String)],
) -> Result<String, FetchError> {
    let mut lines = String::from("Expect:\n");
    for (name, value) in plain.iter().chain(secret) {
        let broken = |s: &str| s.contains(['\r', '\n']);
        if broken(name) || broken(value) || name.contains(':') || name.trim().is_empty() {
            return Err(FetchError::Header);
        }
        lines.push_str(name);
        lines.push_str(": ");
        lines.push_str(value);
        lines.push('\n');
    }
    Ok(lines)
}

/// What curl is asked to do for one exchange. `keyed` says the exchange carries a secret.
fn curl_exchange(http: &Http, keyed: bool, out: &Path, body: Option<&Path>) -> Command {
    let mut c = Command::new(system_program("curl"));
    // First, or it does nothing: curl would read ~/.curlrc, where one line can turn on
    // redirects, or a trace that writes every header, the key's included, to a file.
    c.arg("-q");
    c.args(["-sS", "--max-time", &http.timeout.to_string()]);
    c.args(["--max-filesize", &http.max_bytes.to_string()]);
    let protocols = if http.cleartext {
        "=http,https"
    } else {
        "=https"
    };
    c.args(["--proto", protocols]);
    if http.follow && !keyed {
        c.args(["-L", "--proto-redir", protocols]);
    }
    c.args(["-H", "@-"]);
    match (body, http.method) {
        (Some(body), _) => {
            let mut from = std::ffi::OsString::from("@");
            from.push(body);
            c.arg("--data-binary").arg(from);
        }
        (None, Method::Post) => {
            c.args(["-X", "POST"]);
        }
        (None, Method::Get) => {}
    }
    // No `-f`: an error's body is the reason for it. The status comes back on stdout.
    c.args(["-w", "%{http_code}"]);
    c.arg("-o").arg(out).arg("--url").arg(&http.url);
    c
}

/// A temporary file of one transfer's own, removed when it is dropped.
struct Temp(PathBuf);

impl Temp {
    /// A path in the temp folder nobody can guess: the process id and a counter, as before, so
    /// two transfers at once never collide, and a random part, so nobody can make the file or
    /// a link at that name first and hold the transfer up.
    fn new(what: &str) -> Temp {
        use std::hash::BuildHasher;
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        // Seeded afresh from the system's randomness on every call; nothing here needs more.
        let random = std::collections::hash_map::RandomState::new().hash_one(n);
        let mut path = std::env::temp_dir();
        path.push(format!(
            "trs80-fetch-{random:016x}-{}-{n}.{what}",
            std::process::id()
        ));
        Temp(path)
    }

    /// A temporary file made now, and open for writing, which only this user can read. It is
    /// refused if anything is at its path already, so a file or link planted there first
    /// cannot catch what is written into it.
    fn create(what: &str) -> std::io::Result<(Temp, std::fs::File)> {
        let temp = Temp::new(what);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(&temp.0)?;
        Ok((temp, file))
    }
}

/// Run a program with `input` on its standard input, and wait for everything it says.
///
/// A program that has already given up stops reading, which is a broken pipe here and not an
/// error: why it gave up is on its stderr, in what comes back.
pub(crate) fn run_with_input(command: &mut Command, input: &[u8]) -> std::io::Result<Output> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        match stdin.write_all(input) {
            Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => return Err(e),
            _ => {}
        }
    }
    child.wait_with_output()
}

/// Run a transfer, and stop it if it outlasts `limit`; `None` when it had to be stopped.
///
/// curl's `--max-time` bounds a whole transfer, but wget's `--timeout` bounds each network
/// operation and PowerShell's each read, so either could hold a caller many times its limit:
/// a store worker, for minutes. `quiet` keeps what the tool says on stderr, for the error;
/// otherwise it speaks to the terminal, where someone is watching.
fn run_within(
    command: &mut Command,
    quiet: bool,
    limit: std::time::Duration,
) -> std::io::Result<Option<(std::process::ExitStatus, Vec<u8>)>> {
    use std::io::Read;
    if quiet {
        command.stdout(Stdio::null()).stderr(Stdio::piped());
    }
    let mut child = command.spawn()?;
    // Read as it comes, on a thread of its own, so a tool with a lot to say cannot fill the
    // pipe and stall while this waits on it.
    let said = child.stderr.take().map(|mut e| {
        std::thread::spawn(move || {
            let mut v = Vec::new();
            let _ = e.read_to_end(&mut v);
            v
        })
    });
    let deadline = std::time::Instant::now() + limit;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    let said = said.and_then(|t| t.join().ok()).unwrap_or_default();
    Ok(status.map(|s| (s, said)))
}

/// Where to start a helper program that is handed a key: a key store's program, or curl
/// carrying a request with a key in its headers.
///
/// From the system's own folder where the platform has one, never by a bare name looked up on
/// `PATH`, where a writable folder early in it could put a program of its own that reads
/// every key it is given: `security` and `curl` from `/usr/bin`, and PowerShell and `curl.exe`
/// from Windows' System32. Anything else, and any of those that is not where the system keeps
/// it, such as `secret-tool` and a Linux `curl` installed elsewhere, by name. A plain download
/// carries no key and keeps to `PATH`, so a machine's own curl or wget still serves it.
pub(crate) fn system_program(name: &str) -> std::ffi::OsString {
    let fixed = if cfg!(windows) {
        let system = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
            .join("System32");
        match name {
            "powershell" => Some(system.join(r"WindowsPowerShell\v1.0\powershell.exe")),
            "curl" => Some(system.join("curl.exe")),
            _ => None,
        }
    } else {
        matches!(name, "security" | "curl").then(|| Path::new("/usr/bin").join(name))
    };
    match fixed {
        Some(path) if path.is_file() => path.into_os_string(),
        _ => name.into(),
    }
}

/// The last thing a program said, reading `streams` in order as one: its reason for failing.
/// What to say when [`downloader`] finds nothing: the tools it looks for on this system, as
/// one sentence. It named PowerShell everywhere, though it is looked for on Windows alone, and
/// was worded three ways.
pub fn none_found() -> &'static str {
    if cfg!(windows) {
        "no curl, wget or PowerShell was found"
    } else {
        "no curl or wget was found"
    }
}

pub(crate) fn last_said(streams: &[&[u8]]) -> Option<String> {
    streams.iter().rev().find_map(|s| {
        String::from_utf8_lossy(s)
            .lines()
            .map(str::trim)
            .rfind(|l| !l.is_empty())
            .map(String::from)
    })
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With no downloader, the sentence names only what this system would have used: it named
    /// PowerShell everywhere, though it is looked for on Windows alone, and said it three ways.
    #[test]
    fn no_downloader_names_what_this_system_would_use() {
        assert_eq!(none_found().contains("PowerShell"), cfg!(windows));
        assert!(none_found().starts_with("no curl"), "{}", none_found());
    }

    /// wget and PowerShell say why a transfer failed. wget ran with `-q`, which hid its error
    /// lines, and PowerShell's last line was the least telling of its error record.
    #[test]
    fn wget_and_powershell_say_why() {
        let args = |d: Downloader| -> Vec<String> {
            d.command("https://x/y", Path::new("out"), None, Progress::Quiet)
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        let wget = args(Downloader::Wget);
        assert!(wget.contains(&"-nv".to_string()) && !wget.contains(&"-q".to_string()));
        let ps = args(Downloader::PowerShell).join(" ");
        assert!(
            ps.contains("catch") && ps.contains("Exception.Message"),
            "{ps}"
        );
    }

    fn args(c: &Command) -> Vec<String> {
        c.get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    const URL: &str = "https://example.org/api/call";

    #[test]
    fn curl_is_given_the_url_as_the_url() {
        let c = Downloader::Curl.command(
            URL,
            Path::new("/tmp/out"),
            Some(Path::new("/tmp/b")),
            Progress::Quiet,
        );
        let a = args(&c);
        // First, or curl reads ~/.curlrc, where one line can turn on redirects to anywhere or
        // a trace of the whole transfer. And an https download stays https through redirects.
        assert_eq!(a[0], "-q", "{a:?}");
        for pair in [["--proto", "=https"], ["--proto-redir", "=https"]] {
            assert!(
                a.windows(2).any(|w| w == pair),
                "{pair:?} missing from {a:?}"
            );
        }
        let at = a.iter().position(|x| x == "--url").unwrap();
        assert_eq!(a[at + 1], URL);
        assert_eq!(at + 2, a.len(), "nothing after it");
        assert!(a.contains(&String::from("@/tmp/b")), "{a:?}");
        assert!(a.contains(&String::from("--max-time")) && a.contains(&String::from("30")));
        assert!(a.contains(&String::from("-sS")));
    }

    /// A download's temporary files are made new, private to this user, under names nobody
    /// can guess. They were named from the process id and a counter and written with a plain
    /// write, so on a shared temp folder a link planted at the next name was followed.
    #[test]
    fn a_downloads_temporary_files_are_private_and_unguessable() {
        let (one, _) = Temp::create("body").unwrap();
        let (two, _) = Temp::create("body").unwrap();
        let name = |t: &Temp| t.0.file_name().unwrap().to_string_lossy().into_owned();
        let plain = format!("trs80-fetch-{}-", std::process::id());
        assert!(!name(&one).starts_with(&plain), "{}", name(&one));
        assert_ne!(name(&one), name(&two));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&one.0).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{mode:o}");
        }
    }

    /// Why a tool failed is the last thing it said, on stderr or, failing that, stdout.
    #[test]
    fn the_last_thing_a_tool_said_is_why_it_failed() {
        assert_eq!(
            last_said(&[b"curl: (6) one\ncurl: (7) two\n\n  \n"]).as_deref(),
            Some("curl: (7) two")
        );
        assert_eq!(
            last_said(&[b"\n", b"from stdout\n"]).as_deref(),
            Some("from stdout")
        );
        assert_eq!(last_said(&[b"", b" "]), None);
    }

    /// A transfer that outlasts its limit is stopped, whatever the tool does about its own.
    #[cfg(unix)]
    #[test]
    fn a_transfer_that_outlasts_its_limit_is_stopped() {
        let started = std::time::Instant::now();
        let mut slow = Command::new("sleep");
        slow.arg("30");
        let run = run_within(&mut slow, true, std::time::Duration::from_secs(1)).unwrap();
        assert!(run.is_none(), "it ran to the end");
        assert!(started.elapsed() < std::time::Duration::from_secs(10));

        let mut quick = Command::new("sh");
        quick.args(["-c", "echo why >&2; exit 3"]);
        let (status, said) = run_within(&mut quick, true, std::time::Duration::from_secs(10))
            .unwrap()
            .expect("it finished");
        assert_eq!(status.code(), Some(3));
        assert_eq!(said, b"why\n");
    }

    #[test]
    fn wget_takes_the_url_after_the_end_of_its_options() {
        let c = Downloader::Wget.command(URL, Path::new("/tmp/out"), None, Progress::Bar);
        let a = args(&c);
        assert_eq!(&a[a.len() - 2..], ["--", URL]);
        assert!(a.contains(&String::from("--timeout=300")));
        // Once: by default wget tries twenty times, each with its own timeout.
        assert!(a.contains(&String::from("--tries=1")));
        assert!(a.contains(&String::from("--show-progress")));
        assert!(!a.iter().any(|x| x.starts_with("--post-file")));
    }

    /// PowerShell reads its command as code, so the URL never goes in it.
    #[test]
    fn powershell_reads_the_url_from_the_environment() {
        let evil = r"https://example.org/'; Remove-Item -Recurse C:\; '";
        let c = Downloader::PowerShell.command(
            evil,
            Path::new("C:\\t\\out"),
            Some(Path::new("C:\\t\\b")),
            Progress::Quiet,
        );
        let script = args(&c).last().unwrap().clone();
        assert!(!script.contains("example.org"), "{script}");
        assert!(script.contains("$env:TRS80_FETCH_URL"));
        assert!(script.contains("-Method Post"));
        let url = c
            .get_envs()
            .find(|(k, _)| *k == "TRS80_FETCH_URL")
            .and_then(|(_, v)| v)
            .unwrap();
        assert_eq!(url, evil);
    }

    /// Two transfers at once never share a temporary file.
    #[test]
    fn every_transfer_has_files_of_its_own() {
        let names: Vec<PathBuf> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..8)
                .map(|_| {
                    s.spawn(|| {
                        (0..50)
                            .map(|_| Temp::new("out").0.clone())
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            handles
                .into_iter()
                .flat_map(|h| h.join().unwrap())
                .collect()
        });
        let distinct: std::collections::HashSet<_> = names.iter().collect();
        assert_eq!(distinct.len(), names.len());
    }

    /// curl is told the most an answer may be, and an answer past it is refused before it
    /// is read: no transfer had a ceiling, so a hostile or broken server could fill memory.
    #[test]
    fn curl_is_told_the_most_an_answer_may_be() {
        let mut http = exchange_of("https://example.org/");
        http.max_bytes = 4096;
        let c = curl_exchange(&http, false, Path::new("out"), None);
        let a: Vec<String> = c
            .get_args()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        let at = a
            .iter()
            .position(|s| s == "--max-filesize")
            .expect("a ceiling");
        assert_eq!(a[at + 1], "4096");

        let dir = std::env::temp_dir().join(format!("trs80-most-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("answer");
        std::fs::write(&file, vec![b'x'; 5000]).unwrap();
        let read = read_at_most(&file, 4096, "https://example.org/");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            matches!(read, Err(FetchError::TooLarge { most: 4096, .. })),
            "{read:?}"
        );
    }

    /// curl, which an exchange hands its headers and so its key, is the system's own where the
    /// system has one, not whatever comes first on `PATH`. A plain download, which carries no
    /// key, is left to `PATH`.
    #[cfg(target_os = "macos")]
    #[test]
    fn curl_is_the_systems_own() {
        let c = curl_exchange(
            &exchange_of("https://example.org/"),
            true,
            Path::new("o"),
            None,
        );
        assert_eq!(c.get_program(), "/usr/bin/curl");
        let c = Downloader::Curl.command(URL, Path::new("o"), None, Progress::Quiet);
        assert_eq!(c.get_program(), "curl");
    }

    fn exchange_of(url: &str) -> Http {
        Http {
            max_bytes: 1 << 20,
            method: Method::Post,
            url: url.to_string(),
            headers: vec![("content-type".into(), "application/json".into())],
            body: Some(br#"{"q":1}"#.to_vec()),
            timeout: 20,
            follow: true,
            cleartext: false,
        }
    }

    fn key() -> Vec<(String, String)> {
        vec![("x-api-key".into(), "sk-test-0123456789".into())]
    }

    /// Every header goes on standard input. An argument is on show to every process on the
    /// machine, and this is where an API key travels.
    #[test]
    fn an_exchange_puts_no_header_on_the_command_line() {
        let http = exchange_of(URL);
        let c = curl_exchange(
            &http,
            true,
            Path::new("/tmp/out"),
            Some(Path::new("/tmp/b")),
        );
        let a = args(&c);
        assert_eq!(a[0], "-q", "it must come first to keep ~/.curlrc out");
        assert_eq!(
            &a[a.len() - 2..],
            ["--url", URL],
            "the URL last, after --url"
        );
        let at = a.iter().position(|x| x == "-H").unwrap();
        assert_eq!(a[at + 1], "@-", "headers from standard input");
        for arg in &a {
            assert!(!arg.contains("sk-test"), "the key is in {arg}");
            assert!(!arg.contains("application/json"), "a header is in {arg}");
        }
        assert!(!a.iter().any(|x| x == "-f"), "an error's body is kept");
        assert!(a.contains(&String::from("@/tmp/b")), "{a:?}");
    }

    /// A redirect would carry the key to wherever it points.
    #[test]
    fn an_exchange_that_carries_a_secret_never_follows_a_redirect() {
        let mut http = exchange_of(URL);
        http.follow = true;
        let keyed = args(&curl_exchange(&http, true, Path::new("o"), None));
        assert!(!keyed.contains(&String::from("-L")), "{keyed:?}");
        let keyless = args(&curl_exchange(&http, false, Path::new("o"), None));
        assert!(keyless.contains(&String::from("-L")), "{keyless:?}");
        http.follow = false;
        let asked_not = args(&curl_exchange(&http, false, Path::new("o"), None));
        assert!(!asked_not.contains(&String::from("-L")), "{asked_not:?}");
    }

    #[test]
    fn plain_http_only_when_it_is_asked_for() {
        let mut http = exchange_of(URL);
        let a = args(&curl_exchange(&http, false, Path::new("o"), None));
        let at = a.iter().position(|x| x == "--proto").unwrap();
        assert_eq!(a[at + 1], "=https");
        http.cleartext = true;
        let a = args(&curl_exchange(&http, false, Path::new("o"), None));
        let at = a.iter().position(|x| x == "--proto").unwrap();
        assert_eq!(a[at + 1], "=http,https");
    }

    /// A line break in a header would end it and begin another, of the sender's choosing.
    #[test]
    fn a_header_that_would_break_its_line_is_refused() {
        let ok = header_lines(&[("a".into(), "b".into())], &key()).unwrap();
        assert_eq!(ok, "Expect:\na: b\nx-api-key: sk-test-0123456789\n");
        for (name, value) in [
            ("a", "b\r\nx-evil: 1"),
            ("a", "b\nc"),
            ("a\nb", "c"),
            ("a: b", "c"),
            ("", "c"),
        ] {
            let bad = header_lines(&[(name.into(), value.into())], &[]);
            assert!(
                matches!(bad, Err(FetchError::Header)),
                "{name:?}: {value:?}"
            );
            let bad = header_lines(&[], &[(name.into(), value.into())]);
            assert!(
                matches!(bad, Err(FetchError::Header)),
                "secret {name:?}: {value:?}"
            );
        }
    }

    #[test]
    fn only_curl_makes_an_exchange() {
        for tool in [Downloader::Wget, Downloader::PowerShell] {
            let err = tool.exchange(&exchange_of(URL), &key()).unwrap_err();
            assert!(matches!(err, FetchError::NeedsCurl), "{err}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn what_an_exchange_writes_down_only_this_user_can_read() {
        use std::os::unix::fs::PermissionsExt;
        let (file, _) = Temp::create("check").unwrap();
        let mode = std::fs::metadata(&file.0).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        // And a second file is never made over one already there.
        let taken = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&file.0);
        assert!(taken.is_err());
    }

    /// A server on this machine that answers one request with `401` and a JSON body, and hands
    /// back the request it was sent.
    fn refusing_server() -> (String, std::thread::JoinHandle<String>) {
        use std::io::{BufRead, BufReader, Read};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/models", listener.local_addr().unwrap());
        let served = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                request.push_str(&line);
                if line == "\r\n" || line.is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            request.push_str(&String::from_utf8_lossy(&body));
            let answer =
                r#"{"error":{"type":"authentication_error","message":"invalid x-api-key"}}"#;
            let mut stream = stream;
            write!(
                stream,
                "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            )
            .unwrap();
            request
        });
        (url, served)
    }

    /// An answer past the ceiling, from a server on this machine, fails the exchange: once
    /// when the server says how long it is, which curl refuses outright, and once when it does
    /// not, which is measured before anything is read.
    #[test]
    fn an_answer_past_the_ceiling_fails_the_exchange() {
        use std::io::{BufRead, BufReader};
        if downloader() != Some(Downloader::Curl) {
            eprintln!("no curl; skipping");
            return;
        }
        for says_its_length in [true, false] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/", listener.local_addr().unwrap());
            let served = std::thread::spawn(move || {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                }
                let body = vec![b'x'; 5000];
                let length = if says_its_length {
                    format!("Content-Length: {}\r\n", body.len())
                } else {
                    String::new()
                };
                let mut stream = stream;
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\n{length}Connection: close\r\n\r\n"
                );
                let _ = stream.write_all(&body);
            });
            let mut http = exchange_of(&url);
            http.cleartext = true;
            http.max_bytes = 4096;
            let answer = Downloader::Curl.exchange(&http, &[]);
            let _ = served.join();
            assert!(
                answer.is_err(),
                "length given: {says_its_length}: {answer:?}"
            );
        }
    }

    /// The whole exchange, against a server on this machine: the refusal comes back as a
    /// status and a body to read, not as an error with nothing in it.
    #[test]
    fn an_exchange_brings_back_an_error_status_and_its_body() {
        if downloader() != Some(Downloader::Curl) {
            eprintln!("no curl; skipping");
            return;
        }
        let (url, served) = refusing_server();
        let mut http = exchange_of(&url);
        http.cleartext = true;
        let reply = Downloader::Curl.exchange(&http, &key()).unwrap();
        assert_eq!(reply.status, 401);
        assert_eq!(
            String::from_utf8_lossy(&reply.body),
            r#"{"error":{"type":"authentication_error","message":"invalid x-api-key"}}"#
        );
        let request = served.join().unwrap().to_ascii_lowercase();
        assert!(request.starts_with("post /v1/models "), "{request}");
        assert!(
            request.contains("x-api-key: sk-test-0123456789\r\n"),
            "{request}"
        );
        assert!(
            request.contains("content-type: application/json\r\n"),
            "{request}"
        );
        assert!(!request.contains("expect:"), "{request}");
        assert!(request.ends_with(r#"{"q":1}"#), "{request}");
    }

    /// Plain `http://` is refused unless it was asked for, before anything is sent.
    #[test]
    fn plain_http_is_refused_unless_asked_for() {
        if downloader() != Some(Downloader::Curl) {
            eprintln!("no curl; skipping");
            return;
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let err = Downloader::Curl
            .exchange(&exchange_of(&url), &key())
            .unwrap_err();
        assert!(matches!(err, FetchError::Failed { .. }), "{err}");
    }

    /// curl reads `file://` URLs, which lets the whole transfer run with no network at all:
    /// what comes back is the file, and a missing file is an error that says why. Unix only,
    /// where a temporary path is already the path part of such a URL.
    #[cfg(unix)]
    #[test]
    fn a_transfer_brings_back_the_bytes_or_the_reason() {
        if downloader() != Some(Downloader::Curl) {
            eprintln!("no curl; skipping");
            return;
        }
        let file = Temp::new("source");
        std::fs::write(&file.0, [0u8, 1, 2, 0xFF]).unwrap();
        let url = format!("file://{}", file.0.display());
        let got = Downloader::Curl.get(&url, Progress::Quiet).unwrap();
        assert_eq!(got, [0, 1, 2, 0xFF]);

        let missing = format!("file://{}.missing", file.0.display());
        let err = Downloader::Curl.get(&missing, Progress::Quiet).unwrap_err();
        let FetchError::Failed { why: Some(why), .. } = &err else {
            panic!("{err}");
        };
        assert!(why.contains("curl"), "{why}");
    }
}
