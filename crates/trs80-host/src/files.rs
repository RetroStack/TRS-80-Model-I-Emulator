//! Writing a file whole, or not at all; and this user's own folder for what is kept between runs.

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Put `bytes` in place of whatever `path` holds, through a sibling temp file and a rename, so
/// a write cut short leaves the old file as it was. The temp file goes again if anything fails.
///
/// The temp file is made new, never opened: a link left where it goes is removed rather than
/// written through, so the write cannot be steered onto another file.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut tmp = OsString::from(path.as_os_str());
    tmp.push(".trs80-tmp");
    let tmp = PathBuf::from(tmp);
    let written = write_fresh(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// Whether a new file may go at `path`: wherever nothing is yet, or anywhere when told to.
///
/// There is no copy of an image this program did not make, so writing over one is silent
/// and unrecoverable. The window, the agent and the command line ask this one question and
/// answer it in their own words, with [`already_there`].
pub fn may_write(path: &Path, force: bool) -> bool {
    force || !path.exists()
}

/// The refusal when [`may_write`] says no. `flag` is how the reader says "do it anyway"
/// (`--force` on a command line, `force` to an agent) and `verb` what that would do.
pub fn already_there(path: &Path, flag: &str, verb: &str) -> String {
    format!(
        "{} already exists; pass {flag} to {verb} it",
        path.display()
    )
}

/// Make the folder a new file at `path` is going into, if it is not there yet.
///
/// A plausible path into a folder not made yet came back as a bare `os error 2`, naming
/// neither the file nor the folder; this error names the folder.
pub fn make_room(path: &Path) -> io::Result<()> {
    let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return Ok(());
    };
    std::fs::create_dir_all(parent)
        .map_err(|e| io::Error::new(e.kind(), format!("creating {}: {e}", parent.display())))
}

/// Write `bytes` to a file made new at `path`, and wait until they are on the disk.
///
/// Whatever is at `path` already goes first. A link planted there is removed, not followed, so
/// the bytes cannot be steered onto another file; anything left over from a write that died
/// goes the same way. For the hidden half of a write that is renamed into place afterwards.
pub fn write_fresh(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let _ = std::fs::remove_file(path);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut file| file.write_all(bytes).and_then(|()| file.sync_all()))
}

/// The most a disk image file can be: the largest DMK, 160 two-sided tracks of 0x3FFF bytes,
/// is a little over 8 MiB.
pub const DISK_MOST: u64 = 16 << 20;
/// The most a `.cas` or `.cpt` tape can be. A tape becomes a pulse timeline at about a
/// hundred bytes for every byte of tape, so this is what keeps a large file from taking the
/// memory of a phone; a whole 48K memory dump is under 50 KB.
pub const TAPE_MOST: u64 = 1 << 20;
/// The most a `.wav` recording can be: some 25 minutes of CD-quality mono, far longer than a
/// program on tape. A recording is decoded to 16-bit mono samples with the file still held,
/// so an 8-bit one takes three times its size at the peak: about 384 MB here, where the
/// 640 MiB first chosen came to nearly 2 GB.
pub const WAV_MOST: u64 = 128 << 20;
/// The most a source file, a program file or a saved state can be.
pub const TEXT_MOST: u64 = 16 << 20;

/// Read a whole file that may be at most `most` bytes, refusing a larger one before reading
/// any of it.
///
/// Every loader read whole files with no limit, and a tape is decoded at a hundred bytes for
/// every one read, so a 20 MB `.cas` asked the machine thread for 2.7 GB: enough to end a
/// phone app. The size is checked first and the read stops one byte past the limit, so a
/// file that grows while it is read, or a device that never ends, is refused too.
pub fn read_at_most(path: &Path, most: u64) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let too_big = |size: u64| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{size} bytes is more than the {most} this can be"),
        )
    };
    let file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    if size > most {
        return Err(too_big(size));
    }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(most + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Err(too_big(bytes.len() as u64));
    }
    Ok(bytes)
}

/// This user's own folder for what the app keeps between runs, whichever folder it was started
/// in: `~/Library/Application Support/trs80` on macOS, `%APPDATA%\trs80` on Windows, and
/// `$XDG_DATA_HOME/trs80` or `~/.local/share/trs80` elsewhere. `None` when the system does not
/// say where that is.
///
/// For what must not come from a folder someone else made, as a working directory can be.
pub fn user_dir() -> Option<PathBuf> {
    user_dir_from(|name| std::env::var_os(name))
}

fn user_dir_from(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let set = |name: &str| {
        var(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let base = if cfg!(windows) {
        set("APPDATA")?
    } else if cfg!(target_os = "macos") {
        set("HOME")?.join("Library").join("Application Support")
    } else {
        set("XDG_DATA_HOME")
            .or_else(|| set("HOME").map(|home| home.join(".local").join("share")))?
    };
    Some(base.join("trs80"))
}

/// The folders a search-path variable names, in order: split the platform's way, so a
/// Windows user writes `;` and a Unix user `:`, with empty entries dropped.
pub(crate) fn env_dirs(var: &str) -> Vec<PathBuf> {
    split_dirs(std::env::var_os(var))
}

fn split_dirs(value: Option<OsString>) -> Vec<PathBuf> {
    match value {
        Some(v) => std::env::split_paths(&v)
            .filter(|p| !p.as_os_str().is_empty())
            .collect(),
        None => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty entry in a search path is no folder: `a::b` is two, not three.
    #[test]
    fn a_search_path_skips_empty_entries() {
        let joined = std::env::join_paths(["a", "", "b"]).unwrap();
        assert_eq!(
            split_dirs(Some(joined)),
            vec![PathBuf::from("a"), PathBuf::from("b")]
        );
        assert!(split_dirs(None).is_empty());
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("trs80-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A file larger than the limit is refused from its size, without being read; one at
    /// the limit is read whole.
    #[test]
    fn a_file_over_the_limit_is_refused_unread() {
        let dir = std::env::temp_dir().join(format!("trs80-most-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let big = dir.join("big.dsk");
        // Sparse: 64 MiB that takes no room and no time to make.
        std::fs::File::create(&big)
            .unwrap()
            .set_len(64 << 20)
            .unwrap();
        let e = read_at_most(&big, DISK_MOST).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidData);
        assert!(e.to_string().contains("67108864 bytes"), "{e}");

        let small = dir.join("small.cas");
        std::fs::write(&small, [7u8; 10]).unwrap();
        assert_eq!(read_at_most(&small, 10).unwrap(), [7u8; 10]);
        assert!(read_at_most(&small, 9).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_is_written_and_then_replaced_whole() {
        let dir = scratch("replace");
        let path = dir.join("kept.json");
        replace(&path, b"first").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"first");
        replace(&path, b"second, and longer").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second, and longer");
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(left.len(), 1, "no temp file is left behind");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_replace_leaves_what_was_there_and_no_temp_file() {
        let dir = scratch("failed");
        // A folder where the file should be: the rename over it fails.
        let path = dir.join("kept.json");
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("inside"), b"untouched").unwrap();
        assert!(replace(&path, b"new").is_err());
        assert_eq!(std::fs::read(path.join("inside")).unwrap(), b"untouched");
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(left.len(), 1, "the temp file went again");
        // And a folder that is not there at all.
        assert!(replace(&dir.join("missing").join("kept.json"), b"new").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A link planted where the temp file goes is not written through.
    #[cfg(unix)]
    #[test]
    fn a_link_where_the_temp_file_goes_is_not_followed() {
        let dir = scratch("link");
        let elsewhere = dir.join("elsewhere");
        std::fs::write(&elsewhere, b"not yours").unwrap();
        let path = dir.join("kept.json");
        std::os::unix::fs::symlink(&elsewhere, dir.join("kept.json.trs80-tmp")).unwrap();
        replace(&path, b"kept").unwrap();
        assert_eq!(std::fs::read(&elsewhere).unwrap(), b"not yours");
        assert_eq!(std::fs::read(&path).unwrap(), b"kept");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_users_folder_is_where_the_system_says() {
        let root = if cfg!(windows) {
            "C:\\Users\\me"
        } else {
            "/home/me"
        };
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| OsString::from(v.replace("ROOT", root)))
            }
        };
        let home = user_dir_from(env(&[("HOME", "ROOT"), ("APPDATA", "ROOT")])).unwrap();
        assert!(
            home.starts_with(root) && home.ends_with("trs80"),
            "{home:?}"
        );
        if cfg!(target_os = "macos") {
            assert!(home.to_string_lossy().contains("Application Support"));
        }
        assert_eq!(user_dir_from(env(&[])), None, "nowhere said, nowhere kept");
        assert_eq!(
            user_dir_from(env(&[("HOME", "relative"), ("APPDATA", "relative")])),
            None,
            "a relative folder would follow the working directory"
        );
    }
}
