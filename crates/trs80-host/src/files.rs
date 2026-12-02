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

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("trs80-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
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
