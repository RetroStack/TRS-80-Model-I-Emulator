//! What a file is, and what is in the folder you pointed at.
//!
//! Two jobs that belong together because the second is the first applied to a directory
//! tree. [`Media`] decides what the machine can do with a file from its name; a
//! [`MediaLibrary`] walks a search path and reports every file `Media` recognised.
//!
//! # Why this is in `trs80-host`
//!
//! [`Media`] used to be `Dropped` in `trs80-gui`, where only the window could see it.
//! The command line has its own copy of the same table in `load_file`, and the browser
//! view needs a third — at which point one table in the lowest crate that all of them
//! already depend on is the only arrangement that cannot drift. `dos.rs` is the
//! precedent: `trs80-core` is `no_std` and holds no file access, so anything that
//! resolves a path lives on this side.
//!
//! # Extensions are a hint, not the answer
//!
//! `DiskHost::read` sniffs a disk's contents because all three containers travel as
//! `.dsk`, and this defers to it in the same spirit: it decides which *kind* of thing a
//! file is, and the reader that follows decides whether it really is one.
//!
//! Note that [`crate::tape_format_of`] cannot stand in for this. It falls back to
//! `Cas` for any extension it does not know, so it answers "which tape container is
//! this" and never "is this a tape at all".

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The environment variable naming directories of media to search.
///
/// The sibling of [`crate::dos::DISK_DIR_VAR`], and deliberately a different thing:
/// `$TRS80_DISK_DIR` holds operating-system images looked up *by name*, while this is a
/// folder of anything at all, crawled. Point them at one directory if you want one.
pub const MEDIA_DIR_VAR: &str = "TRS80_MEDIA_DIR";

/// Every extension [`Media::of_path`] knows, lower case. For a front end that classifies
/// files by a table of its own, so that table comes from here; a test holds the two together.
pub const EXTENSIONS: &[&str] = &[
    "asm", "z80", "bas", "cmd", "dsk", "dmk", "jv1", "jv3", "cas", "cpt", "wav", "bin",
];

/// The extensions a disk image travels under, lower case: all three containers as `.dsk`, and
/// the two that sometimes say what they are. What a file picker for a disk offers.
pub const DISK_EXTENSIONS: &[&str] = &["dsk", "dmk", "jv1", "jv3"];

/// What a drive or a deck holds something: a file, or a label with no file behind it (a title
/// from the store).
pub(crate) fn holds(path: Option<&Path>, label: &str) -> bool {
    path.is_some() || !label.is_empty()
}

/// What a drive or a deck shows for the file `path`: its name, or `fallback` for one with none.
pub(crate) fn label(path: &Path, fallback: &str) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(fallback)
        .to_string()
}

/// What the machine can do with a file.
///
/// `Program` carries the *agent's* own `kind` string rather than a display name, so the
/// loader and the label cannot disagree about what a `.z80` is — the reason this table
/// exists once instead of three times.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Media {
    Program(&'static str),
    Disk,
    Tape,
    /// A raw image: assembled bytes with no load address in them.
    ///
    /// Listed rather than discarded. Every program in a games folder ships one beside
    /// its loadable containers, and a picker that silently omitted a sixth of the files
    /// would look broken rather than careful. [`Media::why_not`] says why it is dim.
    Raw,
    Unknown(String),
}

impl Media {
    /// What kind of thing this file is, from its name.
    pub fn of_path(path: &Path) -> Media {
        if let Some(kind) = program_kind(path) {
            return Media::Program(kind);
        }
        match extension(path).as_str() {
            // All three disk containers travel as `.dsk`, and `.dmk` and `.jv1` are the
            // two that sometimes say what they are.
            "dsk" | "dmk" | "jv1" | "jv3" => Media::Disk,
            "cas" | "cpt" | "wav" => Media::Tape,
            "bin" => Media::Raw,
            other => Media::Unknown(other.to_string()),
        }
    }

    /// Whether anything can actually be done with it.
    pub fn loadable(&self) -> bool {
        matches!(self, Media::Program(_) | Media::Disk | Media::Tape)
    }

    /// One word for a list.
    pub fn tag(&self) -> &'static str {
        match self {
            Media::Program(_) => "program",
            Media::Disk => "disk",
            Media::Tape => "tape",
            Media::Raw => "raw",
            Media::Unknown(_) => "unknown",
        }
    }

    /// What to call it, in a sentence.
    pub fn describe(&self) -> String {
        match self {
            Media::Disk => String::from("a disk image"),
            Media::Tape => String::from("a cassette image"),
            Media::Program(kind) => format!("{} to load into memory", program_name(kind)),
            Media::Raw => String::from("a raw image, with no load address in it"),
            Media::Unknown(ext) if ext.is_empty() => {
                String::from("a file with no extension, so there is no telling what it is")
            }
            Media::Unknown(ext) => format!("a .{ext}, which is not something this machine reads"),
        }
    }

    /// The agent's `kind` for loading this file: a program's own kind, `disk`, or a tape's
    /// container as [`crate::TapeFormat`] names it. `None` for a file with no loader, which
    /// [`Media::why_not`] explains. The CLI's `--load` and the agent's media library each had a
    /// copy of this, tape arm and all.
    pub fn load_kind(&self, path: &Path) -> Option<&'static str> {
        match self {
            Media::Program(kind) => Some(kind),
            Media::Disk => Some("disk"),
            Media::Tape => Some(crate::tape_format_of(path).extension()),
            Media::Raw | Media::Unknown(_) => None,
        }
    }

    /// Why it cannot be loaded, naming what it is and what would load: the one wording the
    /// library, the CLI's `--load`, an upload and a file dropped on the window all give,
    /// each with its own file name in front. Each used to have a sentence of its own.
    /// The heading a person would look for it under: `Programs`, or `Program` for one.
    pub fn heading(&self, plural: bool) -> &'static str {
        match (self, plural) {
            (Media::Program(_), true) => "Programs",
            (Media::Program(_), false) => "Program",
            (Media::Tape, true) => "Tapes",
            (Media::Tape, false) => "Tape",
            (Media::Disk, true) => "Disks",
            (Media::Disk, false) => "Disk",
            (Media::Raw, true) => "Raw images",
            (Media::Raw, false) => "Raw image",
            (Media::Unknown(_), _) => "Other",
        }
    }

    pub fn why_not(&self) -> Option<String> {
        /// What does load, for a file that is none of it.
        const READS: &str = "tapes are .cas, .wav and .cpt, disks .dsk, .dmk, .jv1 and \
                             .jv3, and programs .asm, .z80, .bas and .cmd";
        match self {
            Media::Raw => Some(
                "a .bin carries no load address, so nothing can load it — use the .cas \
                 or the .asm beside it"
                    .into(),
            ),
            Media::Unknown(ext) if ext.is_empty() => Some(format!(
                "there is no telling what it is without an extension; {READS}"
            )),
            Media::Unknown(ext) => Some(format!(
                "a .{ext} is not something this machine reads; {READS}"
            )),
            _ => None,
        }
    }
}

/// The agent's `kind` for a program file, or `None`.
///
/// One table, so the Program tab, the drop handler, the media library and
/// `trs80 gui --load` cannot disagree about what a `.z80` is. `trs80-cli`'s `load_file`
/// calls this rather than keeping its own copy, and a test there holds the two together.
pub fn program_kind(path: &Path) -> Option<&'static str> {
    match extension(path).as_str() {
        "asm" | "z80" => Some("asm"),
        "bas" => Some("bas"),
        "cmd" => Some("cmd"),
        _ => None,
    }
}

/// How the machine loads the tape at `path`, as the step after putting it in a deck.
///
/// A tape is loaded by the machine itself, and by one of two commands, which the tape's first
/// file decides: BASIC saved with `CSAVE` answers to `CLOAD`, machine code to `SYSTEM` and its
/// name. Every surface said SYSTEM for every tape. A `.cas` is read to tell; a recording or a
/// `.cpt` would need decoding first, so it gets both ways.
pub fn tape_hint(path: &Path) -> String {
    let file = match extension(path).as_str() {
        "cas" => crate::files::read_at_most(path, crate::files::TAPE_MOST)
            .ok()
            .and_then(|b| trs80_tape::parse_tape(&b)),
        _ => None,
    };
    match file {
        Some(trs80_tape::TapeFile::Basic { .. }) => "type CLOAD, then RUN".into(),
        Some(trs80_tape::TapeFile::System { name, .. }) => {
            let name = String::from_utf8_lossy(&name);
            let name = name.trim_matches(|c: char| c == ' ' || c == '\0');
            if name.is_empty() {
                "type SYSTEM, then the program's name, then /".into()
            } else {
                format!("type SYSTEM, then {name}, then /")
            }
        }
        // Level I's own frame: it loads on the Level I ROM only, whose CLOAD takes no name.
        Some(trs80_tape::TapeFile::Level1 { .. }) => {
            "a Level I tape: on a Level I machine, type CLOAD".into()
        }
        Some(trs80_tape::TapeFile::Unknown(_)) | None => {
            "type CLOAD for a BASIC program, or SYSTEM, its name and / for machine code".into()
        }
    }
}

/// What to call one of those kinds out loud.
fn program_name(kind: &str) -> &'static str {
    match kind {
        "asm" => "assembly source",
        "bas" => "a BASIC program",
        "cmd" => "a /CMD program",
        _ => "a program",
    }
}

/// What an assembly source can be called. Not [`program_kind`]'s list: that one says what
/// loads, and an editor opens `.s` and `.mac` sources that nothing loads by extension.
pub const SOURCE_EXTENSIONS: [&str; 4] = ["asm", "z80", "s", "mac"];

/// Whether `path` names an assembly source, in any case.
pub fn is_source(path: &Path) -> bool {
    SOURCE_EXTENSIONS.contains(&extension(path).as_str())
}

/// A size as people write it: bytes under a kilobyte, whole kilobytes under a megabyte, and
/// megabytes to one place above.
pub fn human_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// A path's extension, lowercase, without the dot, empty when there is none.
pub fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// One file the library found.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MediaItem {
    /// Where it really is. Canonicalised, so two search paths naming one file dedupe.
    pub path: PathBuf,
    /// What to show: the path relative to the directory it was found under, always with
    /// `/` separators, so `invaders/dist/invaders.cas` reads as itself. This is also the
    /// name callers select by — nothing outside this module turns one into a path.
    pub label: String,
    pub media: Media,
    pub bytes: u64,
}

/// How far to crawl.
///
/// Every one of these is the difference between a picker and a hang. The folder is
/// whatever was pointed at, and it can be a home directory or a network mount.
#[derive(Clone, Copy, Debug)]
pub struct Crawl {
    /// Directory levels below each search root. The games repository keeps its files two
    /// down, at `invaders/dist/invaders.cas`.
    pub max_depth: usize,
    /// Most files to report. The list says so when it is short of the total.
    pub max_files: usize,
    /// Most directories to visit, so a pathological tree cannot stall a caller.
    pub max_dirs: usize,
}

impl Default for Crawl {
    fn default() -> Self {
        Crawl {
            max_depth: 4,
            max_files: 500,
            max_dirs: 5000,
        }
    }
}

/// What one crawl found.
#[derive(Clone, Debug, Default)]
pub struct Scan {
    /// Sorted, deduplicated, and no longer than [`Crawl::max_files`].
    pub items: Vec<MediaItem>,
    /// How many were found before the cap, so a caller can say "500 of 1240" rather
    /// than showing a short list that looks complete.
    pub total: usize,
    /// Directories that could not be read. Reported rather than skipped silently, for
    /// the same reason `DosError::Missing` names every directory it searched.
    pub unreadable: Vec<PathBuf>,
    /// The crawl reached [`Crawl::max_dirs`] with folders still to visit, so files may be
    /// missing however short the list is.
    pub folders_left: bool,
}

impl Scan {
    /// Whether a cap hid anything: the files past [`Crawl::max_files`], or folders past
    /// [`Crawl::max_dirs`] that were never looked in.
    pub fn truncated(&self) -> bool {
        self.total > self.items.len() || self.folders_left
    }

    /// The item with this label, if the scan found one.
    pub fn find(&self, label: &str) -> Option<&MediaItem> {
        self.items.iter().find(|i| i.label == label)
    }
}

/// Where playable media is looked for.
///
/// The same shape as [`crate::DosLibrary`], deliberately: one convention for "a search
/// path of directories, earliest wins" rather than two that differ in small ways.
#[derive(Clone, Debug, Default)]
pub struct MediaLibrary {
    dirs: Vec<PathBuf>,
}

impl MediaLibrary {
    /// The real constructor. Takes the directories rather than reading the environment,
    /// so a test can describe a search path without mutating process-global state.
    pub fn from_dirs(dirs: Vec<PathBuf>) -> MediaLibrary {
        MediaLibrary { dirs }
    }

    /// The search path a command-line run uses: `$TRS80_MEDIA_DIR`, then `./media`.
    pub fn from_env() -> MediaLibrary {
        let mut dirs = named_dirs();
        dirs.push(PathBuf::from("media"));
        MediaLibrary { dirs }
    }

    /// Only what an operator named explicitly — the environment variable, never the
    /// implicit `./media`.
    ///
    /// This is the constructor anything that widens a sandbox must use. An agent can
    /// reach the library only when someone deliberately pointed it somewhere, so a
    /// stray `media` directory in a working directory grants nothing.
    pub fn from_env_explicit() -> Option<MediaLibrary> {
        let dirs = named_dirs();
        (!dirs.is_empty()).then_some(MediaLibrary { dirs })
    }

    /// Prepend a directory, for a `--media-dir` flag. Earliest wins.
    pub fn with_dir(mut self, dir: impl Into<PathBuf>) -> MediaLibrary {
        self.dirs.insert(0, dir.into());
        self
    }

    /// [`with_dir`](Self::with_dir) when there is a directory, for a flag or a saved folder
    /// that may not have been given.
    pub fn with_dir_opt(self, dir: Option<PathBuf>) -> MediaLibrary {
        match dir {
            Some(d) => self.with_dir(d),
            None => self,
        }
    }

    pub fn dirs(&self) -> &[PathBuf] {
        &self.dirs
    }

    pub fn is_empty(&self) -> bool {
        self.dirs.is_empty()
    }

    /// Where a file added to the library goes: the first directory searched, which is the one
    /// named most recently. `None` when there is nowhere to search.
    pub fn destination(&self) -> Option<&Path> {
        self.dirs.first().map(PathBuf::as_path)
    }

    /// Everything loadable on the search path.
    pub fn scan(&self) -> Scan {
        self.scan_with(Crawl::default())
    }

    pub fn scan_with(&self, crawl: Crawl) -> Scan {
        let mut out = Scan::default();
        // Canonical paths, so a file reachable from two search directories is listed once, and
        // a folder two search directories both name is walked once. A link in the library is
        // not followed at all: `DirEntry::metadata` reads the link itself, which is neither a
        // folder nor a file.
        let mut seen_files: HashSet<PathBuf> = HashSet::new();
        let mut seen_dirs: HashSet<PathBuf> = HashSet::new();
        let mut dirs_visited = 0usize;

        for root in &self.dirs {
            let Ok(root) = root.canonicalize() else {
                continue; // A directory that is not there is empty, not an error.
            };
            if !seen_dirs.insert(root.clone()) {
                continue;
            }
            let mut stack = vec![(root.clone(), 0usize)];
            while let Some((dir, depth)) = stack.pop() {
                if dirs_visited >= crawl.max_dirs {
                    out.folders_left = true;
                    break;
                }
                dirs_visited += 1;
                let Ok(entries) = std::fs::read_dir(&dir) else {
                    out.unreadable.push(dir);
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    // A name beginning with a dot is machinery, not media. `.git` alone
                    // is thousands of loose objects: seconds to walk, nothing to find.
                    if file_name(&path).starts_with('.') {
                        continue;
                    }
                    let Ok(meta) = entry.metadata() else { continue };
                    if meta.is_dir() {
                        if depth + 1 > crawl.max_depth {
                            continue;
                        }
                        // A folder reached twice, through two search directories, is walked
                        // once.
                        if let Ok(real) = path.canonicalize() {
                            if seen_dirs.insert(real.clone()) {
                                stack.push((real, depth + 1));
                            }
                        }
                        continue;
                    }
                    if !meta.is_file() {
                        continue;
                    }
                    let media = Media::of_path(&path);
                    if !media.loadable() && media != Media::Raw {
                        continue;
                    }
                    let Ok(real) = path.canonicalize() else {
                        continue;
                    };
                    if !seen_files.insert(real.clone()) {
                        continue;
                    }
                    out.items.push(MediaItem {
                        label: label_for(&real, &root),
                        path: real,
                        media,
                        bytes: meta.len(),
                    });
                }
            }
        }

        out.total = out.items.len();
        // Sort *before* truncating. Capping during the walk and sorting afterwards makes
        // the visible list depend on the order the filesystem happened to hand entries
        // back, which is not stable between runs.
        //
        // Ordered so the fastest route into a running program comes first: an `.asm` is
        // assembled straight into memory, where a tape plays in at 500 baud over about a
        // minute.
        out.items.sort_by(|a, b| {
            rank(&a.media)
                .cmp(&rank(&b.media))
                .then(a.label.cmp(&b.label))
        });
        out.items.truncate(crawl.max_files);
        out
    }

    /// Turn a label from a [`Scan`] back into a path.
    ///
    /// The only thing anywhere that does so, and it re-checks the answer is under one of
    /// the search directories after canonicalising — the same check `Root::resolve`
    /// makes, for the same reason. A caller that took a path from a request instead
    /// would be an arbitrary file read wearing a different hat.
    pub fn resolve(&self, label: &str) -> Option<PathBuf> {
        let item = self.scan_with(Crawl {
            max_files: usize::MAX,
            ..Crawl::default()
        });
        let found = item.find(label)?.path.clone();
        let under = self.dirs.iter().any(|d| {
            d.canonicalize()
                .map(|root| found.starts_with(root))
                .unwrap_or(false)
        });
        under.then_some(found)
    }
}

/// Put `bytes` into `dir` as `name`, without ever replacing a different file.
///
/// A file of that name that already holds these bytes is used as it is, so adding the same
/// thing twice adds it once. Otherwise the name gets ` (2)`, ` (3)` and so on until one is free,
/// so a disk the machine has written to is never overwritten by a fresh copy. The bytes go to
/// a hidden file first and are renamed into place once they are all there, so an interrupted
/// write leaves no half-written file for the library to list.
///
/// `name` is a file name, not a path: one with a separator in it, or a leading dot, is refused.
/// So is one Windows would read as something else: a `:` (a drive, or a stream beside the
/// file), a control character, or a device such as `NUL.cmd`.
pub fn place(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    use std::io::{Error, ErrorKind};
    if name.is_empty()
        || name.starts_with('.')
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
        || trs80_core::names::is_windows_device(name)
    {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            format!("{name:?} is not a file name"),
        ));
    }
    std::fs::create_dir_all(dir)?;
    let (stem, ext) = match name.rsplit_once('.') {
        Some((stem, ext)) => (stem, Some(ext)),
        None => (name, None),
    };
    for n in 1..100 {
        let candidate = match (n, ext) {
            (1, _) => name.to_string(),
            (n, Some(ext)) => format!("{stem} ({n}).{ext}"),
            (n, None) => format!("{stem} ({n})"),
        };
        let path = dir.join(&candidate);
        match std::fs::read(&path) {
            Ok(there) if there == bytes => return Ok(path),
            Ok(_) => continue,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                // Made new, never opened: a link planted at the hidden name is removed
                // rather than written through.
                let part = dir.join(format!(".{candidate}.part-{}", std::process::id()));
                if let Err(e) = crate::files::write_fresh(&part, bytes) {
                    let _ = std::fs::remove_file(&part);
                    return Err(e);
                }
                // Linked into its name rather than renamed: a link is refused when another
                // process took the name since it was found free, where a rename would replace
                // what it put there. A filesystem with no links, such as FAT, gets the rename.
                let placed = match std::fs::hard_link(&part, &path) {
                    Ok(()) => Ok(true),
                    Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(false),
                    Err(_) => std::fs::rename(&part, &path).map(|()| true),
                };
                let _ = std::fs::remove_file(&part);
                match placed {
                    Ok(true) => return Ok(path),
                    // Taken meanwhile: the next name, as for any other file already there.
                    Ok(false) => continue,
                    Err(e) => return Err(e),
                }
            }
            Err(e) => return Err(e),
        }
    }
    Err(Error::new(
        ErrorKind::AlreadyExists,
        format!("{name}: 99 different files by that name are already there"),
    ))
}

/// The directories `$TRS80_MEDIA_DIR` names, in order.
fn named_dirs() -> Vec<PathBuf> {
    crate::files::env_dirs(MEDIA_DIR_VAR)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_string()
}

/// The path relative to the directory it was found under, with `/` separators.
fn label_for(path: &Path, root: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Sort order: programs, then tapes, then disks, then what cannot be loaded.
fn rank(media: &Media) -> u8 {
    match media {
        Media::Program(_) => 0,
        Media::Tape => 1,
        Media::Disk => 2,
        Media::Raw => 3,
        Media::Unknown(_) => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Why a file cannot be loaded is said one way, naming what it is and what would load.
    ///
    /// Four surfaces each had their own sentence: the library said a .txt was "not
    /// something this machine reads", the CLI listed the extensions, an upload called a .bin
    /// "not a tape, disk or program", and a file dropped on the window was only described.
    /// An extension lowercased and without its dot, empty when there is none: one helper, which
    /// the CLI wrote out again for its containers and for `tape extract`.
    #[test]
    fn an_extension_is_lowercase_without_its_dot() {
        assert_eq!(extension(Path::new("GAME.CMD")), "cmd");
        assert_eq!(extension(Path::new("dir.d/readme")), "");
        assert_eq!(crate::media::extension(Path::new("a.Bas")), "bas");
    }

    /// Sizes read as people write them, and each kind has the heading a person would look
    /// under, one or many. The window and the CLI each had a copy of both.
    #[test]
    fn sizes_and_headings_read_as_people_write_them() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(2048), "2 KB");
        assert_eq!(human_size(3 * 1024 * 1024), "3.0 MB");
        assert_eq!(Media::Program("asm").heading(true), "Programs");
        assert_eq!(Media::Tape.heading(true), "Tapes");
        assert_eq!(Media::Disk.heading(true), "Disks");
        assert_eq!(Media::Raw.heading(true), "Raw images");
        assert_eq!(Media::Raw.heading(false), "Raw image");
        assert_eq!(Media::Unknown("txt".into()).heading(true), "Other");
    }

    /// An assembly source is named by one list, in any case. The bridge, the window's file
    /// dialog and both apps each kept their own.
    #[test]
    fn a_source_is_any_assembly_extension_in_any_case() {
        for name in ["a.asm", "B.Z80", "c.s", "D.MAC"] {
            assert!(is_source(Path::new(name)), "{name}");
        }
        for name in ["a.cmd", "b.bas", "asm", "c.asm.txt"] {
            assert!(!is_source(Path::new(name)), "{name}");
        }
        assert_eq!(SOURCE_EXTENSIONS, ["asm", "z80", "s", "mac"]);
    }

    #[test]
    fn why_a_file_cannot_load_names_it_and_what_would() {
        let raw = Media::of_path(Path::new("game.bin")).why_not().unwrap();
        assert!(raw.contains("no load address"), "{raw}");
        let txt = Media::of_path(Path::new("notes.txt")).why_not().unwrap();
        assert!(
            txt.contains(".txt") && txt.contains(".cas") && txt.contains(".dsk"),
            "{txt}"
        );
        assert!(!txt.contains("load address"), "{txt}");
        let bare = Media::of_path(Path::new("README")).why_not().unwrap();
        assert!(bare.contains("without an extension"), "{bare}");
        assert_eq!(Media::of_path(Path::new("game.cas")).why_not(), None);
    }

    /// A tape is loaded the way its first file says. Every surface told every tape to load
    /// with SYSTEM, which a BASIC program saved with CSAVE does not answer to: it wants CLOAD.
    #[test]
    fn a_tape_says_how_the_machine_loads_it() {
        let dir = std::env::temp_dir().join(format!("trs80-tape-hint-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        let basic = dir.join("prog.cas");
        std::fs::write(&basic, trs80_tape::basic_tape(b'A', &[0x00, 0x00])).unwrap();
        let hint = tape_hint(&basic);
        assert!(hint.contains("CLOAD") && !hint.contains("SYSTEM"), "{hint}");

        let system = dir.join("game.cas");
        let code = trs80_tape::system_tape(b"GAME", &[(0x7D00, vec![0xC9])], 0x7D00);
        std::fs::write(&system, code).unwrap();
        let hint = tape_hint(&system);
        assert!(hint.contains("SYSTEM") && hint.contains("GAME"), "{hint}");
        assert!(!hint.contains("CLOAD"), "{hint}");

        // A recording cannot be read this cheaply, so it gets both ways.
        let wav = dir.join("take.wav");
        std::fs::write(&wav, b"RIFF").unwrap();
        let hint = tape_hint(&wav);
        assert!(hint.contains("CLOAD") && hint.contains("SYSTEM"), "{hint}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The list says every extension the classifier knows, and nothing it does not.
    #[test]
    fn the_extension_list_is_what_the_classifier_knows() {
        for ext in EXTENSIONS {
            let media = Media::of_path(Path::new(&format!("x.{ext}")));
            assert!(
                !matches!(media, Media::Unknown(_)),
                "{ext} is listed but unknown"
            );
        }
        // And the other way: a few that should not be there.
        for ext in ["txt", "zip", "rom"] {
            assert!(!EXTENSIONS.contains(&ext));
        }
        // The disk extensions are exactly the ones the classifier calls a disk.
        let disks: Vec<&str> = EXTENSIONS
            .iter()
            .copied()
            .filter(|ext| Media::of_path(Path::new(&format!("x.{ext}"))) == Media::Disk)
            .collect();
        assert_eq!(disks, DISK_EXTENSIONS);
    }

    #[test]
    fn a_file_is_added_to_the_first_folder_searched() {
        let lib = MediaLibrary::from_dirs(vec![PathBuf::from("b")]).with_dir("a");
        assert_eq!(lib.destination(), Some(Path::new("a")));
        assert_eq!(MediaLibrary::from_dirs(Vec::new()).destination(), None);
    }

    #[test]
    fn placing_a_file_never_replaces_a_different_one() {
        let dir = scratch("place").join("new");
        let first = place(&dir, "Game.cmd", b"one").unwrap();
        assert_eq!(first, dir.join("Game.cmd"));
        // The same bytes again: the same file, nothing new written.
        assert_eq!(place(&dir, "Game.cmd", b"one").unwrap(), first);
        // Different bytes: a new name, and the first is untouched.
        let second = place(&dir, "Game.cmd", b"two").unwrap();
        assert_eq!(second, dir.join("Game (2).cmd"));
        assert_eq!(std::fs::read(&first).unwrap(), b"one");
        // And that copy is found again too, rather than a third.
        assert_eq!(place(&dir, "Game.cmd", b"two").unwrap(), second);
        assert_eq!(
            place(&dir, "Game.cmd", b"three").unwrap(),
            dir.join("Game (3).cmd")
        );
        assert_eq!(place(&dir, "README", b"x").unwrap(), dir.join("README"));
        assert_eq!(place(&dir, "README", b"y").unwrap(), dir.join("README (2)"));
        // Nothing half-written is left behind.
        let left: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with('.'))
            .collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn only_a_file_name_is_placed() {
        let dir = scratch("place-names");
        for name in [
            "",
            ".hidden",
            "../up.cmd",
            "a/b.cmd",
            "a\\b.cmd",
            // A drive, a stream, a device and a control character: on Windows the first
            // drops the folder, the second writes beside the file, the third goes nowhere.
            "C:x.cmd",
            "a.cmd:s",
            "NUL.cmd",
            "con .bas",
            "a\0b.cmd",
            "tab\there.cmd",
        ] {
            assert!(place(&dir, name, b"x").is_err(), "{name:?}");
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("trs80-media-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    /// A link planted at the hidden name a new file is written under is not followed.
    #[cfg(unix)]
    #[test]
    fn placing_a_file_does_not_follow_a_planted_link() {
        let dir = scratch("planted");
        let elsewhere = dir.join("elsewhere");
        std::fs::write(&elsewhere, b"not yours").unwrap();
        let part = dir.join(format!(".game.cas.part-{}", std::process::id()));
        std::os::unix::fs::symlink(&elsewhere, &part).unwrap();

        let placed = place(&dir, "game.cas", b"tape").unwrap();
        assert_eq!(std::fs::read(&elsewhere).unwrap(), b"not yours");
        assert_eq!(std::fs::read(placed).unwrap(), b"tape");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn touch(dir: &Path, rel: &str, bytes: usize) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![0u8; bytes]).unwrap();
    }

    fn of(name: &str) -> Media {
        Media::of_path(&PathBuf::from(name))
    }

    #[test]
    fn the_disk_containers_are_disks() {
        for name in ["trsdos.dsk", "game.DSK", "a.dmk", "b.jv1", "c.jv3"] {
            assert_eq!(of(name), Media::Disk, "{name}");
        }
    }

    #[test]
    fn the_tape_containers_are_tapes() {
        for name in ["game.cas", "GAME.CAS", "a.cpt", "b.wav"] {
            assert_eq!(of(name), Media::Tape, "{name}");
        }
    }

    /// A program carries the loader's own kind, not a display name.
    ///
    /// Routing a `.bas` to a drive would produce a disk that is not a disk, so these go
    /// to memory rather than to media — and the payload is what the agent wants, so the
    /// label and the loader cannot disagree.
    #[test]
    fn a_program_carries_the_kind_that_loads_it() {
        assert_eq!(of("hello.bas"), Media::Program("bas"));
        assert_eq!(of("game.cmd"), Media::Program("cmd"));
        assert_eq!(of("boot.asm"), Media::Program("asm"));
        assert_eq!(of("boot.Z80"), Media::Program("asm"));
        assert!(of("hello.bas").describe().contains("BASIC"));
        assert!(of("game.cmd").describe().contains("memory"));
    }

    /// A `.bin` is listed and refused, rather than hidden.
    ///
    /// Every program in a games folder ships one, so omitting them would make a picker
    /// look like it had missed a sixth of the files. It says why it is dim instead.
    #[test]
    fn a_raw_image_is_listed_but_not_loadable() {
        assert_eq!(of("game.bin"), Media::Raw);
        assert!(!of("game.bin").loadable());
        let why = of("game.bin").why_not().expect("a reason");
        assert!(why.contains("no load address"), "{why}");
        assert!(why.contains(".cas"), "{why}");
    }

    /// And anything else says what it was, rather than failing silently.
    #[test]
    fn anything_else_says_what_it_was() {
        assert_eq!(of("notes.txt"), Media::Unknown("txt".into()));
        assert!(of("notes.txt").describe().contains("txt"));
        assert_eq!(of("README"), Media::Unknown(String::new()));
        assert!(of("README").describe().contains("no extension"));
        assert!(!of("notes.txt").loadable());
    }

    /// A path with dots in the directory does not confuse it.
    #[test]
    fn only_the_last_extension_counts() {
        assert_eq!(of("/home/me/v1.2/trsdos.dsk"), Media::Disk);
    }

    /// The games repository keeps its files two directories down.
    #[test]
    fn the_crawl_reaches_a_file_two_levels_down() {
        let dir = scratch("depth");
        touch(&dir, "invaders/dist/invaders.cas", 16);
        touch(&dir, "invaders/src/invaders.asm", 16);

        let scan = MediaLibrary::from_dirs(vec![dir.clone()]).scan();
        let labels: Vec<&str> = scan.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(
            labels,
            ["invaders/src/invaders.asm", "invaders/dist/invaders.cas"],
            "programs sort before tapes, and both are found"
        );
        assert!(!scan.truncated());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `.git` is thousands of loose objects and nothing loadable.
    #[test]
    fn dot_directories_are_not_walked() {
        let dir = scratch("hidden");
        touch(&dir, ".git/objects/game.cas", 8);
        touch(&dir, ".hidden.cas", 8);
        touch(&dir, "real.cas", 8);

        let scan = MediaLibrary::from_dirs(vec![dir.clone()]).scan();
        assert_eq!(scan.items.len(), 1);
        assert_eq!(scan.items[0].label, "real.cas");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two search directories that overlap list a file once.
    #[test]
    fn a_file_reachable_twice_is_listed_once() {
        let dir = scratch("dedupe");
        touch(&dir, "sub/game.cas", 8);

        let lib = MediaLibrary::from_dirs(vec![dir.clone(), dir.join("sub")]);
        let scan = lib.scan();
        assert_eq!(scan.items.len(), 1, "{:?}", scan.items);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A crawl stopped by its folder cap says its list may be short. It said nothing, so a list
    /// missing whole folders looked complete.
    #[test]
    fn the_folder_cap_counts_as_a_short_list() {
        let dir = scratch("dircap");
        touch(&dir, "a/deep.cas", 8);
        let lib = MediaLibrary::from_dirs(vec![dir.clone()]);
        let scan = lib.scan_with(Crawl {
            max_dirs: 1,
            ..Crawl::default()
        });
        assert!(scan.items.is_empty(), "{:?}", scan.items);
        assert!(
            scan.truncated(),
            "the folder cap hid a folder and said nothing"
        );
        assert!(!lib.scan().truncated());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A linked folder or file in the library is not walked into or listed. `DirEntry::metadata`
    /// does not follow a link, and that is kept on purpose: a link planted in a downloaded
    /// folder would otherwise bring files from anywhere into the library, and a disk loaded
    /// through one would be written back wherever it led.
    #[cfg(unix)]
    #[test]
    fn a_linked_folder_is_not_walked_into() {
        let dir = scratch("linked");
        let elsewhere = scratch("linked-target");
        touch(&elsewhere, "far.cas", 8);
        touch(&dir, "near.cas", 8);
        std::os::unix::fs::symlink(&elsewhere, dir.join("games")).unwrap();
        std::os::unix::fs::symlink(elsewhere.join("far.cas"), dir.join("link.cas")).unwrap();
        let lib = MediaLibrary::from_dirs(vec![dir.clone()]);
        let labels: Vec<String> = lib.scan().items.into_iter().map(|i| i.label).collect();
        assert_eq!(labels, ["near.cas"]);
        assert_eq!(lib.resolve("games/far.cas"), None);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&elsewhere);
    }

    /// The cap keeps the *sorted* head, so the same run twice shows the same list.
    #[test]
    fn the_cap_truncates_deterministically_and_reports_the_total() {
        let dir = scratch("cap");
        for n in 0..10 {
            touch(&dir, &format!("game{n:02}.cas"), 8);
        }
        let lib = MediaLibrary::from_dirs(vec![dir.clone()]);
        let scan = lib.scan_with(Crawl {
            max_files: 3,
            ..Crawl::default()
        });
        assert_eq!(scan.total, 10);
        assert!(scan.truncated());
        let labels: Vec<&str> = scan.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["game00.cas", "game01.cas", "game02.cas"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Depth is a limit, not a suggestion.
    #[test]
    fn nothing_below_the_depth_limit_is_reported() {
        let dir = scratch("deep");
        touch(&dir, "a/b/c/d/e/deep.cas", 8);
        touch(&dir, "shallow.cas", 8);

        let lib = MediaLibrary::from_dirs(vec![dir.clone()]);
        let scan = lib.scan_with(Crawl {
            max_depth: 2,
            ..Crawl::default()
        });
        let labels: Vec<&str> = scan.items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["shallow.cas"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A directory that is not there is empty, not an error.
    #[test]
    fn a_search_path_that_does_not_exist_finds_nothing() {
        let lib = MediaLibrary::from_dirs(vec![PathBuf::from("/nowhere/at/all")]);
        assert!(lib.scan().items.is_empty());
    }

    /// Earliest directory wins, so `--media-dir` beats the environment.
    #[test]
    fn with_dir_goes_to_the_front_of_the_path() {
        let lib = MediaLibrary::from_dirs(vec![PathBuf::from("/b")]).with_dir("/a");
        assert_eq!(lib.dirs(), [PathBuf::from("/a"), PathBuf::from("/b")]);
    }

    /// `./media` is always the last resort, so the feature works with no configuration.
    #[test]
    fn the_default_path_ends_at_a_local_media_directory() {
        let lib = MediaLibrary::from_env();
        assert_eq!(lib.dirs().last(), Some(&PathBuf::from("media")));
    }

    /// A label resolves back to the file it came from, and nothing else does.
    #[test]
    fn only_a_label_from_the_scan_resolves() {
        let dir = scratch("resolve");
        touch(&dir, "sub/game.cas", 8);
        let lib = MediaLibrary::from_dirs(vec![dir.clone()]);

        assert_eq!(
            lib.resolve("sub/game.cas"),
            Some(dir.join("sub/game.cas").canonicalize().unwrap())
        );
        // Not a label the scan produced: no path, however it is spelled.
        assert_eq!(lib.resolve("../../etc/passwd"), None);
        assert_eq!(lib.resolve("/etc/passwd"), None);
        assert_eq!(lib.resolve("sub/absent.cas"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A symlink loop terminates rather than spinning.
    #[cfg(unix)]
    #[test]
    fn a_symlink_loop_terminates() {
        let dir = scratch("loop");
        touch(&dir, "sub/game.cas", 8);
        // sub/back points at the root it lives under.
        std::os::unix::fs::symlink(&dir, dir.join("sub/back")).unwrap();

        let scan = MediaLibrary::from_dirs(vec![dir.clone()]).scan();
        assert_eq!(scan.items.len(), 1, "{:?}", scan.items);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
