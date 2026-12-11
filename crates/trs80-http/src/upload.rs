//! Taking a file from a browser, which is the one thing here that writes to your disk.
//!
//! Every other route reads the machine or drives it. This one accepts bytes from a peer
//! and puts them on the filesystem, so it is held to a different standard than
//! `POST /tool` — and the differences are deliberate rather than incidental:
//!
//! - **The token is required even on loopback.** `Server::may_view` lets any request
//!   through whose `Host` is loopback, with no token at all. For reading a screen
//!   that is the accepted model; for writing a file it means any other process on the
//!   machine — any script, any other user on a shared box — could `curl` a file onto your
//!   disk. So this route checks the token itself.
//! - **Off-loopback it is refused unless asked for.** `--bind 0.0.0.0` is already a
//!   deliberate act, and its blast radius should not silently grow from "drive this
//!   machine" to "write files here". `trs80 serve --allow-upload` is the second
//!   deliberate act.
//! - **The destination is its own directory, wrapped in a [`Root`].** Not the media
//!   folder, which is a curated collection that should not fill with whatever a browser
//!   sent; and emphatically not `--file-root`, which is the agent's sandbox — bytes a
//!   stranger chose, landing where a model reads files, is the exact path
//!   `trs80_agent::root`'s threat model exists to close.
//! - **The name is refused, not repaired.** A "sanitised" name is a rule nobody can
//!   state; each of these is a yes or a no, and `Root::resolve` supplies the one check a
//!   hand-rolled sanitiser always misses — a pre-existing symlink at the destination,
//!   which `fs::write` would happily follow.
//!
//! The uploads directory is added to the media library's search path, so a file that
//! arrives here is offered by the same picker as everything else rather than needing a
//! route of its own to load it.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use trs80_agent::root::Root;

/// Most bytes one upload may carry.
///
/// Its own constant rather than a raised `MAX_BODY`: the largest thing in a games folder
/// is about a megabyte of `.wav`, a double-density disk image can be several, and
/// `POST /tool` has no business accepting either.
pub const MAX_UPLOAD: usize = 8 << 20;

/// Most bytes one run may accept in total, so a token holder cannot fill the disk one
/// upload at a time.
const BUDGET: u64 = 64 << 20;

/// Where uploads land, and the accounting that keeps them bounded.
pub struct UploadDir {
    root: Root,
    path: PathBuf,
    used: AtomicU64,
    counter: AtomicU64,
    /// Whether to delete the directory on the way out. True for the scratch directory
    /// this makes itself, false for one the operator named and may want to keep.
    ///
    /// Best effort only — see [`UploadDir::scratch`]. The load-bearing cleanup is the
    /// one at startup.
    temporary: bool,
}

#[derive(Debug)]
pub enum UploadError {
    /// The name is not one this will write.
    Name(&'static str),
    /// Not a file the machine reads, with the library's reason.
    Unreadable(String),
    /// Bigger than [`MAX_UPLOAD`]: a smaller file would pass.
    TooLarge,
    /// Past this run's budget, which only a restart clears.
    Spent,
    /// Something is already called that.
    Exists,
    /// The body ended before its Content-Length said it would.
    Truncated,
    Io(std::io::Error),
}

impl std::error::Error for UploadError {}

impl std::fmt::Display for UploadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UploadError::Name(why) => write!(f, "{why}"),
            UploadError::Unreadable(why) => write!(f, "{why}"),
            UploadError::TooLarge => write!(
                f,
                "larger than the {} MB an upload may be",
                MAX_UPLOAD >> 20
            ),
            UploadError::Spent => write!(
                f,
                "this server has taken the {} MB of uploads it accepts in a run; restart it \
                 to send more",
                BUDGET >> 20
            ),
            UploadError::Exists => write!(f, "a file of that name is already here"),
            UploadError::Truncated => {
                write!(f, "the body was shorter than its Content-Length said")
            }
            UploadError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl UploadDir {
    /// A directory of the operator's choosing.
    pub fn at(path: impl AsRef<Path>) -> std::io::Result<UploadDir> {
        let path = path.as_ref().to_path_buf();
        std::fs::create_dir_all(&path)?;
        Self::wrap(path, false)
    }

    /// A fresh directory under the system temp dir, made new for this run.
    ///
    /// The default, because an upload is a thing you are doing now rather than a thing
    /// you are collecting, and a folder that quietly accumulates other people's files
    /// between runs is a surprise.
    ///
    /// Its name has a random part and it is made new, readable only by this user, so no
    /// one can have made it first. Named for the process id and taken over if it was
    /// already there, it could be made in advance on a shared `/tmp` by another user, who
    /// could then read the uploads and plant files the media picker offers. Each run
    /// starts in an empty folder of its own; `Drop` removes it, but a server ended with a
    /// signal never runs `Drop`, and what is left is under the directory the system cleans.
    pub fn scratch() -> std::io::Result<UploadDir> {
        let base = std::env::temp_dir();
        for _ in 0..100 {
            let mut random = [0u8; 8];
            getrandom::fill(&mut random).map_err(|e| std::io::Error::other(e.to_string()))?;
            let suffix: String = random.iter().map(|b| format!("{b:02x}")).collect();
            let path = base.join(format!("trs80-uploads-{suffix}"));
            // Owner-only where the platform has modes; elsewhere the folder's random name is
            // what keeps it private. One binding per platform, so neither builds with a warning.
            #[cfg(unix)]
            let made = {
                use std::os::unix::fs::DirBuilderExt;
                let mut made = std::fs::DirBuilder::new();
                made.mode(0o700);
                made
            };
            #[cfg(not(unix))]
            let made = std::fs::DirBuilder::new();
            match made.create(&path) {
                Ok(()) => {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))?;
                    }
                    return Self::wrap(path, true);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "no free name for an upload folder",
        ))
    }

    fn wrap(path: PathBuf, temporary: bool) -> std::io::Result<UploadDir> {
        let root = Root::new(&path)?;
        let path = root.path().to_path_buf();
        Ok(UploadDir {
            root,
            path,
            used: AtomicU64::new(0),
            counter: AtomicU64::new(0),
            temporary,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether a name is one this will write, and what it will be called on disk.
    ///
    /// Every rule refuses rather than repairs, so the answer to "what happens to my
    /// file" is a sentence and not a transformation. The counter prefix means the name
    /// on disk is never wholly the caller's, even after all of them pass.
    pub fn plan(&self, asked: &str) -> Result<String, UploadError> {
        // A name, not a path. Anything with a separator or a `..` is refused outright,
        // rather than reduced to its last component — a caller that sent one meant
        // something, and quietly doing something else is worse than saying no.
        if Path::new(asked).file_name().and_then(|n| n.to_str()) != Some(asked) {
            return Err(UploadError::Name("send a file name, not a path"));
        }
        if asked.is_empty() || asked.len() > 64 {
            return Err(UploadError::Name("the name must be 1 to 64 characters"));
        }
        if asked.starts_with('.') {
            return Err(UploadError::Name("the name must not begin with a dot"));
        }
        if !asked
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
        {
            return Err(UploadError::Name(
                "the name may hold only letters, digits, dot, dash and underscore",
            ));
        }
        // And it has to be something the machine can actually read, or it would sit
        // there being offered by a picker that cannot load it.
        let media = trs80_host::Media::of_path(Path::new(asked));
        if let Some(why) = media.why_not() {
            return Err(UploadError::Unreadable(why));
        }
        let n = self.counter.fetch_add(1, Ordering::Relaxed);
        Ok(format!("{n:03}-{asked}"))
    }

    /// Write one upload, streaming rather than buying the claimed length up front.
    ///
    /// `Content-Length` is a claim by the peer, and one thread per connection allocating
    /// it before a byte arrives is a memory-exhaustion knob — an allocation failure here
    /// aborts the process and takes the machine thread with it, which is the lesson
    /// `MAX_LINE` already records. So the body is copied in fixed chunks and the total
    /// checked as it goes.
    pub fn accept(
        &self,
        asked: &str,
        len: usize,
        body: &mut impl Read,
    ) -> Result<PathBuf, UploadError> {
        if len > MAX_UPLOAD {
            return Err(UploadError::TooLarge);
        }
        // Reserved before a byte is written, and given back if the upload fails. Checked
        // before the copy and charged after it, the budget let every upload in flight at
        // once through.
        let claim = len as u64;
        self.used
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |used| {
                (used + claim <= BUDGET).then_some(used + claim)
            })
            .map_err(|_| UploadError::Spent)?;
        let stored = self.store(asked, len, body);
        if stored.is_err() {
            self.used.fetch_sub(claim, Ordering::SeqCst);
        }
        stored
    }

    /// Write one upload under a name of its own, leaving nothing behind if it fails.
    fn store(&self, asked: &str, len: usize, body: &mut impl Read) -> Result<PathBuf, UploadError> {
        // `create_new`, so an upload never lands on top of something already here. A name
        // that is taken — a folder kept from an earlier run, whose counter started again at
        // zero — takes the next number rather than refusing the upload.
        let mut taken = 0;
        let (path, mut file) = loop {
            let name = self.plan(asked)?;
            // `Root::resolve` rather than `self.path.join`: it refuses a symlink, which is
            // the hole a name check cannot close on its own.
            let path = self
                .root
                .resolve(Path::new(&name))
                .map_err(|_| UploadError::Name("that name cannot be written here"))?;
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(f) => break (path, f),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && taken < 1000 => {
                    taken += 1;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    return Err(UploadError::Exists)
                }
                Err(e) => return Err(UploadError::Io(e)),
            }
        };
        // Every way the copy can fail removes the file. Only a body that ran out did; a read
        // that failed (the socket's timeout, a closed tab) or a write that did left a
        // partial file the media picker then offered.
        let written = copy(&mut file, len, body);
        if written.is_err() {
            drop(file);
            let _ = std::fs::remove_file(&path);
        }
        written.map(|()| path)
    }
}

/// Copy `len` bytes of `body` into `file` in fixed chunks.
fn copy(file: &mut std::fs::File, len: usize, body: &mut impl Read) -> Result<(), UploadError> {
    let mut left = len;
    let mut buf = [0u8; 64 << 10];
    while left > 0 {
        let want = buf.len().min(left);
        let got = body.read(&mut buf[..want]).map_err(UploadError::Io)?;
        if got == 0 {
            // The peer promised more than it sent; a short file must not look complete.
            return Err(UploadError::Truncated);
        }
        file.write_all(&buf[..got]).map_err(UploadError::Io)?;
        left -= got;
    }
    file.flush().map_err(UploadError::Io)
}

impl Drop for UploadDir {
    fn drop(&mut self) {
        if self.temporary {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A body shorter than its Content-Length is said to be short, not filed as a bad name.
    #[test]
    fn a_short_body_is_said_to_be_short() {
        let dir = std::env::temp_dir().join(format!("trs80-short-{}", std::process::id()));
        let d = UploadDir::at(&dir).unwrap();
        let err = d
            .accept("game.cas", 100, &mut std::io::Cursor::new(vec![0u8; 10]))
            .unwrap_err();
        assert!(matches!(err, UploadError::Truncated), "{err}");
        assert!(err.to_string().contains("shorter"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn dir() -> UploadDir {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "trs80-uptest-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&p);
        let mut dir = UploadDir::at(&p).unwrap();
        // A test's folder is removed with it, as a scratch folder of the server's own is.
        dir.temporary = true;
        dir
    }

    /// A path is refused, not reduced to its last component.
    #[test]
    fn a_path_is_not_a_name() {
        let d = dir();
        for asked in ["../game.cas", "/etc/passwd", "a/b.cas", "..", "."] {
            let err = d.plan(asked).unwrap_err().to_string();
            assert!(!err.is_empty(), "{asked} was accepted");
        }
    }

    /// A file the machine cannot read is refused with the reason the library gives, which
    /// names what it is. Both were "not a tape, disk or program this machine reads", which is
    /// wrong for a .bin, and says nothing about what would do.
    #[test]
    fn a_file_the_machine_cannot_read_is_refused_with_its_reason() {
        let d = dir();
        let bin = d.plan("game.bin").unwrap_err().to_string();
        assert!(bin.contains("no load address"), "{bin}");
        let txt = d.plan("notes.txt").unwrap_err().to_string();
        assert!(txt.contains(".txt"), "{txt}");
    }

    #[test]
    fn only_names_the_machine_can_read_are_taken() {
        let d = dir();
        assert!(d.plan("game.cas").is_ok());
        assert!(d.plan("prog.cmd").is_ok());
        assert!(d.plan("disk.dsk").is_ok());
        // A raw image has no load address, so it could only ever sit there.
        assert!(d.plan("game.bin").is_err());
        assert!(d.plan("notes.txt").is_err());
        assert!(d.plan("README").is_err());
    }

    #[test]
    fn odd_names_are_refused_with_a_reason() {
        let d = dir();
        assert!(d.plan(".hidden.cas").is_err());
        assert!(d.plan("").is_err());
        assert!(d.plan(&format!("{}.cas", "x".repeat(70))).is_err());
        assert!(d.plan("game;rm -rf.cas").is_err());
        assert!(d.plan("gäme.cas").is_err());
    }

    /// The name on disk is never wholly the caller's, so two uploads of one name are two
    /// files rather than a clobber.
    #[test]
    fn two_uploads_of_one_name_are_two_files() {
        let d = dir();
        let first = d.plan("game.cas").unwrap();
        let second = d.plan("game.cas").unwrap();
        assert_ne!(first, second);
        assert!(first.ends_with("game.cas") && second.ends_with("game.cas"));
    }

    /// A refusal says which limit it hit. Both read "too large": a file over the per-upload
    /// cap, which a smaller file would pass, and a server that has taken its whole budget
    /// for the run, which only a restart clears.
    #[test]
    fn a_refused_upload_says_which_limit_it_hit() {
        let d = dir();
        let big = d.accept("game.cas", MAX_UPLOAD + 1, &mut std::io::repeat(0u8));
        let said = big.unwrap_err().to_string();
        assert!(said.contains("8 MB"), "{said}");
        d.used.store(BUDGET, Ordering::SeqCst);
        let spent = d.accept("game.cas", 10, &mut std::io::Cursor::new(vec![0u8; 10]));
        let said = spent.unwrap_err().to_string();
        assert!(said.contains("64 MB") && said.contains("restart"), "{said}");
    }

    #[test]
    fn a_body_over_the_cap_is_refused_before_it_is_written() {
        let d = dir();
        let mut body = std::io::repeat(0u8);
        let err = d.accept("game.cas", MAX_UPLOAD + 1, &mut body);
        assert!(matches!(err, Err(UploadError::TooLarge)));
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    }

    /// A peer that promises more than it sends leaves nothing behind.
    #[test]
    fn a_short_body_does_not_leave_a_truncated_file() {
        let d = dir();
        let mut body = std::io::Cursor::new(vec![0u8; 10]);
        assert!(d.accept("game.cas", 5000, &mut body).is_err());
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_good_upload_lands_and_reads_back() {
        let d = dir();
        let bytes = vec![7u8; 300];
        let mut body = std::io::Cursor::new(bytes.clone());
        let path = d.accept("game.cas", bytes.len(), &mut body).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert!(path.starts_with(d.path()));
    }

    /// The scratch directory is gone once its handle is, and a new run starts empty.
    ///
    /// Only the second half is a promise: a server ended with a signal never runs `Drop`.
    #[test]
    fn a_scratch_directory_cleans_up_after_itself() {
        let path = {
            let d = UploadDir::scratch().unwrap();
            let p = d.path().to_path_buf();
            assert!(p.is_dir());
            p
        };
        assert!(!path.exists());

        // And a fresh one starts empty, which is the guarantee that survives a server that
        // was killed rather than closed: each run makes a folder of its own.
        let d = UploadDir::scratch().unwrap();
        std::fs::write(d.path().join("left-over.cas"), b"x").unwrap();
        let again = UploadDir::scratch().unwrap();
        assert_eq!(std::fs::read_dir(again.path()).unwrap().count(), 0);
    }

    /// A body whose read fails part way leaves no file behind.
    ///
    /// Only a body that ran out was cleaned up. A read that failed — the socket's timeout, or
    /// the tab closing — returned through `?` and left a partial file, loadable and offered
    /// by the media picker, and never charged to the budget.
    #[test]
    fn a_body_that_fails_part_way_leaves_no_file() {
        struct Breaks(usize);
        impl Read for Breaks {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.0 == 0 {
                    return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "gone"));
                }
                let n = buf.len().min(self.0);
                buf[..n].fill(0);
                self.0 -= n;
                Ok(n)
            }
        }
        let d = dir();
        assert!(d.accept("game.cas", 5000, &mut Breaks(100)).is_err());
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    }

    /// Uploads arriving together cannot together pass the run's budget.
    ///
    /// The budget was checked before the copy and charged after it, so uploads in flight at
    /// once all passed the check.
    #[test]
    fn uploads_at_once_stay_within_the_budget() {
        let d = std::sync::Arc::new(dir());
        let start = std::sync::Arc::new(std::sync::Barrier::new(16));
        let threads: Vec<_> = (0..16)
            .map(|i| {
                let (d, start) = (std::sync::Arc::clone(&d), std::sync::Arc::clone(&start));
                std::thread::spawn(move || {
                    let mut body = std::io::repeat(0u8).take(MAX_UPLOAD as u64);
                    start.wait();
                    d.accept(&format!("g{i}.cas"), MAX_UPLOAD, &mut body)
                        .is_ok()
                })
            })
            .collect();
        let taken = threads
            .into_iter()
            .map(|t| t.join().unwrap())
            .filter(|ok| *ok)
            .count();
        let stored: u64 = std::fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().metadata().unwrap().len())
            .sum();
        assert!(
            stored <= BUDGET,
            "{stored} bytes stored from {taken} uploads"
        );
        assert_eq!(taken as u64, BUDGET / MAX_UPLOAD as u64);
    }

    /// A folder named again on a later run does not refuse the first upload of a name it has.
    ///
    /// The counter starts at zero every run, so re-sending `game.cas` after a restart met
    /// `000-game.cas` and was refused as a name already taken.
    #[test]
    fn a_reused_folder_takes_a_name_it_already_has() {
        let d = dir();
        let old = d.path().join("000-game.cas");
        std::fs::write(&old, b"old").unwrap();
        let again = UploadDir::at(d.path()).unwrap();
        let mut body = std::io::Cursor::new(b"new".to_vec());
        let path = again.accept("game.cas", 3, &mut body).unwrap();
        assert_ne!(path, old.canonicalize().unwrap());
        assert_eq!(std::fs::read(&old).unwrap(), b"old");
    }

    /// The scratch folder is not one another user could have made first.
    ///
    /// It was named for the process id, and an existing folder of that name was taken over,
    /// so on a shared `/tmp` another user could make it first, read the uploads and plant
    /// files the media picker would offer.
    #[test]
    fn the_scratch_folder_is_not_a_guessable_name() {
        let mut predicted = std::env::temp_dir();
        predicted.push(format!("trs80-uploads-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&predicted);
        let d = UploadDir::scratch().unwrap();
        assert_ne!(d.path(), predicted.canonicalize().unwrap());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(d.path()).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        let _ = std::fs::remove_dir_all(&predicted);
    }
}
