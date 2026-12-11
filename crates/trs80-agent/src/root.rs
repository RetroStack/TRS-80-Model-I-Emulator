//! Where the file tool is allowed to read and write.
//!
//! Every path in a `trs80_file` request is chosen by a language model, and a model's
//! input is not trustworthy: a fetched page, a README, or text an untrusted disk image
//! printed to the emulated screen can each carry an instruction. Without a boundary the
//! tool is an arbitrary file read and write running as the user — `load bas` pulls a
//! private key into RAM where `trs80_mem` reads it straight back out, and `save` puts
//! model-chosen bytes at any path the model names.
//!
//! So a request may name paths inside a root and nowhere else. The root defaults to the
//! directory the process started in, which is what an agent working on a project already
//! expects to reach, and `--file-root` moves it.
//!
//! # Why this is not just a string check
//!
//! Refusing `..` and absolute paths catches the obvious shapes and gives a message worth
//! reading, but it is not sufficient on its own: a symlink inside the root can point
//! anywhere, and no amount of inspecting the text of a path will show it. So the resolved
//! path is canonicalised — through its parent, for a file being created — and checked
//! against the root again afterwards. Both halves are needed. The first produces the
//! error a caller can act on; the second is the one that actually holds.
//!
//! Canonicalising through the parent has a gap of its own, which is why a link that does
//! not resolve is refused outright: see [`Root::resolve`].
//!
//! # What this does not stop
//!
//! A **hard link** inside the root to a file outside it. `canonicalize` cannot see
//! through one — there is no link to follow, only a second name for the same inode — so
//! the resolved path is genuinely inside the root and the check passes. Closing that
//! would mean comparing device and inode numbers against the root's subtree on every
//! write, which is a different and much heavier design. It is recorded here rather than
//! left for someone to discover.

use std::path::{Component, Path, PathBuf};

/// The directory a `trs80_file` request may name paths inside.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Root(PathBuf);

/// Why a path was refused.
///
/// Its `Display` is written by hand, on purpose: a `Copy` enum with no cause behind any variant,
/// which `thiserror` would add nothing to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RootError {
    /// An absolute path, or on Windows one that starts at a root or names a drive.
    /// Refused whether or not it happens to fall inside the root, so that the rule is
    /// one a caller can hold in its head.
    Absolute,
    /// The path leaves the root — by `..`, or through a symlink that pointed out.
    Escapes,
    /// The directory to read from or write into is not there.
    NoDirectory,
}

impl core::fmt::Display for RootError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            RootError::Absolute => f.write_str("absolute paths are refused"),
            RootError::Escapes => f.write_str("that path leaves the file root"),
            RootError::NoDirectory => f.write_str("no such directory"),
        }
    }
}

impl core::error::Error for RootError {}

impl Root {
    /// Take a directory as the root, resolving it once so every later comparison is
    /// against a path with no symlinks or `..` left in it.
    pub fn new(dir: impl AsRef<Path>) -> std::io::Result<Root> {
        dir.as_ref().canonicalize().map(Root)
    }

    /// The directory the process started in.
    pub fn current_dir() -> std::io::Result<Root> {
        Root::new(std::env::current_dir()?)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Resolve a request's path against the root, or say why it cannot be.
    pub fn resolve(&self, p: &Path) -> Result<PathBuf, RootError> {
        // Not `is_absolute()`, which on Windows also wants a drive: `/etc/passwd` and
        // `\Windows` are rooted but not absolute there, and `C:name` is a drive with no
        // root. Joining any of the three onto the root throws part of the root away, so
        // each names a place the caller chose rather than one inside it. Asking what the
        // path starts with refuses all of them, and on Unix it is the same question
        // `is_absolute()` asked.
        if matches!(
            p.components().next(),
            Some(Component::Prefix(_) | Component::RootDir)
        ) {
            return Err(RootError::Absolute);
        }
        if p.components().any(|c| c == Component::ParentDir) {
            return Err(RootError::Escapes);
        }
        let joined = self.0.join(p);

        // A file that is being written need not exist yet, but the directory holding it
        // must — so resolve that instead and put the name back afterwards.
        let (probe, tail) = if joined.exists() {
            (joined.clone(), None)
        } else {
            // `exists()` follows symlinks, so a link whose target does not exist reports
            // false and lands here — where only the *parent* is canonicalised and the
            // link's own name is put back unresolved. `fs::write` then follows it, and
            // the bytes leave the root while the caller is told they landed inside it.
            //
            // A link that does resolve is not this case: it takes the branch above and
            // `canonicalize` follows it, so a link pointing out is caught and one
            // pointing to a real file inside the root keeps working.
            if !link_stays_inside(&joined, &self.0) {
                return Err(RootError::Escapes);
            }
            let parent = joined.parent().ok_or(RootError::Escapes)?;
            let name = joined.file_name().ok_or(RootError::Escapes)?;
            (parent.to_path_buf(), Some(name.to_os_string()))
        };

        let real = probe.canonicalize().map_err(|_| RootError::NoDirectory)?;
        if !real.starts_with(&self.0) {
            return Err(RootError::Escapes);
        }
        Ok(match tail {
            Some(name) => real.join(name),
            None => real,
        })
    }
}

/// Whether `path`, when it is a link, leads to something inside `root`, which is canonical. A link
/// that leads out, or to nothing, does not: whatever reads or writes through it follows it there.
/// A path that is not a link is not this question, and answers true.
pub fn link_stays_inside(path: &Path, root: &Path) -> bool {
    let is_link = std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink());
    !is_link || path.canonicalize().is_ok_and(|real| real.starts_with(root))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A root with a file in it and a subdirectory, in a directory of its own so the
    /// tests cannot reach each other's.
    fn sandbox() -> (tempdir::Guard, Root) {
        let g = tempdir::make();
        std::fs::write(g.path().join("inside.txt"), b"x").unwrap();
        std::fs::create_dir(g.path().join("sub")).unwrap();
        let r = Root::new(g.path()).unwrap();
        (g, r)
    }

    #[test]
    fn a_path_inside_the_root_resolves() {
        let (g, r) = sandbox();
        assert_eq!(
            r.resolve(Path::new("inside.txt")).unwrap(),
            g.real().join("inside.txt")
        );
        assert_eq!(
            r.resolve(Path::new("sub/new.bin")).unwrap(),
            g.real().join("sub").join("new.bin"),
            "a file being created resolves through its parent"
        );
    }

    #[test]
    fn an_absolute_path_is_refused() {
        let (_g, r) = sandbox();
        assert_eq!(
            r.resolve(Path::new("/etc/passwd")),
            Err(RootError::Absolute)
        );
        // Even one that happens to land inside: the rule is worth more than the
        // convenience, because a caller can state it without knowing where the root is.
        let inside = r.path().join("inside.txt");
        assert_eq!(r.resolve(&inside), Err(RootError::Absolute));

        // Windows has shapes Unix does not, and `Path::is_absolute` says no to two of
        // them: a root with no drive, and a drive with no root. This test's first
        // assertion failed there for as long as that was the question asked.
        #[cfg(windows)]
        for p in [
            r"\Windows\win.ini",
            r"C:win.ini",
            r"C:\Windows\win.ini",
            r"\\server\share\file",
        ] {
            assert_eq!(r.resolve(Path::new(p)), Err(RootError::Absolute), "{p}");
        }
    }

    #[test]
    fn climbing_out_with_dot_dot_is_refused() {
        let (_g, r) = sandbox();
        for p in ["../secret", "sub/../../secret", "a/b/../../../secret"] {
            assert_eq!(r.resolve(Path::new(p)), Err(RootError::Escapes), "{p}");
        }
    }

    /// The check that the text-level rules cannot make. A link planted inside the root
    /// reads as an ordinary relative path and points anywhere it likes.
    #[test]
    #[cfg(unix)]
    fn a_symlink_pointing_out_of_the_root_is_refused() {
        let (g, r) = sandbox();
        let outside = g.path().parent().unwrap().join("outside.txt");
        std::fs::write(&outside, b"secret").unwrap();
        std::os::unix::fs::symlink(&outside, g.path().join("link.txt")).unwrap();
        std::os::unix::fs::symlink(g.path().parent().unwrap(), g.path().join("up")).unwrap();

        assert_eq!(r.resolve(Path::new("link.txt")), Err(RootError::Escapes));
        assert_eq!(
            r.resolve(Path::new("up/outside.txt")),
            Err(RootError::Escapes),
            "a linked directory is the same hazard one level up"
        );
        let _ = std::fs::remove_file(outside);
    }

    /// The gap the test above does not reach. That one writes the target file first, so
    /// `exists()` is true and `canonicalize` does the work. A link whose target does not
    /// exist yet reports `exists() == false`, and the create-a-new-file branch used to
    /// canonicalise only the parent and hand back the link's own name unresolved — so
    /// the write followed it out of the root while reporting a path inside it.
    #[test]
    #[cfg(unix)]
    fn a_dangling_symlink_is_refused() {
        let (g, r) = sandbox();
        let outside = g.path().parent().unwrap().join("not-yet.txt");
        let _ = std::fs::remove_file(&outside);
        std::os::unix::fs::symlink(&outside, g.path().join("innocent.txt")).unwrap();

        assert_eq!(
            r.resolve(Path::new("innocent.txt")),
            Err(RootError::Escapes),
            "a link to a file that does not exist yet still points out of the root"
        );
        assert!(!outside.exists(), "and nothing was created through it");
    }

    /// The other half of the same rule: refusing every symlink would be simpler and
    /// would break a reasonable arrangement, so a link that resolves inside the root
    /// must keep working.
    #[test]
    #[cfg(unix)]
    fn a_symlink_that_stays_inside_the_root_still_resolves() {
        let (g, r) = sandbox();
        std::fs::write(g.path().join("sub").join("real.bin"), b"x").unwrap();
        std::os::unix::fs::symlink(
            g.path().join("sub").join("real.bin"),
            g.path().join("latest.bin"),
        )
        .unwrap();
        assert_eq!(
            r.resolve(Path::new("latest.bin")).unwrap(),
            g.real().join("sub").join("real.bin"),
            "a link inside the root resolves to what it points at"
        );
    }

    #[test]
    fn writing_into_a_directory_that_is_not_there_says_so() {
        let (_g, r) = sandbox();
        assert_eq!(
            r.resolve(Path::new("nope/file.bin")),
            Err(RootError::NoDirectory)
        );
    }

    /// A minimal scratch directory. `std` has no temp-directory API and the crate has no
    /// dev-dependency for one, so this is the smallest thing that serves: a unique name
    /// under the system temp directory, removed on drop.
    mod tempdir {
        use std::path::{Path, PathBuf};
        use std::sync::atomic::{AtomicU32, Ordering};

        static N: AtomicU32 = AtomicU32::new(0);

        pub struct Guard {
            dir: PathBuf,
            real: PathBuf,
        }

        impl Guard {
            pub fn path(&self) -> &Path {
                &self.dir
            }
            /// The same directory with symlinks resolved — on macOS `/tmp` is itself a
            /// link, so a comparison against an unresolved path would never match.
            pub fn real(&self) -> &Path {
                &self.real
            }
        }

        impl Drop for Guard {
            fn drop(&mut self) {
                // The folder made for this test, not only the `root` inside it.
                if let Some(made) = self.dir.parent() {
                    let _ = std::fs::remove_dir_all(made);
                }
            }
        }

        pub fn make() -> Guard {
            let n = N.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("trs80-root-{}-{n}", std::process::id()))
                .join("root");
            std::fs::create_dir_all(&dir).expect("scratch directory");
            let real = dir.canonicalize().expect("canonical scratch directory");
            Guard { dir, real }
        }
    }
}
