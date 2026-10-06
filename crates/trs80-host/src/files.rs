//! Writing a file whole, or not at all.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

/// Put `bytes` in place of whatever `path` holds, through a sibling temp file and a rename, so
/// a write cut short leaves the old file as it was. The temp file goes again if anything fails.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut tmp = OsString::from(path.as_os_str());
    tmp.push(".trs80-tmp");
    let tmp = PathBuf::from(tmp);
    let written = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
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
}
