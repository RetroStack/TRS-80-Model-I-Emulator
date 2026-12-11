//! What the handlers share beyond the wire contract: reading and writing a file under the root,
//! and the small checks that turn a request's loose fields into the values a handler needs,
//! each refusing with the words a caller can act on.
//!
//! These lived in [`request`](super::request), which says it is pure serde; moved here as they
//! were, so the contract reads as one and the handlers import these once.

use super::request::{bad, FileReq, ToolError};
use crate::encode;

/// Read a file, naming it and the attempt if that fails.
///
/// `ToolError::Io` renders the `io::Error` alone, so a model was handed
/// `No such file or directory (os error 2)` with no path and no operation — while the
/// CLI beside it says `reading "nope.jv1"` and the root check says which root refused.
/// Same tool, wildly uneven answers.
///
/// Programs, sources and saved states, all of them far smaller than
/// [`TEXT_MOST`](trs80_host::files::TEXT_MOST): a larger file is refused from its size before
/// any of it is read, where this once read whatever it was pointed at.
pub(super) fn read_file(p: &std::path::Path) -> Result<Vec<u8>, ToolError> {
    trs80_host::files::read_at_most(p, trs80_host::files::TEXT_MOST)
        .map_err(|e| bad(format!("reading {}: {e}", p.display())))
}

pub(super) fn read_text(p: &std::path::Path) -> Result<String, ToolError> {
    String::from_utf8(read_file(p)?).map_err(|_| {
        bad(format!(
            "reading {}: stream did not contain valid UTF-8",
            p.display()
        ))
    })
}

/// Write a file whole, and say whether one was there to replace.
///
/// Through [`trs80_host::files::replace`], never in place: a write cut short leaves the old
/// file as it was, and a new file renamed over the old one does not write through a hard link
/// to whatever file outside the root shares its inode, as `fs::write` did.
pub(super) fn write_file(p: &std::path::Path, bytes: &[u8]) -> Result<bool, ToolError> {
    let existed = p.exists();
    trs80_host::files::replace(p, bytes)
        .map_err(|e| bad(format!("writing {}: {e}", p.display())))?;
    Ok(existed)
}

/// What a save's reply opens with: whether it made a file or replaced one. A save over an
/// existing file is allowed, so the reply is where a caller learns that one was there.
pub(super) fn wrote(replaced: bool) -> &'static str {
    if replaced {
        "replaced"
    } else {
        "wrote"
    }
}

/// An address-style register value, as `call` and `start` take them.
///
/// Hex needs a marker. Responses print addresses bare (`entry=7D00`), so feeding one
/// straight back is the obvious mistake to make; [`encode::addr`] says what the accepted
/// forms are rather than just refusing.
pub(super) fn parse_reg(v: &Option<String>, what: &str) -> Result<Option<u16>, ToolError> {
    v.as_deref().map(|s| encode::addr(what, s)).transpose()
}

/// An 8-bit register value. It was read as sixteen bits and cut down, so `a:0x1FF` set
/// A to FF and said nothing.
pub(super) fn parse_reg8(v: &Option<String>, what: &str) -> Result<Option<u8>, ToolError> {
    let Some(n) = parse_reg(v, what)? else {
        return Ok(None);
    };
    let s = v.as_deref().unwrap_or_default();
    u8::try_from(n).map(Some).map_err(|_| {
        bad(format!(
            "{what} {s:?} is beyond 0xFF, the most eight bits hold"
        ))
    })
}

/// The container is decided by the path, so a `kind` that names a different one is a
/// mistake worth reporting rather than ignoring.
///
/// `insert` and `save` both derive the format from the extension, which meant `kind`
/// was accepted and then discarded: `{"kind":"wav","path":"x.cas"}` loaded a CAS file
/// and said nothing. `"tape"` is the spelling that means "whatever the path says".
pub(super) fn check_container(kind: &str, path: &std::path::Path) -> Result<(), ToolError> {
    if kind == "tape" {
        return Ok(());
    }
    let actual = trs80_host::tape_format_of(path);
    let Some(named) = trs80_host::TapeFormat::from_extension(kind) else {
        return Ok(());
    };
    if named != actual {
        return Err(bad(format!(
            "kind {kind:?} does not match {}, which is {}; \
             use kind \"tape\" to take the container from the path",
            path.display(),
            actual.name()
        )));
    }
    Ok(())
}

/// The cable carries four drives, so `drive` is 0 to 3.
pub(super) fn check_drive(drive: Option<usize>) -> Result<usize, ToolError> {
    match drive.unwrap_or(0) {
        d if d < 4 => Ok(d),
        other => Err(bad(format!(
            "drive {other} does not exist; the cable carries four, 0 to 3"
        ))),
    }
}

/// A load's source: `source` when given, else the file at `path`, and a load given neither says
/// so. `load bas` and `load asm` each wrote the match.
pub(super) fn source_or_path(r: &FileReq, what: &str) -> Result<String, ToolError> {
    match (&r.source, &r.path) {
        (Some(s), _) => Ok(s.clone()),
        (None, Some(p)) => read_text(p),
        _ => Err(bad(format!("{what} needs source or path"))),
    }
}

/// ` entry=7D00` after a load's message, or nothing when there is no entry point.
pub(super) fn entry_note(entry: Option<u16>) -> String {
    entry.map(|e| format!(" entry={e:04X}")).unwrap_or_default()
}

/// The path a file request names, or a message saying which request wanted one.
///
/// Six arms of the file dispatcher opened with the same four lines and the same
/// `"{what} needs a path"` wording; this is those, once, beside the other request-field
/// validators.
pub(super) fn need_path(r: &FileReq, what: &str) -> Result<std::path::PathBuf, ToolError> {
    r.path
        .clone()
        .ok_or_else(|| bad(format!("{what} needs a path")))
}

/// A machine has two cassette decks, so `deck` is 0 or 1.
///
/// This used to be `.min(1)`, which quietly turned every out-of-range deck into deck 1
/// — so `{"deck": 2}` ejected a tape the caller had not named.
pub(super) fn check_deck(deck: Option<usize>) -> Result<usize, ToolError> {
    match deck.unwrap_or(0) {
        d @ (0 | 1) => Ok(d),
        other => Err(bad(format!(
            "deck {other} does not exist; there are two, 0 and 1"
        ))),
    }
}

/// Which container to write a disk image in, from its extension.
///
/// Reading never does this — all three formats travel as `.dsk`, so the contents
/// decide. Writing is the other way round: the name is the instruction.
pub(super) fn disk_format_of(path: &std::path::Path) -> Result<trs80_disk::Format, ToolError> {
    path.extension()
        .and_then(|e| e.to_str())
        .and_then(trs80_disk::Format::from_extension)
        .ok_or_else(|| {
            bad(format!(
                "{}: name it .jv1, .jv3 or .dmk so there is no doubt which container to write",
                path.display()
            ))
        })
}
