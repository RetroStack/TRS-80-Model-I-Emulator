//! What a file dropped on the window is, and where it should go.
//!
//! Pure, so it can be tested: the routing needs a live machine, deciding *what was
//! dropped* does not. egui delivers the paths in `RawInput::dropped_files` with no
//! dependency at all, which is the whole reason this exists before the file dialogs.
//!
//! Extensions are a hint, not the answer. `DiskHost::read` sniffs a disk's contents
//! because all three containers travel as `.dsk`, and this defers to it in the same
//! spirit: it decides which *kind* of thing a file is, and the reader that follows
//! decides whether it really is one.

use std::path::Path;

/// What was dropped.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Dropped {
    Disk,
    Tape,
    /// Something the machine can run, which this window has no route for yet.
    Program(&'static str),
    Unknown(String),
}

impl Dropped {
    /// What to say when there is nowhere to put it.
    pub fn describe(&self) -> String {
        match self {
            Dropped::Disk => String::from("a disk image"),
            Dropped::Tape => String::from("a cassette image"),
            Dropped::Program(kind) => format!("a {kind} program — load it with `trs80 gui --load`"),
            Dropped::Unknown(ext) if ext.is_empty() => {
                String::from("a file with no extension, so there is no telling what it is")
            }
            Dropped::Unknown(ext) => format!("a .{ext}, which is not something this machine reads"),
        }
    }
}

pub fn classify(path: &Path) -> Dropped {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        // All three disk containers travel as `.dsk`, and `.dmk` and `.jv1` are the two
        // that sometimes say what they are.
        "dsk" | "dmk" | "jv1" | "jv3" => Dropped::Disk,
        "cas" | "cpt" | "wav" => Dropped::Tape,
        "cmd" => Dropped::Program("machine-code"),
        "bas" => Dropped::Program("BASIC"),
        "asm" | "z80" => Dropped::Program("assembly"),
        other => Dropped::Unknown(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn of(name: &str) -> Dropped {
        classify(&PathBuf::from(name))
    }

    #[test]
    fn the_disk_containers_are_disks() {
        for name in ["trsdos.dsk", "game.DSK", "a.dmk", "b.jv1", "c.jv3"] {
            assert_eq!(of(name), Dropped::Disk, "{name}");
        }
    }

    #[test]
    fn the_tape_containers_are_tapes() {
        for name in ["game.cas", "GAME.CAS", "a.cpt", "b.wav"] {
            assert_eq!(of(name), Dropped::Tape, "{name}");
        }
    }

    /// Named rather than mounted. Dropping a `.bas` on a drive would produce a disk that
    /// is not a disk, and finding that out at a blank screen is worse than being told.
    #[test]
    fn a_program_is_named_rather_than_guessed_at() {
        assert_eq!(of("hello.bas"), Dropped::Program("BASIC"));
        assert_eq!(of("game.cmd"), Dropped::Program("machine-code"));
        assert_eq!(of("boot.asm"), Dropped::Program("assembly"));
        assert!(of("hello.bas").describe().contains("--load"));
    }

    /// And anything else says what it was, rather than failing silently.
    #[test]
    fn anything_else_says_what_it_was() {
        assert_eq!(of("notes.txt"), Dropped::Unknown("txt".into()));
        assert!(of("notes.txt").describe().contains("txt"));
        assert_eq!(of("README"), Dropped::Unknown(String::new()));
        assert!(of("README").describe().contains("no extension"));
    }

    /// A path with dots in the directory does not confuse it.
    #[test]
    fn only_the_last_extension_counts() {
        assert_eq!(of("/home/me/v1.2/trsdos.dsk"), Dropped::Disk);
    }
}
