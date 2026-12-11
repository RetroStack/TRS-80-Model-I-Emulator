//! What the assembler says about a line, and where on it: `Diagnostic`, and the heuristic that
//! finds the column of the token a message names.

use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub struct Diagnostic {
    pub line: usize,
    /// Where on the line the problem is, as a **0-based byte offset** into `source` — the
    /// same convention [`lex::Spanned::col`] and [`lex::LexError::col`] use.
    ///
    /// `None` more often than you would hope, and deliberately so. The lexer reports a
    /// position; everything the two passes find travels as an [`AsmError`], which names the
    /// token it is about when there is one, and the column is where that token is on the
    /// line. A token that appears twice, or one the lexer kept no spelling of (a number, a
    /// string), gives no column: that is not certain, so nothing is reported.
    ///
    /// A caret on the wrong token is worse than no caret: it sends someone to study a line
    /// that is fine, and they believe it, because the tool sounded sure.
    pub col: Option<usize>,
    /// How many bytes from `col` the problem covers. `0` means "no better idea than the
    /// whole line", which is also what every `col: None` diagnostic carries.
    pub len: usize,
    pub severity: Severity,
    pub message: String,
    pub source: String,
    /// The `INCLUDE`d file the line is in, as the `INCLUDE` named it; `None` for the source
    /// itself. [`line`](Self::line) counts within that file.
    pub file: Option<String>,
}

impl core::fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let what = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        // A line from an included file says which file; one from the source itself reads
        // as it always did.
        if let Some(file) = &self.file {
            write!(f, "{file} ")?;
        }
        // 1-based for a person: `col` is an offset into a byte slice, but "column 0" is
        // not a thing anyone says about a line of text, and every other compiler counts
        // from one here.
        match self.col {
            Some(col) => write!(
                f,
                "line {}, column {}: {what}: {}",
                self.line,
                col + 1,
                self.message
            )?,
            None => write!(f, "line {}: {what}: {}", self.line, self.message)?,
        }
        // Bounded, because this line is echoed back to whoever asked — including a
        // language model, through `trs80_file op:"load" kind:"asm"`. Assembling a file
        // that is not assembly quotes its contents in the error, which turns the tool
        // into a way of reading a file it was never asked to read. Confinement to the
        // file root bounds *which* files; this bounds how much of one comes back.
        const ECHO: usize = 60;
        let src = self.source.trim_end();
        if !src.trim().is_empty() {
            match src.char_indices().nth(ECHO) {
                Some((cut, _)) => write!(f, "\n  {}…", &src[..cut])?,
                None => write!(f, "\n  {src}")?,
            }
        }
        Ok(())
    }
}

impl core::error::Error for Diagnostic {}

pub(crate) fn diag(l: &SrcLine, severity: Severity, error: impl Into<AsmError>) -> Diagnostic {
    let error = error.into();
    let (col, len) = error
        .subject
        .as_deref()
        .and_then(|subject| locate(l, subject))
        .unzip_or_default();
    Diagnostic {
        line: l.number,
        col,
        len,
        severity,
        message: error.message,
        source: l.text.clone(),
        file: l.file.clone(),
    }
}

/// Where on the line `want` is, if exactly one token is it.
///
/// Case-insensitively, because a mnemonic reaches the message already upper-cased
/// (`inst::encode` does that at its door) while the source may well be lower-case.
///
/// **Exactly one, or nothing.** `LD A,FOO+FOO` names `FOO` twice and there is no reason to
/// prefer either; underlining the first would be a guess dressed as a fact.
fn locate(l: &SrcLine, want: &str) -> Option<(usize, usize)> {
    let want = want.trim();
    if want.is_empty() {
        return None;
    }
    let mut found = None;
    for s in &l.toks {
        let Some(len) = spelt(&s.tok, want) else {
            continue;
        };
        if found.is_some() {
            return None;
        }
        found = Some((s.col, len));
    }
    found
}

/// How wide `tok` is in the source, if it is the thing `want` names.
///
/// Only the tokens whose source spelling survived lexing can answer. `Tok::Num` threw the
/// text away — `100`, `64h` and `$40` all arrive as the same `i64` — and `Tok::Str`
/// collapsed its doubled quotes, so neither can say how many bytes it occupied.
pub(crate) fn spelt(tok: &Tok, want: &str) -> Option<usize> {
    match tok {
        Tok::Ident(name) if name.eq_ignore_ascii_case(want) => Some(name.len()),
        Tok::Punct(c) if want.len() == 1 && want.starts_with(*c) => Some(1),
        Tok::Here if want == "$" => Some(1),
        _ => None,
    }
}

/// `Option<(a, b)>` to `(Option<a>, b)`, with `0` for the length there is no better guess
/// for. A free function only because `Option::unzip` does not exist for this shape.
trait UnzipOrDefault {
    fn unzip_or_default(self) -> (Option<usize>, usize);
}

impl UnzipOrDefault for Option<(usize, usize)> {
    fn unzip_or_default(self) -> (Option<usize>, usize) {
        match self {
            Some((col, len)) => (Some(col), len),
            None => (None, 0),
        }
    }
}
