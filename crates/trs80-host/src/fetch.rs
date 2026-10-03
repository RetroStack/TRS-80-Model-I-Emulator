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

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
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
    fn seconds(self) -> u32 {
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
    #[error("{tool} could not be run: {source}")]
    Run {
        tool: &'static str,
        source: std::io::Error,
    },
    /// The tool ran and failed. `why` is the last thing it said, when it said anything.
    #[error("could not fetch {url}{}", why.as_deref().map(|w| format!(": {w}")).unwrap_or_default())]
    Failed { url: String, why: Option<String> },
    #[error("{0}")]
    Io(#[from] std::io::Error),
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

    fn fetch(
        self,
        url: &str,
        body: Option<&[u8]>,
        progress: Progress,
    ) -> Result<Vec<u8>, FetchError> {
        // To a file rather than stdout: PowerShell has no clean binary stdout, and a transfer
        // that stopped early is easier to spot as a short file than as a short pipe.
        let out = Temp::new("out");
        let sent = match body {
            Some(bytes) => {
                let file = Temp::new("body");
                std::fs::write(&file.0, bytes)?;
                Some(file)
            }
            None => None,
        };
        let mut command = self.command(url, &out.0, sent.as_ref().map(|f| f.0.as_path()), progress);
        let run = match progress {
            Progress::Bar => command.status().map(|status| (status, Vec::new())),
            Progress::Quiet => command
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .output()
                .map(|o| (o.status, o.stderr)),
        };
        let (status, said) = run.map_err(|source| FetchError::Run {
            tool: self.name(),
            source,
        })?;
        if !status.success() {
            let said = String::from_utf8_lossy(&said);
            let why = said
                .lines()
                .map(str::trim)
                .rfind(|l| !l.is_empty())
                .map(String::from);
            return Err(FetchError::Failed {
                url: url.to_string(),
                why,
            });
        }
        Ok(std::fs::read(&out.0)?)
    }

    /// What the tool is asked to do for one transfer.
    fn command(self, url: &str, out: &Path, body: Option<&Path>, progress: Progress) -> Command {
        let seconds = progress.seconds().to_string();
        match self {
            Downloader::Curl => {
                let mut c = Command::new("curl");
                // `-f` fails on an HTTP error rather than saving the error page as the answer.
                c.args(["-fL", "--max-time", &seconds]);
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
                c.arg("-q");
                if progress == Progress::Bar {
                    c.arg("--show-progress");
                }
                c.arg(format!("--timeout={seconds}"));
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
                script.push_str(
                    "Invoke-WebRequest -UseBasicParsing -Uri $env:TRS80_FETCH_URL \
                     -OutFile $env:TRS80_FETCH_OUT -TimeoutSec ",
                );
                script.push_str(&seconds);
                if body.is_some() {
                    script.push_str(
                        " -Method Post -InFile $env:TRS80_FETCH_BODY \
                         -ContentType 'application/octet-stream'",
                    );
                }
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

/// A temporary file of one transfer's own, removed when it is dropped.
struct Temp(PathBuf);

impl Temp {
    fn new(what: &str) -> Temp {
        // The process ID alone is not enough once two transfers run at once.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut path = std::env::temp_dir();
        path.push(format!("trs80-fetch-{}-{n}.{what}", std::process::id()));
        Temp(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let at = a.iter().position(|x| x == "--url").unwrap();
        assert_eq!(a[at + 1], URL);
        assert_eq!(at + 2, a.len(), "nothing after it");
        assert!(a.contains(&String::from("@/tmp/b")), "{a:?}");
        assert!(a.contains(&String::from("--max-time")) && a.contains(&String::from("30")));
        assert!(a.contains(&String::from("-sS")));
    }

    #[test]
    fn wget_takes_the_url_after_the_end_of_its_options() {
        let c = Downloader::Wget.command(URL, Path::new("/tmp/out"), None, Progress::Bar);
        let a = args(&c);
        assert_eq!(&a[a.len() - 2..], ["--", URL]);
        assert!(a.contains(&String::from("--timeout=300")));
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
