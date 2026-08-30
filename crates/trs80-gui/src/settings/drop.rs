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

/// What was dropped, and what the machine would do with it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Dropped {
    Disk,
    Tape,
    /// Something that can be put into memory. The payload is the agent's own `kind`,
    /// not a display name, so the same value drives the loader and the label — a
    /// display string here meant the two could disagree about what a `.z80` is.
    Program(&'static str),
    Unknown(String),
}

impl Dropped {
    /// What to call it, in a sentence.
    pub fn describe(&self) -> String {
        match self {
            Dropped::Disk => String::from("a disk image"),
            Dropped::Tape => String::from("a cassette image"),
            Dropped::Program(kind) => format!("{} to load into memory", program_name(kind)),
            Dropped::Unknown(ext) if ext.is_empty() => {
                String::from("a file with no extension, so there is no telling what it is")
            }
            Dropped::Unknown(ext) => format!("a .{ext}, which is not something this machine reads"),
        }
    }
}

/// The agent's `kind` for a program file, or `None`.
///
/// One table, so the Program tab, the drop handler and `trs80 gui --load` cannot
/// disagree about what a `.z80` is. It deliberately matches `load_file`'s own table in
/// `trs80-cli`, and a test holds the two together.
pub fn program_kind(path: &Path) -> Option<&'static str> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "asm" | "z80" => Some("asm"),
        "bas" => Some("bas"),
        "cmd" => Some("cmd"),
        _ => None,
    }
}

/// What to call one of those kinds out loud.
pub fn program_name(kind: &str) -> &'static str {
    match kind {
        "asm" => "assembly source",
        "bas" => "a BASIC program",
        "cmd" => "a /CMD program",
        _ => "a program",
    }
}

pub fn classify(path: &Path) -> Dropped {
    if let Some(kind) = program_kind(path) {
        return Dropped::Program(kind);
    }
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

    /// A program carries the loader's own kind, not a display name.
    ///
    /// Dropping a `.bas` on a drive would produce a disk that is not a disk, so these
    /// are routed to memory rather than to media — and the payload is what the agent
    /// wants, so the label and the loader cannot disagree.
    #[test]
    fn a_program_carries_the_kind_that_loads_it() {
        assert_eq!(of("hello.bas"), Dropped::Program("bas"));
        assert_eq!(of("game.cmd"), Dropped::Program("cmd"));
        assert_eq!(of("boot.asm"), Dropped::Program("asm"));
        assert_eq!(of("boot.Z80"), Dropped::Program("asm"));
        assert!(of("hello.bas").describe().contains("BASIC"));
        assert!(of("game.cmd").describe().contains("memory"));
    }

    /// And anything else says what it was, rather than failing silently.
    #[test]
    fn anything_else_says_what_it_was() {
        assert_eq!(of("notes.txt"), Dropped::Unknown("txt".into()));
        assert!(of("notes.txt").describe().contains("txt"));
        assert_eq!(of("README"), Dropped::Unknown(String::new()));
        assert!(of("README").describe().contains("no extension"));
    }

    /// The window and the command line must agree about what a file is.
    ///
    /// `trs80-cli`'s `load_file` has its own extension table, and these two are the
    /// reason a `.z80` means the same thing whether it is dropped on the window or
    /// passed to `--load`. They cannot share code — the CLI's table also covers tapes
    /// and produces its own error prose — so this pins the overlap instead. Three
    /// places in this workspace map an extension onto a format and `container.rs`
    /// already holds two of them together; this is the third.
    #[test]
    fn the_program_extensions_mean_what_the_command_line_means() {
        for (ext, kind) in [
            ("asm", "asm"),
            ("z80", "asm"),
            ("bas", "bas"),
            ("cmd", "cmd"),
        ] {
            assert_eq!(
                program_kind(&PathBuf::from(format!("prog.{ext}"))),
                Some(kind),
                ".{ext} disagrees with load_file"
            );
        }
        // And the ones the CLI refuses are refused here, rather than being offered to a
        // loader that would reject them.
        for ext in ["bin", "dsk", "cas", "txt"] {
            assert_eq!(
                program_kind(&PathBuf::from(format!("prog.{ext}"))),
                None,
                ".{ext} was offered to the program loader"
            );
        }
    }

    /// A path with dots in the directory does not confuse it.
    #[test]
    fn only_the_last_extension_counts() {
        assert_eq!(of("/home/me/v1.2/trsdos.dsk"), Dropped::Disk);
    }
}
