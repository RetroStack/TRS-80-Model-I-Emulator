//! The source the assembler reads: INCLUDE spliced in, line by line, with where each line came
//! from.

use super::*;

/// How deep one `INCLUDE` may sit inside another before the chain is refused.
pub(crate) const MAX_INCLUDE_DEPTH: usize = 8;

/// How many `INCLUDE`s one assembly may splice in all, and how many lines it may come to. The
/// depth limit alone let ten files that each include themselves ten times ask the host for a
/// hundred million reads.
pub(crate) const MAX_INCLUDES: usize = 256;
pub(crate) const MAX_LINES: usize = 200_000;

/// What one assembly's `INCLUDE`s have used of [`MAX_INCLUDES`], and whether they ran out.
#[derive(Default)]
pub(crate) struct Spliced {
    pub(crate) includes: usize,
    pub(crate) stopped: bool,
}

/// Whether an `INCLUDE` name has a Windows device in it: `CON`, `NUL`, `COM1` and the rest
/// name no file in any folder, with or without an extension, and reading `CON` waits on the
/// keyboard for ever. String work, like [`include_names_a_neighbour`].
///
/// The same rule as `trs80_core::names::is_windows_device`, which the media library and the
/// store share. This crate depends on nothing, so it keeps its own copy, and a test holds the
/// two together.
///
/// Each part is read the way Windows reads it: up to the first `.` or `:`, with trailing
/// spaces dropped, so `CON .asm` and `con:` are the console too. `CONIN$` and `CONOUT$` are
/// devices as well, and `COM` and `LPT` take a superscript digit as readily as a plain one.
pub(crate) fn include_names_a_device(name: &str) -> bool {
    name.split(['/', '\\']).any(|part| {
        let stem = part.split(['.', ':']).next().unwrap_or(part);
        let stem = stem.trim_end_matches(' ').to_uppercase();
        let numbered = |prefix: &str| {
            stem.strip_prefix(prefix).is_some_and(|n| {
                matches!(
                    n,
                    "1" | "2"
                        | "3"
                        | "4"
                        | "5"
                        | "6"
                        | "7"
                        | "8"
                        | "9"
                        | "\u{b9}"
                        | "\u{b2}"
                        | "\u{b3}"
                )
            })
        };
        matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || numbered("COM")
            || numbered("LPT")
    })
}

/// Whether an `INCLUDE` name is one a host may safely resolve.
///
/// A source file is data, and a downloaded `.asm` is data from a stranger. Every host
/// resolves the name against the including file's own directory by joining the two — and
/// a join discards its base when the name is absolute, so `INCLUDE "/home/me/.ssh/id_rsa"`
/// reads that file. The diagnostics carry the offending source line, so whatever was read
/// is then printed to the terminal, or into the context of the model that asked.
///
/// Checking here rather than in each host is what makes it true for all of them,
/// including ones written later. It is string work, so the crate still names no
/// filesystem: what a `..` or a leading separator *means* is the host's business, but
/// that this name has one is not.
pub(crate) fn include_names_a_neighbour(name: &str) -> bool {
    if name.is_empty() || name.starts_with('/') || name.starts_with('\\') {
        return false;
    }
    // A Windows drive or UNC prefix — `C:\...`, `C:/...`.
    if name.as_bytes().get(1) == Some(&b':') {
        return false;
    }
    !name.split(['/', '\\']).any(|c| c == "..")
}

/// One source line, lexed once and walked twice.
pub(crate) struct SrcLine {
    /// Where it is in the spliced stream, which is unique; the key for `line_pc`.
    pub(crate) index: usize,
    /// 1-based, within its own file.
    pub(crate) number: usize,
    /// The `INCLUDE`d file it came from, or `None` for the source itself.
    pub(crate) file: Option<String>,
    pub(crate) text: String,
    pub(crate) toks: Vec<Spanned>,
}

/// Lex every line, expanding `INCLUDE` as it goes.
/// Splice every `INCLUDE` into one stream of lines, each keeping its own file and its line
/// number within it. `file` is the `INCLUDE` name of `src`, or `None` for the source.
///
/// The number used to be the position in the spliced stream, so every line after an
/// `INCLUDE` was reported, and mapped in `line_addr`, as a line further down than it is.
pub(crate) fn flatten(
    src: &str,
    opts: &mut Options,
    out: &mut Vec<SrcLine>,
    errors: &mut Vec<Diagnostic>,
    spliced: &mut Spliced,
    depth: usize,
    file: Option<&str>,
) {
    for (i, text) in src.lines().enumerate() {
        if spliced.stopped {
            return;
        }
        if out.len() >= MAX_LINES {
            errors.push(Diagnostic {
                line: i + 1,
                col: None,
                len: 0,
                severity: Severity::Error,
                message: format!("the source comes to more than {MAX_LINES} lines"),
                source: text.to_string(),
                file: file.map(String::from),
            });
            spliced.stopped = true;
            return;
        }
        let toks = match lex::line(text) {
            Ok(t) => t,
            Err(e) => {
                errors.push(Diagnostic {
                    line: i + 1,
                    // The one position the assembler has always known and always dropped.
                    col: Some(e.col),
                    len: 0,
                    severity: Severity::Error,
                    message: e.message,
                    source: text.to_string(),
                    file: file.map(String::from),
                });
                continue;
            }
        };
        // An INCLUDE is spliced in place; anything else is kept as-is.
        let included = toks.iter().position(|t| match &t.tok {
            Tok::Ident(s) => s.trim_start_matches('.').eq_ignore_ascii_case("INCLUDE"),
            _ => false,
        });
        if let (Some(pos), Some(Tok::Str(name))) = (
            included,
            included.and_then(|p| toks.get(p + 1).map(|s| &s.tok)),
        ) {
            // The filename, which `pos + 1` already had to find in order to read it. On
            // an INCLUDE it is the last thing on the line, so `len: 0` — underline to the
            // end — covers it exactly.
            let at = toks.get(pos + 1).map(|s| s.col);
            if depth > MAX_INCLUDE_DEPTH {
                errors.push(Diagnostic {
                    line: i + 1,
                    col: at,
                    len: 0,
                    severity: Severity::Error,
                    message: format!("INCLUDE nested more than {MAX_INCLUDE_DEPTH} deep"),
                    source: text.to_string(),
                    file: file.map(String::from),
                });
                // A chain this deep is a file including itself, and every other INCLUDE at
                // this depth would say so again: one is enough.
                spliced.stopped = true;
                return;
            }

            let path = String::from_utf8_lossy(name).into_owned();
            if include_names_a_device(&path) {
                errors.push(Diagnostic {
                    line: i + 1,
                    col: at,
                    len: 0,
                    severity: Severity::Error,
                    message: format!("INCLUDE \"{path}\" names a Windows device, not a file"),
                    source: text.to_string(),
                    file: file.map(String::from),
                });
                continue;
            }
            spliced.includes += 1;
            if spliced.includes > MAX_INCLUDES {
                errors.push(Diagnostic {
                    line: i + 1,
                    col: at,
                    len: 0,
                    severity: Severity::Error,
                    message: format!(
                        "more than {MAX_INCLUDES} INCLUDEs in one assembly; does a file \
                         include itself?"
                    ),
                    source: text.to_string(),
                    file: file.map(String::from),
                });
                spliced.stopped = true;
                return;
            }
            if !include_names_a_neighbour(&path) {
                errors.push(Diagnostic {
                    line: i + 1,
                    col: at,
                    len: 0,
                    severity: Severity::Error,
                    message: format!(
                        "INCLUDE \"{path}\" must name a file beside the source, \
                         not an absolute or parent path"
                    ),
                    source: text.to_string(),
                    file: file.map(String::from),
                });
                continue;
            }
            // A label on the line names where the included code starts.
            if pos > 0 {
                out.push(SrcLine {
                    index: out.len(),
                    number: i + 1,
                    file: file.map(String::from),
                    text: text.to_string(),
                    toks: toks[..pos].to_vec(),
                });
            }
            let body = match opts.include.as_mut() {
                Some(f) => f(&path),
                None => Err(
                    "this assembler cannot read other files; paste its contents instead"
                        .to_string(),
                ),
            };
            match body {
                Ok(body) => flatten(&body, opts, out, errors, spliced, depth + 1, Some(&path)),
                Err(why) => errors.push(Diagnostic {
                    line: i + 1,
                    col: at,
                    len: 0,
                    severity: Severity::Error,
                    message: format!("cannot resolve INCLUDE \"{path}\": {why}"),
                    source: text.to_string(),
                    file: file.map(String::from),
                }),
            }
            continue;
        }
        out.push(SrcLine {
            index: out.len(),
            number: i + 1,
            file: file.map(String::from),
            text: text.to_string(),
            toks,
        });
    }
}
