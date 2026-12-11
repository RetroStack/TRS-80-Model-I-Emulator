//! Finding an operating system's disk image on this machine.
//!
//! [`Dos`] says which systems exist and what each one needs; this says where the file
//! is. The split is the one the crates already draw — `trs80-core` is `no_std` and holds
//! no file access at all, so a catalogue that resolves paths has to live on this side.

use std::path::PathBuf;
use trs80_core::Dos;

/// The environment variable naming directories to search.
///
/// Deliberately not `TRS80_DISKS`: `TRS80_TEST_DISKS` already exists and points at a
/// directory of images for the gated integration tests. Two variables differing by one
/// word, both meaning "a directory of disk images", is a support burden nobody needs.
pub const DISK_DIR_VAR: &str = "TRS80_DISK_DIR";

/// Where an operating system's image is looked for.
#[derive(Clone, Debug, Default)]
pub struct DosLibrary {
    dirs: Vec<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
pub enum DosError {
    /// The name is not one this build knows.
    #[error("unknown operating system {asked:?}; this build knows {}", known.join(", "))]
    Unknown {
        asked: String,
        known: Vec<&'static str>,
    },
    /// A known system whose image is not here yet.
    #[error("{}", missing(*dos, searched))]
    Missing { dos: Dos, searched: Vec<PathBuf> },
}

impl DosError {
    /// A name that is no system this build knows, with the ones it does. The command line
    /// typed this sentence out twice more.
    pub fn unknown(asked: &str) -> DosError {
        DosError::Unknown {
            asked: asked.to_string(),
            known: Dos::ALL.iter().map(|d| d.name()).collect(),
        }
    }
}

/// What to do about `dos` not being here: fetch it, or put it in one of the directories that
/// were searched. Naming every directory that was looked in is the difference between a dead end
/// and an instruction.
fn missing(dos: Dos, searched: &[PathBuf]) -> String {
    let start = format!(
        "no image for {} ({}). Run `trs80 dos fetch {}`, or put {} in ",
        dos.title(),
        dos.name(),
        dos.name(),
        dos.filename()
    );
    if searched.is_empty() {
        return start + "a directory on the search path";
    }
    let names: Vec<String> = searched.iter().map(|p| p.display().to_string()).collect();
    start + &names.join(" or ")
}

impl DosLibrary {
    /// The real constructor. Takes the directories rather than reading the environment,
    /// so a test can describe a search path without mutating process-global state — Rust
    /// test binaries are threaded, and `set_var` from one test is visible to the rest.
    pub fn from_dirs(dirs: Vec<PathBuf>) -> DosLibrary {
        DosLibrary { dirs }
    }

    /// The search path a command-line run uses: `$TRS80_DISK_DIR`, then `./disks`.
    ///
    /// Split with `split_paths`, so a Windows user writes `;` and a Unix user `:` without
    /// either having to know that.
    pub fn from_env() -> DosLibrary {
        let mut dirs = crate::files::env_dirs(DISK_DIR_VAR);
        dirs.push(PathBuf::from("disks"));
        DosLibrary { dirs }
    }

    /// Prepend a directory, for a `--disk-dir` flag. Earliest wins.
    pub fn with_dir(mut self, dir: impl Into<PathBuf>) -> DosLibrary {
        self.dirs.insert(0, dir.into());
        self
    }

    /// [`with_dir`](Self::with_dir) when there is a directory, for a flag or a saved folder
    /// that may not have been given.
    pub fn with_dir_opt(self, dir: Option<PathBuf>) -> DosLibrary {
        match dir {
            Some(d) => self.with_dir(d),
            None => self,
        }
    }

    pub fn dirs(&self) -> &[PathBuf] {
        &self.dirs
    }

    /// Where this system's image is, if it is anywhere on the search path.
    pub fn find(&self, dos: Dos) -> Option<PathBuf> {
        self.dirs
            .iter()
            .map(|d| d.join(dos.filename()))
            .find(|p| p.is_file())
    }

    /// Turn a name from the command line into a path, or say why not.
    pub fn resolve(&self, name: &str) -> Result<PathBuf, DosError> {
        self.locate(name).map(|(_, path)| path)
    }

    /// The system `name` means and its image: [`resolve`](Self::resolve), with the system it
    /// named, for a caller that needs both.
    pub fn locate(&self, name: &str) -> Result<(Dos, PathBuf), DosError> {
        let Some(dos) = Dos::parse(name) else {
            return Err(DosError::unknown(name));
        };
        match self.find(dos) {
            Some(path) => Ok((dos, path)),
            None => Err(DosError::Missing {
                dos,
                searched: self.dirs.clone(),
            }),
        }
    }

    /// Where a fetched image should be written: the first directory on the path.
    pub fn destination(&self, dos: Dos) -> PathBuf {
        self.dirs
            .first()
            .cloned()
            .unwrap_or_else(|| PathBuf::from("disks"))
            .join(dos.filename())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        crate::testutil::scratch("doslib", name)
    }

    #[test]
    fn an_image_on_the_search_path_is_found() {
        let dir = scratch("found");
        std::fs::write(dir.join(Dos::Ldos.filename()), b"not really a disk").unwrap();

        let lib = DosLibrary::from_dirs(vec![dir.clone()]);
        assert_eq!(lib.find(Dos::Ldos), Some(dir.join(Dos::Ldos.filename())));
        assert_eq!(lib.resolve("ldos").unwrap(), dir.join(Dos::Ldos.filename()));
        // The system and its image in one answer: the CLI resolved a name twice for the two.
        assert_eq!(
            lib.locate("LDOS").unwrap(),
            (Dos::Ldos, dir.join(Dos::Ldos.filename()))
        );
        assert!(matches!(lib.locate("cpm"), Err(DosError::Unknown { .. })));
        // A different system, same directory, still absent.
        assert!(lib.find(Dos::Trsdos23).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Earliest directory wins, so `--disk-dir` beats the environment.
    #[test]
    fn the_first_directory_on_the_path_wins() {
        let first = scratch("first");
        let second = scratch("second");
        std::fs::write(first.join(Dos::Ldos.filename()), b"a").unwrap();
        std::fs::write(second.join(Dos::Ldos.filename()), b"b").unwrap();

        let lib = DosLibrary::from_dirs(vec![second.clone()]).with_dir(first.clone());
        assert_eq!(lib.find(Dos::Ldos), Some(first.join(Dos::Ldos.filename())));
        let _ = std::fs::remove_dir_all(&first);
        let _ = std::fs::remove_dir_all(&second);
    }

    /// A directory that is not there is empty, not an error.
    #[test]
    fn a_search_path_that_does_not_exist_finds_nothing() {
        let lib = DosLibrary::from_dirs(vec![PathBuf::from("/nowhere/at/all")]);
        assert!(lib.find(Dos::Ldos).is_none());
    }

    /// The two refusals have to be told apart: one is a typo, the other is a download.
    #[test]
    fn an_unknown_name_and_a_missing_image_say_different_things() {
        let lib = DosLibrary::from_dirs(vec![PathBuf::from("/nowhere")]);

        let unknown = lib.resolve("cpm").unwrap_err();
        assert!(matches!(unknown, DosError::Unknown { .. }));
        let text = unknown.to_string();
        assert!(text.contains("unknown"), "{text}");
        // It lists what it does know, so the next attempt can succeed.
        assert!(text.contains("ldos"), "{text}");

        let missing = lib.resolve("ldos").unwrap_err();
        assert!(matches!(missing, DosError::Missing { .. }));
        let text = missing.to_string();
        assert!(text.contains("dos fetch ldos"), "{text}");
        // And where it looked, or the user cannot put the file anywhere useful.
        assert!(text.contains("/nowhere"), "{text}");
        assert!(text.contains(Dos::Ldos.filename()), "{text}");
    }

    /// A fetch lands in the first directory on the path.
    #[test]
    fn a_fetched_image_goes_to_the_front_of_the_path() {
        let lib = DosLibrary::from_dirs(vec![PathBuf::from("/a"), PathBuf::from("/b")]);
        assert_eq!(
            lib.destination(Dos::Ldos),
            PathBuf::from("/a").join(Dos::Ldos.filename())
        );
    }

    /// `./disks` is always the last resort, so the feature works with no configuration.
    #[test]
    fn the_default_path_ends_at_a_local_disks_directory() {
        let lib = DosLibrary::from_env();
        assert_eq!(lib.dirs().last(), Some(&PathBuf::from("disks")));
    }

    /// What each refusal says, pinned word for word: the directories it searched, or the place
    /// to put the image when it searched none.
    #[test]
    fn every_dos_error_says_what_it_says() {
        let ldos = Dos::ALL[0];
        let said = [
            DosError::unknown("cpm"),
            DosError::Missing {
                dos: ldos,
                searched: vec![],
            },
            DosError::Missing {
                dos: ldos,
                searched: vec![PathBuf::from("/a"), PathBuf::from("/b")],
            },
        ]
        .map(|e| e.to_string());
        assert_eq!(
            said,
            [
                "unknown operating system \"cpm\"; this build knows ldos, trsdos23, newdos80",
                "no image for LDOS 5.3.1 (ldos). Run `trs80 dos fetch ldos`, or put \
                 ldos-5.3.1.dsk in a directory on the search path",
                "no image for LDOS 5.3.1 (ldos). Run `trs80 dos fetch ldos`, or put \
                 ldos-5.3.1.dsk in /a or /b",
            ]
        );
    }
}
