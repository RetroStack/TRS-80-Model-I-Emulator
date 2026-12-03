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
    /// Bigger than [`MAX_UPLOAD`], or past this run's budget.
    TooBig,
    /// Something is already called that.
    Exists,
    Io(std::io::Error),
}

impl std::fmt::Display for UploadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UploadError::Name(why) => write!(f, "{why}"),
            UploadError::Unreadable(why) => write!(f, "{why}"),
            UploadError::TooBig => write!(f, "too large"),
            UploadError::Exists => write!(f, "a file of that name is already here"),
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

    /// A fresh directory under the system temp dir, named for this process.
    ///
    /// The default, because an upload is a thing you are doing now rather than a thing
    /// you are collecting, and a folder that quietly accumulates other people's files
    /// between runs is a surprise.
    ///
    /// It is emptied **when a run starts**, which is the guarantee that actually holds:
    /// `Drop` removes it too, but a server is normally ended with a signal and `Drop`
    /// does not run for one. What is promised is that a run never begins with someone
    /// else's files in it, and that what is left behind is under the directory the
    /// system already cleans.
    pub fn scratch() -> std::io::Result<UploadDir> {
        let mut path = std::env::temp_dir();
        path.push(format!("trs80-uploads-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700));
        }
        Self::wrap(path, true)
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
            return Err(UploadError::TooBig);
        }
        if self.used.load(Ordering::Relaxed) + len as u64 > BUDGET {
            return Err(UploadError::TooBig);
        }
        let name = self.plan(asked)?;
        // `Root::resolve` rather than `self.path.join`: it refuses a symlink, which is
        // the hole a name check cannot close on its own.
        let path = self
            .root
            .resolve(Path::new(&name))
            .map_err(|_| UploadError::Name("that name cannot be written here"))?;

        // `create_new`, so an upload never lands on top of something already here.
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(UploadError::Exists)
            }
            Err(e) => return Err(UploadError::Io(e)),
        };

        let mut left = len;
        let mut buf = [0u8; 64 << 10];
        while left > 0 {
            let want = buf.len().min(left);
            let got = body.read(&mut buf[..want]).map_err(UploadError::Io)?;
            if got == 0 {
                // The peer promised more than it sent. Do not leave a short file behind
                // looking like a complete one.
                let _ = std::fs::remove_file(&path);
                return Err(UploadError::Name("the body was shorter than it claimed"));
            }
            file.write_all(&buf[..got]).map_err(UploadError::Io)?;
            left -= got;
        }
        file.flush().map_err(UploadError::Io)?;
        self.used.fetch_add(len as u64, Ordering::Relaxed);
        Ok(path)
    }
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

    fn dir() -> UploadDir {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "trs80-uptest-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&p);
        UploadDir::at(&p).unwrap()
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

    #[test]
    fn a_body_over_the_cap_is_refused_before_it_is_written() {
        let d = dir();
        let mut body = std::io::repeat(0u8);
        let err = d.accept("game.cas", MAX_UPLOAD + 1, &mut body);
        assert!(matches!(err, Err(UploadError::TooBig)));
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

        // And a fresh one under the same name starts empty, which is the guarantee that
        // survives a server that was killed rather than closed.
        let d = UploadDir::scratch().unwrap();
        std::fs::write(d.path().join("left-over.cas"), b"x").unwrap();
        let again = UploadDir::scratch().unwrap();
        assert_eq!(std::fs::read_dir(again.path()).unwrap().count(), 0);
    }
}
