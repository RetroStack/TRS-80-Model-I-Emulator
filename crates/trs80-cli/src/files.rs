//! Reading and writing the files a subcommand names, with the path in every error, and saying when
//! one was replaced.

use super::*;

/// The bytes of the file at `path`, or why not, naming the file: `reading <path>`, the words
/// every reader in this crate uses. Each site used to write out its own `with_context`, and two
/// said the path as a quoted Rust string.
pub(crate) fn read_file(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).with_context(|| format!("reading {}", path.display()))
}

/// The text of the file at `path`, or why not, naming the file. See [`read_file`].
pub(crate) fn read_text(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
}

/// Write `bytes` to `path`, and say so on stderr when that replaced a file.
///
/// These writers overwrite, as they always have; `disk` and `dos` refuse without `--force`,
/// and making the rest do so would break the scripts that rely on it. Said, so that
/// `tape convert a.wav game.cas` no longer destroys game.cas unannounced.
pub(crate) fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let replacing = path.exists();
    std::fs::write(path, bytes).with_context(|| format!("writing {}", path.display()))?;
    if replacing {
        say(&format!("replaced {}", path.display()));
    }
    Ok(())
}

/// When `path` was last written, if it is there: taken before a save the host makes, so the
/// replacement can be said after it.
pub(crate) fn written_at(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// After a save the host made, say the file it replaced, if it replaced one.
pub(crate) fn said_replaced(path: &Path, before: Option<std::time::SystemTime>) {
    if before.is_some() && written_at(path) != before {
        say(&format!("replaced {}", path.display()));
    }
}
