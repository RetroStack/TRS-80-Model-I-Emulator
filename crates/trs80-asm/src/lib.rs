//! A Z80 assembler for the TRS-80 Model I, covering the undocumented instruction set.
//!
//! # Both syntaxes, no dialect switch
//!
//! EDTASM and modern (z80asm/zmac) sources both assemble without being told which is
//! which. The two genuine ambiguities resolve from context — see [`lex`] — so a file
//! that mixes them, which is what happens when half the source came off a 1980
//! listing, still produces the right bytes.
//!
//! # Two passes, and no relaxation
//!
//! An instruction's length is a pure function of its *syntactic* form, so pass one
//! knows every address exactly without knowing any symbol's value. Nothing is ever
//! relaxed: a `JR` out of range is an error naming the actual distance, not a silent
//! promotion to `JP`. One source line is always one instruction of the size the
//! listing shows, which is what makes a listing worth reading.
//!
//! # What is deliberately absent
//!
//! Macros, conditional assembly, `DEFL`, `.PHASE`, relocatable output and Intel 8080
//! mnemonics. Macros in particular would need an expansion phase larger than the rest
//! of the crate, and anything generating source for this assembler can expand its own
//! repetition.
//!
//! ```
//! use trs80_asm::{assemble, Options};
//! let a = assemble("        ORG 7D00h\nSTART:  LD HL,3C00h\n        LD (HL),'A'\n        RET\n        END START\n",
//!                  Options::default()).unwrap();
//! assert_eq!(a.image.segments[0].bytes, vec![0x21, 0x00, 0x3C, 0x36, 0x41, 0xC9]);
//! assert_eq!(a.image.entry, Some(0x7D00));
//! ```

#![no_std]

extern crate alloc;

#[cfg(test)]
extern crate std;

pub mod expr;
pub mod hl;
pub mod inst;
pub mod lex;
pub mod out;

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use expr::{Ctx, Parser};
use inst::{Op, Reg16};
use lex::{Spanned, Tok};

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

/// A contiguous run of assembled bytes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Segment {
    pub org: u16,
    pub bytes: Vec<u8>,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Image {
    pub segments: Vec<Segment>,
    /// The transfer address from `END`, if given.
    pub entry: Option<u16>,
}

impl Image {
    pub fn len(&self) -> usize {
        self.segments.iter().map(|s| s.bytes.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Symbol {
    pub name: String,
    pub value: i64,
    /// How many times it was referred to; zero means a dead label.
    pub refs: u32,
    /// False for `EQU` constants.
    pub is_address: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Assembly {
    pub image: Image,
    pub symbols: Vec<Symbol>,
    pub listing: String,
    pub warnings: Vec<Diagnostic>,
    /// Which address each line of source assembled to, in source order.
    ///
    /// Only lines that emitted bytes appear. A comment, a label on its own, an `EQU` or an
    /// `ORG` produces no address because there is none to show: nothing of it is in memory.
    pub line_addr: Vec<LineAddr>,
}

/// One line of source, and where its bytes went.
///
/// The listing has always carried this — it is the `7D00  3E 05` down its left margin —
/// but only as text, so the only way to get at it was to parse the listing back. That would
/// be a second description of the same fact, free to disagree with the first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LineAddr {
    /// 1-based, matching [`Diagnostic::line`]. Always a line of the source itself: a line
    /// from an `INCLUDE`d file has no line here to map to, so it is not listed.
    pub line: usize,
    pub pc: u16,
    /// How many bytes this line emitted. Never 0: a line that emitted none is not listed.
    pub len: u16,
}

/// Resolves an `INCLUDE` name to source text, or says why it could not: in the host's own
/// words, typically the path it tried and what the system said, which the diagnostic
/// carries. Supplied by the caller so this crate never has to name a filesystem.
pub type IncludeResolver = alloc::boxed::Box<dyn FnMut(&str) -> Result<String, String>>;

/// How deep one `INCLUDE` may sit inside another before the chain is refused.
const MAX_INCLUDE_DEPTH: usize = 8;

/// How many `INCLUDE`s one assembly may splice in all, and how many lines it may come to. The
/// depth limit alone let ten files that each include themselves ten times ask the host for a
/// hundred million reads.
const MAX_INCLUDES: usize = 256;
const MAX_LINES: usize = 200_000;

/// What one assembly's `INCLUDE`s have used of [`MAX_INCLUDES`], and whether they ran out.
#[derive(Default)]
struct Spliced {
    includes: usize,
    stopped: bool,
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
fn include_names_a_device(name: &str) -> bool {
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
fn include_names_a_neighbour(name: &str) -> bool {
    if name.is_empty() || name.starts_with('/') || name.starts_with('\\') {
        return false;
    }
    // A Windows drive or UNC prefix — `C:\...`, `C:/...`.
    if name.as_bytes().get(1) == Some(&b':') {
        return false;
    }
    !name.split(['/', '\\']).any(|c| c == "..")
}

/// How to assemble.
pub struct Options {
    /// Where code starts when the source has no `ORG`.
    pub origin: u16,
    pub include: Option<IncludeResolver>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            origin: 0x7D00,
            include: None,
        }
    }
}

impl core::fmt::Debug for Options {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Options")
            .field("origin", &self.origin)
            .field("include", &self.include.is_some())
            .finish()
    }
}

/// One source line, lexed once and walked twice.
struct SrcLine {
    /// Where it is in the spliced stream, which is unique; the key for `line_pc`.
    index: usize,
    /// 1-based, within its own file.
    number: usize,
    /// The `INCLUDE`d file it came from, or `None` for the source itself.
    file: Option<String>,
    text: String,
    toks: Vec<Spanned>,
}

/// What went wrong on a line, and the token on it the problem is about, if one is.
///
/// The token is what puts a caret under the right place, and it is named where the error is
/// made, by the code that knows which token it was looking at. It used to be read back out
/// of the message afterwards (a backticked word, an "unknown instruction" prefix, an "is not
/// defined" suffix), so rewording a message could silently cost it its caret, and a message
/// that named its token any other way, such as the duplicate-label one, never had one.
///
/// Displays as the message alone, so turning one into text is what it always was.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AsmError {
    pub message: String,
    /// The token's spelling, compared without regard to case. `None` when the problem is not
    /// one token's: a value out of range, an operand that does not fit.
    pub subject: Option<String>,
}

impl AsmError {
    /// An error about one token on the line.
    pub fn about(subject: impl Into<String>, message: impl Into<String>) -> AsmError {
        AsmError {
            message: message.into(),
            subject: Some(subject.into()),
        }
    }
}

impl From<String> for AsmError {
    fn from(message: String) -> AsmError {
        AsmError {
            message,
            subject: None,
        }
    }
}

impl From<&str> for AsmError {
    fn from(message: &str) -> AsmError {
        AsmError::from(message.to_string())
    }
}

impl core::fmt::Display for AsmError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.message)
    }
}

impl core::error::Error for AsmError {}

/// What a token is called in source, for an error about it: its spelling, or `None` for one
/// whose spelling the lexer did not keep (a number, a string), which no caret could find.
pub(crate) fn spelling(tok: &Tok) -> Option<String> {
    match tok {
        Tok::Ident(name) => Some(name.clone()),
        Tok::Punct(c) => Some(c.to_string()),
        Tok::Here => Some("$".to_string()),
        Tok::Num(_) | Tok::Str(_) => None,
    }
}

/// What a source with no entry point is told to add, in every message that says it has none.
/// The CLI retyped it at three places and the agent paraphrased it.
pub const NO_ENTRY_HINT: &str = "add END <label or address>";

/// An address or other 16-bit value in a sentence, as the style rule writes it: `0x7D00`.
pub(crate) fn hex16(v: u32) -> String {
    format!("0x{v:04X}")
}

/// A value an expression gave, in a sentence: `0x7D00` when it fits in 16 bits, and the
/// decimal number it is otherwise, so `EQU -1` is not printed as sixteen Fs.
pub(crate) fn hex_or_decimal(v: i64) -> String {
    match u16::try_from(v) {
        Ok(v) => hex16(u32::from(v)),
        Err(_) => v.to_string(),
    }
}

/// An error about `tok`, with it as the subject when it can be found on the line.
pub(crate) fn about_token(tok: &Tok, message: String) -> AsmError {
    match spelling(tok) {
        Some(s) => AsmError::about(s, message),
        None => AsmError::from(message),
    }
}

struct Symbols {
    map: BTreeMap<String, Symbol>,
    /// The most recent global label, which scopes `.NAME` locals.
    scope: String,
    /// Every symbol's value at the end of the previous lenient pass, for reading one that
    /// this pass has not reached yet. Empty on the first.
    guess: BTreeMap<String, i64>,
}

impl Symbols {
    fn qualify(&self, name: &str) -> String {
        if name.starts_with('.') || name.starts_with('@') {
            format!("{}{}", self.scope, name)
        } else {
            name.to_string()
        }
    }
}

struct EvalCtx<'a> {
    syms: &'a mut Symbols,
    pc: u16,
    lenient: bool,
}

impl Ctx for EvalCtx<'_> {
    fn lookup(&mut self, name: &str) -> Option<i64> {
        let key = self.syms.qualify(name);
        match self.syms.map.get_mut(&key) {
            Some(s) => {
                s.refs += 1;
                Some(s.value)
            }
            // A symbol defined further down, read in a lenient pass: last pass's value, which
            // is what lets a forward `EQU` settle. Never in pass two, where every symbol is
            // in the map and anything else is an error.
            None if self.lenient => self.syms.guess.get(&key).copied(),
            None => None,
        }
    }
    fn here(&self) -> u16 {
        self.pc
    }
    fn lenient(&self) -> bool {
        self.lenient
    }
}

/// Directives that take no label and produce no bytes.
const IGNORED: &[&str] = &["TITLE", "PAGE", "SUBTTL", "PSECT", "NAME", "LIST", "NOLIST"];

/// Whether the first word on a line, `word`, is a label: written before a `:`, or at the left
/// margin and neither a directive nor a mnemonic. `TITLE`, `NAME`, `LIST` and the rest of
/// [`IGNORED`] take no label, but at the margin ahead of an instruction or a directive,
/// `next`, they are one: `NAME EQU 1` defines NAME. The assembler and the highlighter both
/// ask this, so they cannot disagree.
pub(crate) fn is_label(
    word: &str,
    at_margin: bool,
    colon_follows: bool,
    next: Option<&str>,
) -> bool {
    if colon_follows {
        return true;
    }
    if !at_margin {
        return false;
    }
    let ignored = IGNORED.contains(&word.trim_start_matches('.').to_ascii_uppercase().as_str());
    let code_follows = next.is_some_and(|n| is_mnemonic(n) || is_directive(n));
    let known = (is_directive(word) && !(ignored && code_follows)) || is_mnemonic(word);
    !known
}

pub(crate) fn is_directive(name: &str) -> bool {
    let u = name.trim_start_matches('.').to_ascii_uppercase();
    matches!(
        u.as_str(),
        "ORG"
            | "EQU"
            | "DB"
            | "DEFB"
            | "DM"
            | "DEFM"
            | "DW"
            | "DEFW"
            | "DS"
            | "DEFS"
            | "END"
            | "ALIGN"
            | "INCLUDE"
    ) || IGNORED.contains(&u.as_str())
}

/// Assemble a source file.
pub fn assemble(src: &str, mut opts: Options) -> Result<Assembly, Vec<Diagnostic>> {
    let mut lines = Vec::new();
    let mut errors = Vec::new();
    let mut spliced = Spliced::default();
    flatten(
        src,
        &mut opts,
        &mut lines,
        &mut errors,
        &mut spliced,
        0,
        None,
    );
    if !errors.is_empty() {
        return Err(errors);
    }

    // Pass 1: place every label. Lengths are known from the syntax alone, but values are not:
    // a symbol read before it is defined reads as zero the first time round, so an `EQU`
    // built on a later label (`BUFEND EQU BUF+256` above `BUF:`) came out wrong, and pass
    // two encoded every use above the definition with the wrong value, silently. So the
    // lenient pass runs again, reading each forward symbol as the last run left it, until no
    // value moves. A chain of n forward steps takes n + 1 runs; a definition that never
    // settles is caught in pass two.
    const MOST_RUNS: usize = 8;
    let mut guess = BTreeMap::new();
    let mut runs = 1;
    let (pass1, mut syms) = loop {
        let mut syms = Symbols {
            map: BTreeMap::new(),
            scope: String::new(),
            guess: core::mem::take(&mut guess),
        };
        let mut pass = Pass::new(opts.origin, true);
        for l in &lines {
            if let Err(e) = pass.line(l, &mut syms) {
                errors.push(diag(l, Severity::Error, e));
            }
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        let values: BTreeMap<String, i64> =
            syms.map.iter().map(|(k, s)| (k.clone(), s.value)).collect();
        if values == syms.guess || runs == MOST_RUNS {
            break (pass, syms);
        }
        guess = values;
        runs += 1;
    };

    // Reference counts are for the report, and both passes walk every expression, so
    // start the count from the pass that produces the output.
    for s in syms.map.values_mut() {
        s.refs = 0;
    }
    // And pass two starts at the top of the file, before any global label, as each lenient
    // pass did. Left as pass one ended, a `.LOCAL` above the first global read as one under
    // the last global in the file.
    syms.scope = String::new();

    // Pass 2: encode, now that every symbol is known.
    let mut pass2 = Pass::new(opts.origin, false);
    for l in &lines {
        let before = pass2.pc;
        match pass2.line(l, &mut syms) {
            Ok(()) => {
                if pass2.pc != before && pass1.line_pc.get(&l.index) == Some(&before) {
                    // consistent
                } else if let Some(&expected) = pass1.line_pc.get(&l.index) {
                    if expected != before {
                        errors.push(diag(
                            l,
                            Severity::Error,
                            format!(
                                "phase error: this line was at {} in the first pass and {} \
                                 in the second",
                                hex16(u32::from(expected)),
                                hex16(u32::from(before))
                            ),
                        ));
                    }
                }
            }
            Err(e) => errors.push(diag(l, Severity::Error, e)),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    let mut symbols: Vec<Symbol> = syms.map.into_values().collect();
    symbols.sort_by(|a, b| a.name.cmp(&b.name));

    // The first thing the warning channel has ever carried.
    //
    // `Assembly::warnings` has existed since the crate was written, `Severity::Warning`
    // has a `Display` arm, and the CLI loops over the vector and prints each one — but
    // nothing ever pushed to it, so the variant was never constructed, the arm was
    // unreachable, and the loop iterated an always-empty vector while the README
    // documented the field.
    //
    // Overlapping segments earn it. A second `ORG` that lands inside a range already
    // emitted means the later bytes cover the earlier ones, silently — the assembler
    // held both ranges and said nothing. It is a warning rather than an error because
    // deliberately patching over a region is a real technique and the source is not
    // wrong, only surprising. `out::raw` separately refuses to *write* one, because a
    // flat binary is a single span and has nowhere to put the second copy — but `.cmd`
    // carries both happily, so that refusal is one format's limit rather than a fact
    // about the image, and the warning is what covers the rest.
    let mut warnings = pass2.warnings;
    // Sorted by address, carrying the line that wrote each segment's first byte, so the
    // warning points at the bytes themselves rather than at a bare address or the `ORG`
    // above them. Looking the line up by address found the first line anywhere at it,
    // which could be another segment's.
    let mut spans: Vec<(u16, u32, Option<usize>)> = pass2
        .segments
        .iter()
        .zip(&pass2.segment_lines)
        .filter(|(s, _)| !s.bytes.is_empty())
        .map(|(s, &at)| (s.org, s.org as u32 + s.bytes.len() as u32, Some(at)))
        .collect();
    spans.sort_unstable();
    // Each span is checked against the furthest reach of everything before it, not only the
    // span sorted next to it: two short blocks inside one long one are both overlaps.
    let mut reach: Option<(u16, u32, Option<usize>)> = None;
    for later in spans {
        let Some(earlier) = reach else {
            reach = Some(later);
            continue;
        };
        if later.1 > earlier.1 {
            reach = Some(later);
        }
        if (later.0 as u32) < earlier.1 {
            let message = format!(
                "these bytes start at {}, inside the {}-{} written earlier; \
                 where the two overlap these cover those",
                hex16(u32::from(later.0)),
                hex16(u32::from(earlier.0)),
                hex16(earlier.1 - 1)
            );
            warnings.push(match later.2.map(|i| &lines[i]) {
                Some(l) => diag(l, Severity::Warning, message),
                None => Diagnostic {
                    line: 0,
                    // An overlap that could not be attributed to any line has no line to
                    // point into either.
                    col: None,
                    len: 0,
                    severity: Severity::Warning,
                    message,
                    source: String::new(),
                    file: None,
                },
            });
        }
    }

    Ok(Assembly {
        image: Image {
            segments: pass2.segments,
            entry: pass2.entry,
        },
        symbols,
        listing: pass2.listing,
        warnings,
        line_addr: pass2.line_addr,
    })
}

impl core::error::Error for Diagnostic {}

fn diag(l: &SrcLine, severity: Severity, error: impl Into<AsmError>) -> Diagnostic {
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
fn spelt(tok: &Tok, want: &str) -> Option<usize> {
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

/// Lex every line, expanding `INCLUDE` as it goes.
/// Splice every `INCLUDE` into one stream of lines, each keeping its own file and its line
/// number within it. `file` is the `INCLUDE` name of `src`, or `None` for the source.
///
/// The number used to be the position in the spliced stream, so every line after an
/// `INCLUDE` was reported, and mapped in `line_addr`, as a line further down than it is.
fn flatten(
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

struct Pass {
    pc: u16,
    started: bool,
    lenient: bool,
    segments: Vec<Segment>,
    entry: Option<u16>,
    listing: String,
    warnings: Vec<Diagnostic>,
    line_pc: BTreeMap<usize, u16>,
    line_addr: Vec<LineAddr>,
    done: bool,
    /// The segment being emitted has run past FFFF. It stops growing there.
    wrapped: bool,
    /// The line being assembled, as its index into the spliced lines.
    current: usize,
    /// For each segment, the line that wrote its first byte.
    segment_lines: Vec<usize>,
}

impl Pass {
    fn new(origin: u16, lenient: bool) -> Pass {
        Pass {
            pc: origin,

            started: false,
            lenient,
            segments: Vec::new(),
            entry: None,
            listing: String::new(),
            warnings: Vec::new(),
            line_pc: BTreeMap::new(),
            line_addr: Vec::new(),
            done: false,
            wrapped: false,
            current: 0,
            segment_lines: Vec::new(),
        }
    }

    fn emit(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if !self.started {
            self.segments.push(Segment {
                org: self.pc,
                bytes: Vec::new(),
            });
            self.segment_lines.push(self.current);
            self.started = true;
        }
        let seg = self.segments.last_mut().unwrap();
        // A segment holds the address space at most once. Past that it would land on itself,
        // and left to grow it took a further 64K a `DS` line, on both passes.
        let room = 0x10000 - seg.bytes.len();
        if bytes.len() > room {
            self.wrapped = true;
        }
        seg.bytes.extend_from_slice(&bytes[..bytes.len().min(room)]);
        self.pc = self.pc.wrapping_add(bytes.len() as u16);
    }

    fn set_org(&mut self, addr: u16) {
        self.pc = addr;
        self.started = false;
        self.wrapped = false;
    }

    /// Assemble one line, and refuse it if it ran the segment past FFFF: said once, on the
    /// line that did it.
    fn line(&mut self, l: &SrcLine, syms: &mut Symbols) -> Result<(), AsmError> {
        let was = self.wrapped;
        self.current = l.index;
        self.line_body(l, syms)?;
        if self.wrapped && !was {
            return Err(AsmError::from(
                "this runs past FFFF and would wrap round to 0000; start the rest with its own ORG",
            ));
        }
        Ok(())
    }

    fn line_body(&mut self, l: &SrcLine, syms: &mut Symbols) -> Result<(), AsmError> {
        if self.done || l.toks.is_empty() {
            self.record(l, &[]);
            return Ok(());
        }
        self.line_pc.insert(l.index, self.pc);

        let mut p = Parser::new(&l.toks);
        let mut label: Option<String> = None;

        // A label is an identifier in column zero, or any identifier followed by `:`.
        if let Some(Tok::Ident(name)) = p.peek().cloned() {
            let col0 = l.toks[0].col == 0;
            let colon = matches!(l.toks.get(1).map(|s| &s.tok), Some(Tok::Punct(':')));
            let next = match l.toks.get(1).map(|s| &s.tok) {
                Some(Tok::Ident(n)) => Some(n.as_str()),
                _ => None,
            };
            if is_label(&name, col0, colon, next) {
                p.pos += 1;
                if colon {
                    p.pos += 1;
                }
                label = Some(name);
            }
        }

        // `LABEL EQU value` defines a constant rather than an address.
        let is_equ = matches!(p.peek(), Some(Tok::Ident(s))
            if s.trim_start_matches('.').eq_ignore_ascii_case("EQU"));

        if let Some(name) = &label {
            if !name.starts_with('.') && !name.starts_with('@') {
                syms.scope = name.clone();
            }
            if !is_equ {
                self.define(syms, name, self.pc as i64, true)?;
            }
        }

        if p.at_end() {
            self.record(l, &[]);
            return Ok(());
        }

        let Some(Tok::Ident(word)) = p.peek().cloned() else {
            return Err(match p.peek() {
                Some(t) => about_token(t, format!("expected an instruction, found {t}")),
                None => "expected an instruction".into(),
            });
        };
        p.pos += 1;

        if is_directive(&word) {
            let bytes = self.directive(&word, &mut p, syms, label.as_deref(), l)?;
            // The instruction path has always checked this; the directive path did
            // not, so `DB 1 2 3` assembled as `DB 1` and dropped the rest, and
            // `ORG 100h JUNK` was accepted — shifting every address after it.
            if !p.at_end() {
                return Err("trailing text after the operands".into());
            }
            self.record(l, &bytes);
            return Ok(());
        }

        let start = self.pc;
        let branch = matches!(
            word.to_ascii_uppercase().as_str(),
            "JP" | "JR" | "CALL" | "RET"
        );
        let (a, b, c) = self.operands(&mut p, syms, branch)?;
        if !p.at_end() {
            return Err("trailing text after the operands".into());
        }
        let enc = inst::encode(&word, &a, &b, &c, start, !self.lenient)?;
        self.emit(&enc.bytes);
        self.record(l, &enc.bytes);
        Ok(())
    }

    fn define(
        &mut self,
        syms: &mut Symbols,
        name: &str,
        value: i64,
        is_address: bool,
    ) -> Result<(), AsmError> {
        let key = syms.qualify(name);
        match syms.map.get_mut(&key) {
            Some(existing) if self.lenient => {
                return Err(AsmError::about(
                    name,
                    format!(
                        "{name} is defined twice (first as {})",
                        hex_or_decimal(existing.value)
                    ),
                ));
            }
            // Pass two: a value that differs from the one pass one settled on, for a symbol
            // already used above this line, means those uses were encoded with the wrong one.
            // The first pass runs until no value moves, so this is a definition that never
            // settles, such as two `EQU`s defined in terms of each other.
            Some(existing) if existing.value != value && existing.refs > 0 => {
                return Err(AsmError::about(
                    name,
                    format!(
                        "{name} changed value between passes ({}, then {}); \
                         it is defined in terms of something that depends on it",
                        hex_or_decimal(existing.value),
                        hex_or_decimal(value)
                    ),
                ));
            }
            Some(existing) => {
                existing.value = value;
            }
            None => {
                syms.map.insert(
                    key.clone(),
                    Symbol {
                        name: key,
                        value,
                        refs: 0,
                        is_address,
                    },
                );
            }
        }
        Ok(())
    }

    fn directive(
        &mut self,
        word: &str,
        p: &mut Parser,
        syms: &mut Symbols,
        label: Option<&str>,
        l: &SrcLine,
    ) -> Result<Vec<u8>, AsmError> {
        let u = word.trim_start_matches('.').to_ascii_uppercase();
        if IGNORED.contains(&u.as_str()) {
            // These take a listing-control operand we do not interpret — a title
            // string, a page width, a section name. Consume it, or the trailing-text
            // check the caller now makes would reject every one of them.
            p.pos = p.slice().len();
            return Ok(Vec::new());
        }
        let pc = self.pc;
        let lenient = self.lenient;
        let mut ctx = EvalCtx { syms, pc, lenient };

        match u.as_str() {
            "ORG" => {
                let v = p.expr(&mut ctx)?;
                self.set_org(inst::imm16(v)?);
                Ok(Vec::new())
            }
            "EQU" => {
                let name = label.ok_or("EQU needs a label")?.to_string();
                let v = p.expr(&mut ctx)?;
                self.define(syms, &name, v.0, false)?;
                Ok(Vec::new())
            }
            "DB" | "DEFB" | "DM" | "DEFM" => {
                let mut bytes = Vec::new();
                loop {
                    if let Some(Tok::Str(s)) = p.peek().cloned() {
                        // A string literal is characters, however long — `DB 'AB'` is
                        // two bytes. It only becomes a number when an operator
                        // follows, so `DB 'A'+1` still works.
                        let operand_ends = matches!(
                            p.slice().get(p.pos + 1).map(|t| &t.tok),
                            None | Some(Tok::Punct(','))
                        );
                        if operand_ends {
                            p.pos += 1;
                            bytes.extend_from_slice(&s);
                        } else {
                            bytes.push(inst::imm8(p.expr(&mut ctx)?)?);
                        }
                    } else {
                        bytes.push(inst::imm8(p.expr(&mut ctx)?)?);
                    }
                    if !p.eat_punct(',') {
                        break;
                    }
                }
                self.emit(&bytes);
                Ok(bytes)
            }
            "DW" | "DEFW" => {
                let mut bytes = Vec::new();
                loop {
                    let v = p.expr(&mut ctx)?;
                    bytes.extend_from_slice(&inst::imm16(v)?.to_le_bytes());
                    if !p.eat_punct(',') {
                        break;
                    }
                }
                self.emit(&bytes);
                Ok(bytes)
            }
            "DS" | "DEFS" => {
                let n = p.expr(&mut ctx)?.0;
                // FFFF at most: a line's byte count is 16 bits, and a 10000h block took the
                // whole address space while leaving the address where it was.
                if !(0..=0xFFFF).contains(&n) {
                    return Err(format!("DS size must be 0 to 65535; got {n}").into());
                }
                let fill = if p.eat_punct(',') {
                    inst::imm8(p.expr(&mut ctx)?)?
                } else {
                    0
                };
                let bytes = alloc::vec![fill; n as usize];
                self.emit(&bytes);
                Ok(bytes)
            }
            "ALIGN" => {
                // Range-check before narrowing, the way DS does above. `.max(1)` on the
                // i64 does not survive `as u16`: any multiple of 65536 lands on 0, and
                // the remainder below then divides by zero.
                let n = p.expr(&mut ctx)?.0;
                // A lenient pass reads a forward symbol as a placeholder zero; the pass
                // that encodes has the real alignment, and checks it.
                let n = if n == 0 && self.lenient { 1 } else { n };
                if !(1..=0xFFFF).contains(&n) {
                    return Err(format!("ALIGN must be 1 to 65535; got {n}").into());
                }
                let n = n as u16;
                let pad = (n - (self.pc % n)) % n;
                let bytes = alloc::vec![0u8; pad as usize];
                self.emit(&bytes);
                Ok(bytes)
            }
            "END" => {
                if !p.at_end() {
                    let v = p.expr(&mut ctx)?;
                    self.entry = Some(inst::imm16(v)?);
                }
                self.done = true;
                let _ = l;
                Ok(Vec::new())
            }
            // A quoted name is spliced in before any line reaches here, so this is one
            // without quotes, which would otherwise read as an unknown directive.
            "INCLUDE" => Err(AsmError::about(
                "INCLUDE",
                "INCLUDE needs a quoted file name, e.g. INCLUDE \"lib.asm\"",
            )),
            other => Err(AsmError::about(other, format!("unknown directive {other}"))),
        }
    }

    /// Parse up to three comma-separated operands. The third exists only for the
    /// undocumented indexed `CB` forms, `SET 3,(IY-1),C`.
    ///
    /// `branch` marks the four instructions whose first operand may be a condition
    /// code, which is the only way to tell the `C` in `JR C,nn` (carry) from the `C`
    /// in `LD A,C` (register).
    fn operands(
        &mut self,
        p: &mut Parser,
        syms: &mut Symbols,
        branch: bool,
    ) -> Result<(Op, Op, Op), AsmError> {
        let a = self.operand(p, syms, branch)?;
        let mut b = Op::None;
        let mut c = Op::None;
        if p.eat_punct(',') {
            b = self.operand(p, syms, false)?;
            if p.eat_punct(',') {
                c = self.operand(p, syms, false)?;
            }
        }
        Ok((a, b, c))
    }

    fn operand(
        &mut self,
        p: &mut Parser,
        syms: &mut Symbols,
        prefer_cond: bool,
    ) -> Result<Op, AsmError> {
        if p.at_end() {
            return Ok(Op::None);
        }
        // A parenthesised operand is a memory or port reference only when the whole
        // operand is bracketed. `LD BC,(1+2)*3` is arithmetic, and that is the one
        // genuine ambiguity every Z80 assembler has.
        if p.peek() == Some(&Tok::Punct('(')) && self.bracketed_operand(p) {
            p.pos += 1;
            let inner = self.paren_body(p, syms)?;
            if !p.eat_punct(')') {
                return Err("expected a closing parenthesis".into());
            }
            return Ok(inner);
        }

        if let Some(Tok::Ident(name)) = p.peek().cloned() {
            // On a branch, a bare condition name wins over the register of the same
            // spelling: `JR C,nn` tests carry, it does not name register C.
            if prefer_cond {
                if let Some(c) = inst::cond(&name) {
                    let next = p.toks_at(p.pos + 1);
                    if matches!(next, Some(Tok::Punct(','))) || p.slice().len() == p.pos + 1 {
                        p.pos += 1;
                        return Ok(Op::Cond(c));
                    }
                }
            }
            if let Some(r) = inst::reg8(&name) {
                p.pos += 1;
                return Ok(r);
            }
            if let Some(r) = inst::reg16(&name) {
                p.pos += 1;
                return Ok(Op::R16(r));
            }
            if name.eq_ignore_ascii_case("I") {
                p.pos += 1;
                return Ok(Op::I);
            }
            if name.eq_ignore_ascii_case("R") {
                p.pos += 1;
                return Ok(Op::R);
            }
            // A condition code, but only when it is the whole operand: `C` is also
            // a register and `NC` could in principle be a label.
            if let Some(c) = inst::cond(&name) {
                let next = p.toks_at(p.pos + 1);
                if matches!(next, None | Some(Tok::Punct(','))) {
                    p.pos += 1;
                    return Ok(Op::Cond(c));
                }
            }
        }

        let pc = self.pc;
        let lenient = self.lenient;
        let mut ctx = EvalCtx { syms, pc, lenient };
        Ok(Op::Imm(p.expr(&mut ctx)?))
    }

    /// Contents of a bracketed operand: a register, an indexed reference, or an
    /// address.
    fn paren_body(&mut self, p: &mut Parser, syms: &mut Symbols) -> Result<Op, AsmError> {
        if let Some(Tok::Ident(name)) = p.peek().cloned() {
            let after = p.toks_at(p.pos + 1);
            let ends = matches!(after, Some(Tok::Punct(')')));
            if let Some(r) = inst::reg16(&name) {
                if ends {
                    p.pos += 1;
                    return Ok(Op::MemR16(r));
                }
                // (IX+d) / (IX-d)
                if matches!(r, Reg16::Ix | Reg16::Iy) {
                    p.pos += 1;
                    let prefix = if r == Reg16::Ix { 0xDD } else { 0xFD };
                    let pc = self.pc;
                    let lenient = self.lenient;
                    let mut ctx = EvalCtx { syms, pc, lenient };
                    let d = p.expr(&mut ctx)?;
                    return Ok(Op::MemIdx(prefix, d));
                }
            }
            if name.eq_ignore_ascii_case("C") && ends {
                p.pos += 1;
                return Ok(Op::PortC);
            }
        }
        let pc = self.pc;
        let lenient = self.lenient;
        let mut ctx = EvalCtx { syms, pc, lenient };
        let v = p.expr(&mut ctx)?;
        Ok(Op::Mem(v))
    }

    /// True when the `(` at the cursor closes at the end of this operand, which is
    /// what distinguishes `(nn)` from `(1+2)*3`.
    fn bracketed_operand(&self, p: &Parser) -> bool {
        let mut depth = 0i32;
        let mut i = p.pos;
        while let Some(tok) = p.toks_at(i) {
            match tok {
                Tok::Punct('(') => depth += 1,
                Tok::Punct(')') => {
                    depth -= 1;
                    if depth == 0 {
                        // The operand ends here only if a comma or the line follows.
                        return matches!(p.toks_at(i + 1), None | Some(Tok::Punct(',')));
                    }
                }
                _ => {}
            }
            i += 1;
        }
        false
    }

    fn record(&mut self, l: &SrcLine, bytes: &[u8]) {
        if self.lenient {
            return;
        }
        let addr = self.line_pc.get(&l.index).copied().unwrap_or(self.pc);
        // The same address and the same count the listing is about to print, kept as
        // numbers rather than only as text. `record` is the one choke point every emitting
        // line passes through, and it runs on the second pass only — `lenient` returned
        // above — so this is pass 2's answer, in source order, with no duplicates.
        if !bytes.is_empty() && l.file.is_none() {
            self.line_addr.push(LineAddr {
                line: l.number,
                pc: addr,
                // A `DB` line's string has no length limit; a count past 16 bits is pinned
                // rather than wrapped to a length the map documents as never 0.
                len: u16::try_from(bytes.len()).unwrap_or(u16::MAX),
            });
        }
        let mut hex = String::new();
        for (i, b) in bytes.iter().take(4).enumerate() {
            if i > 0 {
                hex.push(' ');
            }
            hex.push_str(&format!("{b:02X}"));
        }
        if bytes.is_empty() {
            self.listing
                .push_str(&format!("{:<18}{}\n", "", l.text.trim_end()));
        } else {
            self.listing
                .push_str(&format!("{addr:04X}  {hex:<12}{}\n", l.text.trim_end()));
            for chunk in bytes.chunks(4).skip(1) {
                let mut more = String::new();
                for (i, b) in chunk.iter().enumerate() {
                    if i > 0 {
                        more.push(' ');
                    }
                    more.push_str(&format!("{b:02X}"));
                }
                self.listing.push_str(&format!("      {more}\n"));
            }
        }
    }
}

impl Parser<'_> {
    fn toks_at(&self, i: usize) -> Option<&Tok> {
        self.slice().get(i).map(|s| &s.tok)
    }
}

/// Every mnemonic this assembler knows, for telling labels from instructions.
fn is_mnemonic(name: &str) -> bool {
    const NAMES: &[&str] = &[
        "LD", "PUSH", "POP", "EX", "EXX", "ADD", "ADC", "SUB", "SBC", "AND", "XOR", "OR", "CP",
        "INC", "DEC", "DAA", "CPL", "NEG", "CCF", "SCF", "NOP", "HALT", "DI", "EI", "IM", "RLCA",
        "RLA", "RRCA", "RRA", "RLC", "RL", "RRC", "RR", "SLA", "SRA", "SLL", "SRL", "RLD", "RRD",
        "BIT", "SET", "RES", "JP", "JR", "DJNZ", "CALL", "RET", "RETI", "RETN", "RST", "IN", "OUT",
        "LDI", "LDIR", "LDD", "LDDR", "CPI", "CPIR", "CPD", "CPDR", "INI", "INIR", "IND", "INDR",
        "OUTI", "OTIR", "OUTD", "OTDR",
    ];
    let u = name.to_ascii_uppercase();
    NAMES.contains(&u.as_str())
}

#[cfg(test)]
mod tests {

    use super::*;
    use alloc::vec;

    fn asm(src: &str) -> Vec<u8> {
        let a = assemble(src, Options::default()).unwrap_or_else(|e| panic!("{}", e[0]));
        a.image
            .segments
            .first()
            .map(|s| s.bytes.clone())
            .unwrap_or_default()
    }

    fn err(src: &str) -> String {
        format!("{}", assemble(src, Options::default()).unwrap_err()[0])
    }

    /// Every diagnostic, for the tests that care where one points rather than what it says.
    fn diags(src: &str) -> Vec<Diagnostic> {
        assemble(src, Options::default()).unwrap_err()
    }

    /// What a diagnostic underlines, read back out of the line it came from.
    ///
    /// Asserting on the *text* rather than on a number is the point: a hand-counted column
    /// is a second thing to get wrong, and a test that says `Some(6)` does not say why.
    fn underlined(d: &Diagnostic) -> &str {
        let col = d.col.expect("this diagnostic should have found a column");
        let end = if d.len == 0 {
            d.source.len()
        } else {
            col + d.len
        };
        &d.source[col..end]
    }

    /// The lexer has always known the column. Until now the assembler threw it away.
    #[test]
    fn a_lex_error_reports_the_column_it_found_the_problem_at() {
        let d = &diags("\tDEFM \"abc\n")[0];
        assert!(
            d.message.contains("unterminated"),
            "wrong error for this test: {}",
            d.message
        );
        assert_eq!(
            underlined(d),
            "\"abc",
            "an unterminated string should point at the quote that opened it"
        );
    }

    /// The column for everything the two passes find, from the token each error names.
    ///
    /// These are the errors people actually make. They travel as an `AsmError` through
    /// `Pass::line`, `expr::Parser` and `inst`'s public `EncResult`, each naming the token it
    /// is about where it is made.
    #[test]
    fn each_error_puts_its_caret_on_the_token_it_names() {
        // A symbol that never resolves: the commonest error there is.
        let d = &diags("\tLD A,FOO\n")[0];
        assert!(d.message.contains("is not defined"), "{}", d.message);
        assert_eq!(underlined(d), "FOO");

        // A mnemonic that does not exist. It reaches the message upper-cased by
        // `inst::encode`, while the source here is lower-case — hence the case-insensitive
        // compare.
        let d = &diags("\tldx a\n")[0];
        assert!(d.message.contains("unknown instruction"), "{}", d.message);
        assert_eq!(underlined(d), "ldx");

        // Punctuation that cannot start an expression.
        let d = &diags("\tLD A,)\n")[0];
        assert!(d.message.contains("cannot start"), "{}", d.message);
        assert_eq!(underlined(d), ")");

        // A label defined twice, which the wording never let a caret find: it names the
        // label bare, without the backticks a token's own display adds.
        let d = &diags("HERE:\tNOP\nHERE:\tNOP\n")[0];
        assert!(d.message.contains("defined twice"), "{}", d.message);
        assert_eq!(underlined(d), "HERE");
    }

    /// The caret is the error's own, not something read out of its words: a message can be
    /// reworded however anyone likes and keep its caret. That is what the assembler's
    /// messages could not do while the caret came from matching their wording.
    #[test]
    fn a_caret_does_not_depend_on_the_wording() {
        let l = SrcLine {
            index: 0,
            number: 1,
            file: None,
            text: "\tLD A,FOO".into(),
            toks: lex::line("\tLD A,FOO").unwrap(),
        };
        let d = diag(
            &l,
            Severity::Error,
            AsmError::about("foo", "no such thing, sorry"),
        );
        assert_eq!(underlined(&d), "FOO");
        let d = diag(&l, Severity::Error, "`FOO` is not defined");
        assert_eq!(d.col, None, "a message that names no subject gets no caret");
    }

    /// A message this cannot place reports nothing, and a name it could place twice reports
    /// nothing either.
    ///
    /// **This is the property that makes a caret safe to ship.** A caret on the wrong
    /// token is worse than no caret: the editor scrolls somewhere, underlines a line that is
    /// fine, and is believed. So the rule is exactly one match or none — never a guess, and
    /// never a confident `0`.
    #[test]
    fn a_message_it_cannot_place_reports_no_column() {
        // Named twice on one line, with no reason to prefer either.
        let d = &diags("\tLD HL,FOO+FOO\n")[0];
        assert!(d.message.contains("is not defined"), "{}", d.message);
        assert_eq!(
            d.col, None,
            "two candidates is two plausible carets: {}",
            d.message
        );
        assert_eq!(d.len, 0, "no column means no extent either");

        // An error that names no token at all.
        assert_eq!(AsmError::from("expected an instruction").subject, None);
        // And a number, whose source spelling lexing threw away.
        assert_eq!(spelt(&Tok::Num(64), "64"), None);
    }

    /// `line_addr` and the listing are the same fact, so they are checked against each
    /// other rather than against a hand-written table.
    ///
    /// The listing has carried these addresses all along, as text down its left margin. The
    /// only way to reach them was to parse it back, which would be a second description of
    /// the same fact and free to drift from the first. This asserts they cannot.
    #[test]
    fn line_addr_matches_the_listing() {
        let src = "\tORG 7D00h\nSTART:\tLD A,5\n\tCALL SUB\n\tORG 8000h\nSUB:\tRET\n\tEND START\n";
        let a = assemble(src, Options::default()).expect("this assembles");

        // Source order, one entry per line at most.
        assert!(
            a.line_addr.windows(2).all(|w| w[0].line < w[1].line),
            "{:?}",
            a.line_addr
        );

        // Every emitted byte is accounted for by exactly one line, and nothing else is.
        let listed: usize = a.line_addr.iter().map(|l| l.len as usize).sum();
        let emitted: usize = a.image.segments.iter().map(|s| s.bytes.len()).sum();
        assert_eq!(listed, emitted, "{:?}", a.line_addr);

        // Both origins show up, so this is a map and not one flat run.
        assert!(
            a.line_addr.iter().any(|l| l.pc == 0x7D00),
            "{:?}",
            a.line_addr
        );
        assert!(
            a.line_addr.iter().any(|l| l.pc == 0x8000),
            "{:?}",
            a.line_addr
        );

        // An `ORG`, an `END` and a label on its own emit nothing, so they are absent —
        // there is no address to show for a line that put nothing in memory.
        let lines: Vec<usize> = a.line_addr.iter().map(|l| l.line).collect();
        assert_eq!(lines, vec![2, 3, 5], "{:?}", a.line_addr);

        // And the listing's left margin agrees, line by line.
        for la in &a.line_addr {
            let text = src
                .lines()
                .nth(la.line - 1)
                .expect("the line exists")
                .trim_end();
            let row = a
                .listing
                .lines()
                .find(|r| r.ends_with(text))
                .unwrap_or_else(|| panic!("no listing row for line {}", la.line));
            assert!(
                row.starts_with(&format!("{:04X}", la.pc)),
                "listing says {row:?} but line_addr says {la:?}"
            );
        }
    }

    /// An INCLUDE that cannot be resolved points at the filename, not at the whole line.
    #[test]
    fn an_include_error_points_at_the_filename() {
        let src = "\tINCLUDE \"nowhere.asm\"\n";
        let d = &diags(src)[0];
        assert!(d.message.contains("cannot resolve"), "{}", d.message);
        assert_eq!(underlined(d), "\"nowhere.asm\"");
    }

    /// A column is shown to a person counting from one, because nobody says "column 0".
    #[test]
    fn the_message_names_the_column_when_it_has_one() {
        // `\tLD A,FOO` puts FOO at byte 6, which is column 7 to a person.
        assert!(
            err("\tLD A,FOO\n").starts_with("line 1, column 7: error:"),
            "{}",
            err("\tLD A,FOO\n")
        );
        // And a diagnostic with no column still reads as it always did.
        assert!(
            err("\tLD HL,FOO+FOO\n").starts_with("line 1: error:"),
            "{}",
            err("\tLD HL,FOO+FOO\n")
        );
    }

    /// The first thing the warning channel ever carried. Before this the vector was
    /// always empty, so `Severity::Warning` was never constructed, its `Display` arm was
    /// unreachable, and the CLI's `for w in &asm.warnings` loop could not run.
    #[test]
    fn overlapping_segments_are_warned_about() {
        let src = "\tORG 5000h\n\tDEFB 1,2,3,4\n\tORG 5002h\n\tDEFB 9\n";
        let a = assemble(src, Options::default()).expect("an overlap still assembles");
        assert_eq!(a.warnings.len(), 1, "{:?}", a.warnings);
        assert_eq!(a.warnings[0].severity, Severity::Warning);
        assert!(
            a.warnings[0].message.contains("0x5002")
                && a.warnings[0].message.contains("0x5000-0x5003"),
            "{}",
            a.warnings[0].message
        );
        assert_eq!(
            a.warnings[0].line, 4,
            "the warning points at the line that emits the covering bytes, not at line 0"
        );

        // Adjacent is not overlapping: 5000-5001 then 5002 share no byte.
        let touching = "\tORG 5000h\n\tDEFB 1,2\n\tORG 5002h\n\tDEFB 9\n";
        assert!(assemble(touching, Options::default())
            .unwrap()
            .warnings
            .is_empty());

        // Nor is a gap between them.
        let apart = "\tORG 5000h\n\tDEFB 1,2\n\tORG 6000h\n\tDEFB 9\n";
        assert!(assemble(apart, Options::default())
            .unwrap()
            .warnings
            .is_empty());
    }

    /// An overlap is found against everything written before it, not only the span sorted
    /// next to it, and is blamed on the line that wrote its first byte. Two short blocks
    /// inside one long one gave one warning; and the line blamed was the first anywhere at
    /// that address, which can be another segment's.
    #[test]
    fn every_overlap_is_found_and_blamed_on_its_own_line() {
        let src = " ORG 5000h\n DS 100h\n ORG 5010h\n DB 1\n ORG 5020h\n DB 2\n";
        let a = assemble(src, Options::default()).unwrap();
        let lines: Vec<usize> = a.warnings.iter().map(|w| w.line).collect();
        assert_eq!(lines, [4, 6], "{:?}", a.warnings);

        let again = " ORG 5000h\nHERE: NOP\n ORG 5000h\n DB 1\n";
        let a = assemble(again, Options::default()).unwrap();
        let lines: Vec<usize> = a.warnings.iter().map(|w| w.line).collect();
        assert_eq!(lines, [4], "{:?}", a.warnings);
    }

    /// A relative branch reaches across FFFF to 0000, as the program counter does. It was
    /// measured without the wrap and refused as 65,000 bytes away.
    #[test]
    fn a_relative_branch_reaches_across_the_top_of_memory() {
        assert_eq!(asm(" ORG 0FFF0h\n JR 0005h\n"), vec![0x18, 0x13]);
        assert_eq!(asm(" ORG 0002h\n DJNZ 0FFF0h\n"), vec![0x10, 0xEC]);
        assert!(err(" ORG 1000h\n JR 9000h\n").contains("outside"));
    }

    /// A label written on an `INCLUDE` line names where the included code starts. It was
    /// dropped with the rest of the line.
    #[test]
    fn a_label_on_an_include_line_is_defined() {
        let opts = Options {
            origin: 0x7000,
            include: Some(alloc::boxed::Box::new(|_: &str| Ok(" NOP\n".to_string()))),
        };
        let a = assemble(" NOP\nLIB: INCLUDE \"lib.asm\"\n JP LIB\n", opts).unwrap();
        assert_eq!(
            a.image.segments[0].bytes,
            vec![0x00, 0x00, 0xC3, 0x01, 0x70]
        );
    }

    /// `TITLE`, `NAME`, `LIST` and the like are directives, but in column zero ahead of an
    /// instruction they are a label, as any other word there is. They swallowed the line.
    #[test]
    fn a_directive_word_in_column_zero_ahead_of_an_instruction_is_a_label() {
        let a = assemble("LIST NOP\n JP LIST\n", Options::default()).unwrap();
        assert_eq!(a.image.segments[0].bytes, vec![0x00, 0xC3, 0x00, 0x7D]);
        // Ahead of a directive too: `NAME EQU 5` defines NAME.
        assert_eq!(asm("NAME EQU 5\n DB NAME\n"), vec![5]);
        // As directives they are still ignored.
        assert!(assemble("TITLE 'demo'\nNAME DEMO\n NOP\n", Options::default()).is_ok());
    }

    /// `(IX)` and `(IY)` with no displacement mean `+0`, as zmac and pasmo read them, except
    /// in `JP (IX)`, whose form is the bare register. `LD A,(IX)` was refused.
    #[test]
    fn an_index_register_without_a_displacement_means_plus_zero() {
        assert_eq!(asm(" LD A,(IX)\n"), vec![0xDD, 0x7E, 0x00]);
        assert_eq!(asm(" INC (IY)\n"), vec![0xFD, 0x34, 0x00]);
        assert_eq!(asm(" JP (IX)\n"), vec![0xDD, 0xE9]);
        assert_eq!(asm(" EX (SP),IY\n"), vec![0xFD, 0xE3]);
    }

    /// `&` is AND unless it opens a BASIC-style number, `&H`, `&B` or `&O` with a digit of
    /// that radix after the letter. Any other `&` was a lex error, though `|` and `^` worked.
    #[test]
    fn an_ampersand_is_and_unless_it_opens_a_number() {
        assert_eq!(asm(" DB 0F3h&0Fh\n"), vec![3]);
        assert_eq!(asm(" DB &HFF\n"), vec![255]);
        assert_eq!(asm(" DB &B101\n"), vec![5]);
        assert_eq!(asm("BIT0 EQU 1\n DB 3&BIT0\n"), vec![1]);
    }

    #[test]
    fn the_basics_assemble() {
        assert_eq!(asm(" LD HL,3C00h"), vec![0x21, 0x00, 0x3C]);
        assert_eq!(asm(" LD (HL),41h"), vec![0x36, 0x41]);
        assert_eq!(asm(" RET"), vec![0xC9]);
        assert_eq!(asm(" LD A,B"), vec![0x78]);
        assert_eq!(asm(" ADD A,(HL)"), vec![0x86]);
        assert_eq!(asm(" ADD (HL)"), vec![0x86], "the accumulator is implicit");
        assert_eq!(asm(" LD A,(IX+5)"), vec![0xDD, 0x7E, 0x05]);
        assert_eq!(asm(" LD A,(IX-5)"), vec![0xDD, 0x7E, 0xFB]);
        assert_eq!(asm(" BIT 7,(IY+2)"), vec![0xFD, 0xCB, 0x02, 0x7E]);
        assert_eq!(asm(" EX AF,AF'"), vec![0x08]);
        assert_eq!(asm(" OUT (C),0"), vec![0xED, 0x71]);
        assert_eq!(asm(" IN (C)"), vec![0xED, 0x70]);
        assert_eq!(asm(" RST 38h"), vec![0xFF]);
        assert_eq!(asm(" IM 1"), vec![0xED, 0x56]);
    }

    #[test]
    fn undocumented_forms_assemble() {
        assert_eq!(asm(" LD IXH,5"), vec![0xDD, 0x26, 0x05]);
        assert_eq!(asm(" ADD A,IYL"), vec![0xFD, 0x85]);
        assert_eq!(asm(" SLL B"), vec![0xCB, 0x30]);
        // The DD CB register-copy side effect.
        assert_eq!(asm(" RLC (IX+2),B"), vec![0xDD, 0xCB, 0x02, 0x00]);
        assert_eq!(asm(" SET 3,(IY-1),C"), vec![0xFD, 0xCB, 0xFF, 0xD9]);
    }

    /// A DD/FD prefix renames opcode fields 4 and 5 to IXH/IXL, so an instruction
    /// cannot mention plain H or L *and* an index half — there is no bit pattern for
    /// it. These used to assemble to a different register quietly: `LD H,IXL` became
    /// `DD 65`, which is `LD IXH,IXL`, so HL kept its value and IX was corrupted.
    ///
    /// The round-trip suite cannot catch this. It is driven from the disassembler,
    /// which renders `DD 65` as `LD IXH,IXL` and so never produces the text
    /// `LD H,IXL` to feed back in.
    #[test]
    fn plain_h_or_l_cannot_meet_an_index_half() {
        for src in [
            " LD H,IXL\n",
            " LD L,IXH\n",
            " LD IXH,H\n",
            " LD IXL,L\n",
            " LD H,IYL\n",
        ] {
            assert!(err(src).contains("no encoding"), "{src} -> {}", err(src));
        }
        // The legal mixes still encode, because only the plain-register side is
        // constrained: B, C, D, E and A are unambiguous under a prefix.
        assert_eq!(asm(" LD A,IXL"), vec![0xDD, 0x7D]);
        assert_eq!(asm(" LD IXH,B"), vec![0xDD, 0x60]);
        assert_eq!(asm(" LD IXH,IXL"), vec![0xDD, 0x65]);
    }

    /// `Reg16::rp()` reports 2 for HL, IX and IY alike, so an unguarded arm silently
    /// re-encoded the index register as HL. Only `ADD HL,rr` had the guard.
    #[test]
    fn sixteen_bit_alu_refuses_registers_the_z80_has_no_encoding_for() {
        for src in [
            " ADC HL,IX\n",
            " SBC HL,IY\n",
            " ADD IX,HL\n",
            " ADD IY,HL\n",
        ] {
            let e = err(src);
            assert!(!e.is_empty(), "{src} assembled silently");
        }
        assert_eq!(asm(" ADD IX,IX"), vec![0xDD, 0x29]);
        assert_eq!(asm(" ADD IX,SP"), vec![0xDD, 0x39]);
        assert_eq!(asm(" ADC HL,BC"), vec![0xED, 0x4A]);
        assert_eq!(asm(" SBC HL,DE"), vec![0xED, 0x52]);
    }

    #[test]
    fn labels_and_forward_references_resolve() {
        let bytes =
            asm("        ORG 4000h\nSTART:  LD HL,MSG\n        JP START\nMSG:    DB 'HI'\n");
        assert_eq!(bytes, vec![0x21, 0x06, 0x40, 0xC3, 0x00, 0x40, b'H', b'I']);
    }

    #[test]
    fn local_labels_are_scoped_to_the_last_global() {
        let bytes = asm("        ORG 0\n\
             FIRST:  DJNZ .LOOP\n\
             .LOOP:  NOP\n\
             SECOND: DJNZ .LOOP\n\
             .LOOP:  NOP\n");
        // Each DJNZ reaches its own .LOOP, so both displacements are 0.
        assert_eq!(bytes, vec![0x10, 0x00, 0x00, 0x10, 0x00, 0x00]);
    }

    /// A local label used before the first global reaches the one it names, not one under
    /// the last global in the file.
    ///
    /// Pass two started in the scope pass one ended in, so `.SKIP` at the top read as
    /// `MAIN.SKIP`, which did not exist; and where it did, a jump went to the wrong place
    /// without a word.
    #[test]
    fn a_local_label_before_any_global_is_scoped_from_the_top() {
        let src = "\tJR\t.SKIP\n\tNOP\n.SKIP:\tRET\nMAIN:\tNOP\n";
        assert_eq!(asm(src), vec![0x18, 0x01, 0x00, 0xC9, 0x00]);
        // And with a colliding local under the last global, each jump still finds its own.
        let src = "\tORG\t0\n\tJR\t.L\n.L:\tNOP\nMAIN:\tJR\t.L\n\tNOP\n.L:\tRET\n";
        assert_eq!(asm(src), vec![0x18, 0x00, 0x00, 0x18, 0x01, 0x00, 0xC9]);
    }

    /// `JR` always takes a target. On its own it assembled to the single byte 18h, so the
    /// next instruction's first byte became the jump's displacement when it ran.
    #[test]
    fn a_bare_jr_is_an_error() {
        let said = err("\tJR\n");
        assert!(said.contains("takes a target"), "{said}");
        assert_eq!(asm("\tJR\t$\n"), vec![0x18, 0xFE]);
    }

    /// Dividing by a symbol defined further down works, as it does with any other operator.
    ///
    /// Before its definition is reached, a lenient pass reads a forward symbol as zero, and
    /// division by that placeholder was an error that ended the assembly: `DB 100/COUNT`
    /// above `COUNT EQU 5` failed with "division by zero".
    #[test]
    fn dividing_by_a_symbol_defined_further_down_works() {
        assert_eq!(asm("\tDB\t100/COUNT\nCOUNT\tEQU\t5\n"), vec![20]);
        assert_eq!(asm("\tDB\t100 MOD COUNT\nCOUNT\tEQU\t7\n"), vec![2]);
        // A real division by zero is still one.
        assert!(err("\tDB\t1/0\n").contains("division by zero"));
        // A table sized by a later count lays out as it would with the count first.
        let src = "\tORG\t7000h\n\tDS\tSIZE\nEND1:\tNOP\nSIZE\tEQU\t4\n";
        assert_eq!(asm(src).len(), 5);
        // And an alignment named further down, which read as `ALIGN 0` and was refused.
        let src = "\tORG\t7000h\n\tDB\t1\n\tALIGN\tN\n\tDB\t2\nN\tEQU\t4\n";
        assert_eq!(asm(src), vec![1, 0, 0, 0, 2]);
        assert!(err("\tALIGN\t0\n").contains("ALIGN must be 1 to 65535"));
    }

    /// An operand an instruction does not take is an error, not dropped.
    ///
    /// Every line's operands were parsed, up to three, but each instruction read only the
    /// ones it uses: `LD A,B,C` gave 78, `RLC B,C` gave CB 00, `LDIR 5` gave ED B0, and a
    /// copy target that was not a register became `(HL)`'s slot.
    #[test]
    fn operands_an_instruction_does_not_take_are_refused() {
        for src in [
            " LD A,B,C",
            " RLC B,C",
            " RLC (IX+1),5",
            " BIT 1,(IX+0),B",
            " SET 1,B,C",
            " LDIR 5",
            " NEG A",
            " RETI 1",
            " NOP 1",
            " PUSH BC,DE",
            " INC A,B",
            " IM 1,2",
            " RST 8,1",
        ] {
            let said = err(src);
            assert!(!said.is_empty(), "{src} assembled silently");
        }
        // The forms that take them still do.
        assert_eq!(asm(" RLC (IX+1),B"), vec![0xDD, 0xCB, 0x01, 0x00]);
        assert_eq!(asm(" SET 1,(IX+2),C"), vec![0xDD, 0xCB, 0x02, 0xC9]);
        assert_eq!(asm(" RES 0,(IY+0)"), vec![0xFD, 0xCB, 0x00, 0x86]);
        assert_eq!(asm(" BIT 7,(IX+3)"), vec![0xDD, 0xCB, 0x03, 0x7E]);
        assert_eq!(asm(" LDIR"), vec![0xED, 0xB0]);
        assert_eq!(asm(" RET Z"), vec![0xC8]);
        assert_eq!(asm(" IM 1"), vec![0xED, 0x56]);
    }

    /// An `EQU` that refers forward assembles with its real value.
    ///
    /// Pass one reads a symbol it has not met yet as zero, so `BUFEND EQU BUF+256` above
    /// `BUF:` was stored as 0100h, and pass two encoded `LD HL,BUFEND` with that before its own
    /// definition put the right value in. The bytes were wrong, the symbol table looked right,
    /// and nothing was said.
    #[test]
    fn a_forward_referenced_equ_assembles_with_its_real_value() {
        let src = "\tORG\t7000h\n\tLD\tHL,BUFEND\nBUFEND\tEQU\tBUF+256\nBUF:\tDS\t256\n";
        assert_eq!(&asm(src)[..3], &[0x21, 0x03, 0x71]);
        // Two steps forward, which a single extra pass would not settle.
        let src = "\tORG\t7000h\n\tLD\tHL,A1\nA1\tEQU\tA2+1\nA2\tEQU\tA3+1\nA3:\tNOP\n";
        assert_eq!(&asm(src)[..3], &[0x21, 0x05, 0x70]);
    }

    /// A definition that never settles is an error rather than a guess.
    #[test]
    fn a_symbol_whose_value_never_settles_is_an_error() {
        let src = "\tORG\t7000h\n\tLD\tHL,X\nX\tEQU\tY+1\nY\tEQU\tX+1\n";
        let said = err(src);
        assert!(said.contains("changed value between passes"), "{said}");
    }

    /// A forward label reads as zero in pass one, so range-checking there rejected
    /// every `JR` down the file — which is most of them in any real program. The
    /// check belongs in pass two, where the target is actually known.
    #[test]
    fn a_relative_branch_reaches_a_label_further_down() {
        assert_eq!(
            asm(" ORG 0\n JR NZ,AHEAD\n NOP\nAHEAD: RET\n"),
            vec![0x20, 0x01, 0x00, 0xC9]
        );
        assert_eq!(
            asm(" ORG 0\n DJNZ AHEAD\nAHEAD: RET\n"),
            vec![0x10, 0x00, 0xC9]
        );
        // Out of range is still an error; it is just pass two that says so.
        let e = err(" ORG 0\n JR AHEAD\n DS 400h\nAHEAD: RET\n");
        assert!(e.contains("outside"), "{e}");
    }

    #[test]
    fn relative_branches_are_range_checked_not_relaxed() {
        assert_eq!(asm(" ORG 0\n JR 2\n"), vec![0x18, 0x00]);
        let e = err(" ORG 0\n JR 400h\n");
        assert!(e.contains("outside"), "{e}");
        assert!(
            e.contains("1022"),
            "the message should name the distance: {e}"
        );
        // JR cannot test the parity or sign flags.
        assert!(err(" ORG 0\n JR PO,0\n").contains("only NZ, Z, NC and C"));
    }

    #[test]
    fn dollar_is_the_current_instruction() {
        assert_eq!(asm(" ORG 100h\n JR $\n"), vec![0x18, 0xFE]);
        assert_eq!(asm(" ORG 100h\n JR $+2\n"), vec![0x18, 0x00]);
        assert_eq!(asm(" ORG 100h\n DW $\n"), vec![0x00, 0x01]);
    }

    #[test]
    fn directives_do_what_they_say() {
        assert_eq!(asm(" DB 1,2,'AB',-1"), vec![1, 2, b'A', b'B', 0xFF]);
        assert_eq!(asm(" DW 1234h,0"), vec![0x34, 0x12, 0x00, 0x00]);
        assert_eq!(asm(" DS 3"), vec![0, 0, 0]);
        assert_eq!(asm(" DS 3,0FFh"), vec![0xFF, 0xFF, 0xFF]);
        assert_eq!(asm(" ORG 0\n DB 1\n ALIGN 4\n DB 2\n"), vec![1, 0, 0, 0, 2]);
        // 65536 survived `.max(1)` as an i64 and then narrowed to 0, so the remainder
        // divided by zero and took the process with it. Anything that cannot be a
        // non-zero u16 has to be refused before the cast.
        for bad in [
            " ORG 0\n ALIGN 65536\n",
            " ORG 0\n ALIGN 0\n",
            " ORG 0\n ALIGN -1\n",
        ] {
            assert!(
                err(bad).contains("ALIGN must be 1 to 65535"),
                "{bad:?} was not refused: {}",
                err(bad)
            );
        }
        // The period-prefixed spellings are the same directives.
        assert_eq!(asm(" .DB 7"), vec![7]);
    }

    #[test]
    fn equ_defines_a_constant() {
        let a = assemble("VRAM EQU 3C00h\n     LD HL,VRAM\n", Options::default()).unwrap();
        assert_eq!(a.image.segments[0].bytes, vec![0x21, 0x00, 0x3C]);
        let s = a.symbols.iter().find(|s| s.name == "VRAM").unwrap();
        assert_eq!(s.value, 0x3C00);
        assert!(!s.is_address);
        assert_eq!(s.refs, 1);
    }

    #[test]
    fn end_sets_the_entry_point() {
        let a = assemble(" ORG 7D00h\nGO: RET\n END GO\n", Options::default()).unwrap();
        assert_eq!(a.image.entry, Some(0x7D00));
    }

    #[test]
    fn several_origins_make_several_segments() {
        let a = assemble(" ORG 4000h\n DB 1\n ORG 5000h\n DB 2\n", Options::default()).unwrap();
        assert_eq!(a.image.segments.len(), 2);
        assert_eq!(a.image.segments[0].org, 0x4000);
        assert_eq!(a.image.segments[1].org, 0x5000);
    }

    /// The classic ambiguity: a fully bracketed operand is memory, anything else is
    /// arithmetic.
    #[test]
    fn brackets_are_memory_only_when_they_wrap_the_whole_operand() {
        assert_eq!(asm(" LD A,(1000h)"), vec![0x3A, 0x00, 0x10]);
        assert_eq!(asm(" LD A,(1+2)*3"), vec![0x3E, 0x09]);
        assert_eq!(asm(" LD BC,(1+2)*3"), vec![0x01, 0x09, 0x00]);
    }

    #[test]
    fn both_syntaxes_produce_the_same_bytes() {
        let edtasm = "* a comment\nSTART   LD      HL,0FFFFh\n        LD      A,'X'\n        RET\n";
        let modern = "; a comment\nstart:  ld hl,$FFFF\n        ld a,'X'\n        ret\n";
        assert_eq!(asm(edtasm), asm(modern));
        assert_eq!(asm(edtasm), vec![0x21, 0xFF, 0xFF, 0x3E, b'X', 0xC9]);
    }

    #[test]
    fn errors_name_the_problem() {
        assert!(err(" LD A,NOWHERE\n").contains("NOWHERE is not defined"));
        assert!(err("A: NOP\nA: NOP\n").contains("defined twice"));
        assert!(err(" FROBNICATE\n").contains("unknown instruction"));
        assert!(err(" LD A,300\n").contains("does not fit"));
        assert!(err(" LD A,(IX+200)\n").contains("outside"));
    }

    /// The instruction path has always rejected leftover tokens. The directive path
    /// silently discarded them, so `DB 1 2 3` emitted one byte and `ORG 100h JUNK`
    /// was accepted — moving every address that followed.
    #[test]
    fn a_directive_will_not_ignore_what_it_did_not_read() {
        for src in [
            " DB 1 2 3\n",
            " DW 1 2\n",
            " DS 4 NONSENSE\n",
            " ORG 100h JUNK\n",
        ] {
            assert!(err(src).contains("trailing"), "{src} -> {}", err(src));
        }
        // The listing-control directives take an operand nobody interprets; they must
        // keep working rather than becoming collateral damage.
        assert_eq!(asm(" TITLE MY PROGRAM\n NOP\n"), vec![0x00]);
        assert_eq!(asm(" PAGE 60\n NOP\n"), vec![0x00]);
        assert_eq!(asm(" NAME FOO\n NOP\n"), vec![0x00]);
        assert_eq!(asm(" LIST ON\n NOP\n"), vec![0x00]);
        assert_eq!(asm(" SUBTTL A B C\n NOP\n"), vec![0x00]);
    }

    /// `1 SHL 63` is i64::MIN, and both dividing it by -1 and negating it are the two
    /// arithmetic operations that panic in release as well as debug.
    #[test]
    fn arithmetic_that_has_no_result_is_an_error_not_a_panic() {
        assert!(err(" DW (1 SHL 63)/(0-1)\n").contains("overflow"));
        assert!(err(" DW (1 SHL 63) MOD (0-1)\n").contains("overflow"));
        assert!(err(" DW -(1 SHL 63)\n").contains("overflow"));
        assert!(err(" DW 1/0\n").contains("division by zero"));
        // Ordinary arithmetic is untouched.
        assert_eq!(asm(" DB 7/2, 7 MOD 2, 0-1\n"), vec![3, 1, 0xFF]);
    }

    /// Nesting costs a stack frame per level and a source line can carry any number,
    /// so without a cap a hostile file is a SIGSEGV rather than a diagnostic.
    #[test]
    fn an_over_nested_expression_is_refused() {
        let deep = format!(" DB {}1{}\n", "(".repeat(200), ")".repeat(200));
        assert!(err(&deep).contains("nested too deeply"));
        let signs = format!(" DB {}1\n", "-".repeat(200));
        assert!(err(&signs).contains("nested too deeply"));
        // A depth real assembly actually uses still works.
        assert_eq!(asm(" DB ((((1+2))))*2\n"), vec![6]);
    }

    /// One assembly splices at most so many `INCLUDE`s, so files that include themselves
    /// stop at once with a reason. The depth limit alone let ten self-includes a level ask
    /// the host for some hundred million reads.
    #[test]
    fn an_include_that_multiplies_stops_with_a_reason() {
        let reads = alloc::rc::Rc::new(core::cell::Cell::new(0usize));
        let counted = reads.clone();
        let opts = Options {
            origin: 0,
            include: Some(alloc::boxed::Box::new(move |_: &str| {
                counted.set(counted.get() + 1);
                Ok(" INCLUDE \"self.asm\"\n".repeat(10))
            })),
        };
        let errs = assemble(" INCLUDE \"self.asm\"\n", opts).expect_err("it never ends");
        assert!(
            reads.get() <= MAX_INCLUDE_DEPTH + 1,
            "{} reads",
            reads.get()
        );
        assert_eq!(errs.len(), 1, "said once: {errs:?}");
        assert!(errs[0].message.contains("nested"), "{}", errs[0]);

        // As wide as it likes but no deeper: the count stops it.
        let opts = Options {
            origin: 0,
            include: Some(alloc::boxed::Box::new(|_: &str| Ok(" NOP\n".to_string()))),
        };
        let wide = " INCLUDE \"leaf.asm\"\n".repeat(MAX_INCLUDES + 1);
        let errs = assemble(&wide, opts).expect_err("too many");
        assert_eq!(errs.len(), 1, "said once: {errs:?}");
        assert!(errs[0].message.contains("INCLUDEs"), "{}", errs[0]);
    }

    /// `INCLUDE "CON"` names the Windows console, not a file: reading it waits on the keyboard
    /// for ever. The device names are refused in any component, with or without an extension.
    #[test]
    fn an_include_naming_a_windows_device_is_refused() {
        for name in [
            "CON",
            "con.asm",
            "lib/NUL",
            "COM1",
            "lpt9.txt",
            "aux",
            // Windows trims trailing spaces and dots, stops at a colon, and has two more.
            "CON ",
            "nul .asm",
            "con:",
            "CON.",
            "CONIN$",
            "conout$.asm",
            "COM\u{b9}",
            "lpt\u{b3}.txt",
        ] {
            let said = err(&format!(" INCLUDE \"{name}\"\n"));
            assert!(said.contains("device"), "{name}: {said}");
        }
        assert!(include_names_a_neighbour("console.asm"));
        assert!(include_names_a_neighbour("com10.asm"));
    }

    /// The device rule here is the one the media library and the store share, spelling for
    /// spelling, so the three cannot drift apart.
    #[test]
    fn the_device_rule_is_the_one_the_rest_of_the_workspace_shares() {
        for name in [
            "CON",
            "con.asm",
            "NUL",
            "aux",
            "PRN.txt",
            "COM1",
            "lpt9.txt",
            "CON ",
            "nul .asm",
            "con:",
            "CON.",
            "CONIN$",
            "conout$.asm",
            "COM\u{b9}",
            "lpt\u{b3}.txt",
            "console.asm",
            "com10.asm",
            "COM0",
            "nullify",
            "LPT",
            "lib",
            "prn_1",
        ] {
            assert_eq!(
                include_names_a_device(name),
                trs80_core::names::is_windows_device(name),
                "{name:?}"
            );
        }
    }

    /// Code that runs past FFFF wraps round to 0000 and lands on itself; it is refused rather
    /// than left to grow, which it did, a 64K block a line.
    #[test]
    fn code_that_wraps_past_ffff_is_refused() {
        let said = err(" ORG 0\n DS 65535\n DS 65535\n");
        assert!(said.contains("FFFF"), "{said}");
        // Filling the address space exactly is not a wrap.
        let a = assemble(" ORG 0\n DS 65535\n DB 1\n", Options::default()).unwrap();
        assert_eq!(a.image.segments[0].bytes.len(), 0x10000);
    }

    /// A value too big for its directive is refused with the encoder's own words, where it
    /// was cut down to fit: `DW 70000` stored 1170h and `ORG 17D00h` started at 7D00h.
    #[test]
    fn a_value_too_big_for_its_directive_is_refused() {
        for (src, says) in [
            (" DB 'A'+300\n", "does not fit in a byte"),
            (" DW 70000\n", "does not fit in a word"),
            (" ORG 17D00H\n NOP\n", "does not fit in a word"),
            (" DS 2,300\n", "does not fit in a byte"),
            (" DS 10000H\n", "DS size must be 0 to 65535"),
            (" NOP\n END 17D00H\n", "does not fit in a word"),
        ] {
            let said = err(src);
            assert!(said.contains(says), "{src:?}: {said}");
        }
        assert_eq!(asm(" DW -1\n"), vec![0xFF, 0xFF]);
        assert_eq!(asm(" DB 'A'+1\n"), vec![0x42]);
        assert_eq!(asm(" DS 2,-1\n"), vec![0xFF, 0xFF]);
    }

    /// A refusal names the registers as the assembler spells them and the operands it could
    /// not take: `cannot PUSH Sp`, `cannot POP AfAlt` and `no LD form takes those operands`
    /// named nothing a person wrote.
    #[test]
    fn a_refusal_names_what_it_refused() {
        for (src, says) in [
            (
                " PUSH SP\n",
                "PUSH cannot take SP; use BC, DE, HL, AF, IX or IY",
            ),
            (
                " POP AF'\n",
                "POP cannot take AF'; use BC, DE, HL, AF, IX or IY",
            ),
            (" LD (BC),5\n", "LD has no form for (BC),5"),
            (" LD AF,5\n", "LD has no form for AF,5"),
            (" ADD HL,AF\n", "ADD has no form for HL,AF"),
            (" INC AF\n", "INC cannot take AF"),
            (" CP I\n", "CP cannot take I"),
            (" RLC IX\n", "IX cannot be rotated or bit-tested"),
            (" DS 10000H\n", "DS size must be 0 to 65535; got 65536"),
            (" ALIGN 0\n", "ALIGN must be 1 to 65535; got 0"),
        ] {
            let said = diags(src)[0].message.clone();
            assert_eq!(said, says, "{src:?}");
        }
    }

    /// Every summary of an instruction's forms is written one way: forms parted by `, ` with
    /// `or` before the last, and the placeholders n, nn, r, rr, cc and d. They mixed `/`, `|`
    /// and `or`, said `src` beside `r`, and one had a stray comma.
    #[test]
    fn every_form_summary_is_written_one_way() {
        for (src, says) in [
            (
                " EX BC,DE\n",
                "EX takes DE,HL, AF,AF', (SP),HL, (SP),IX or (SP),IY",
            ),
            (
                " EX (SP),DE\n",
                "EX takes DE,HL, AF,AF', (SP),HL, (SP),IX or (SP),IY",
            ),
            (" JP (BC)\n", "JP takes nn, cc,nn, (HL), (IX) or (IY)"),
            (" CALL (HL)\n", "CALL takes nn or cc,nn"),
            (" RET 5\n", "RET takes cc or nothing"),
            (" IN B,(5)\n", "IN takes A,(n), r,(C) or (C)"),
            (" OUT (5),B\n", "OUT takes (n),A, (C),r or (C),0"),
            (" PUSH A\n", "PUSH takes BC, DE, HL, AF, IX or IY"),
            (
                " SUB B,C\n",
                "SUB takes A,r, A,n, A,(HL), A,(IX+d), r, n, (HL) or (IX+d)",
            ),
        ] {
            let said = diags(src)[0].message.clone();
            assert_eq!(said, says, "{src:?}");
            assert!(!said.contains('/') && !said.contains('|') && !said.contains("src"));
        }
    }

    /// Values in messages are written one way, `0x5000`, and a negative one as the number it
    /// is: `EQU -1` came out as sixteen Fs, and the overlap warning wrote `5000` where the
    /// overlap error wrote `0x5000`.
    #[test]
    fn values_in_messages_are_written_one_way() {
        let said = diags("X EQU -1\nX EQU 2\n")[0].message.clone();
        assert!(said.contains("(first as -1)"), "{said}");
        let said = diags(" RST -8\n")[0].message.clone();
        assert_eq!(said, "-8 is not an RST vector");
        let said = diags(" RST 39H\n")[0].message.clone();
        assert_eq!(said, "0x0039 is not an RST vector");
        assert_eq!(
            out::OutError::Overlap { at: 0x4001 }.to_string(),
            "a flat binary cannot hold two segments at 0x4001; write a /CMD file instead"
        );
    }

    /// The END hint is written once, as `NO_ENTRY_HINT`: the CLI retyped it at three places
    /// and the agent paraphrased it.
    #[test]
    fn the_end_hint_is_written_once() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        for file in [
            "trs80-cli/src/asm.rs",
            "trs80-agent/src/asm.rs",
            "trs80-asm/src/out.rs",
        ] {
            let text = std::fs::read_to_string(crates.join(file)).unwrap();
            assert!(!text.contains("add END <"), "{file} spells the hint itself");
        }
        assert_eq!(
            out::OutError::NoEntry.to_string(),
            "no entry point; add END <label or address>"
        );
    }

    #[test]
    fn a_listing_lines_up_with_the_source() {
        let a = assemble(" ORG 4000h\nGO: LD HL,1234h\n RET\n", Options::default()).unwrap();
        assert!(a.listing.contains("4000  21 34 12"), "{}", a.listing);
        assert!(a.listing.contains("4003  C9"), "{}", a.listing);
    }

    /// An `INCLUDE` that is not read says why: an unquoted name fell through to "unknown
    /// directive"; a host that reads no files (the window's editor, the agent's source, both
    /// phones) read as a missing file; a host's own reason was dropped; and the depth limit
    /// was not named.
    #[test]
    fn an_include_that_is_not_read_says_why() {
        let unquoted = err(" INCLUDE lib.asm\n");
        assert!(unquoted.contains("quoted file name"), "{unquoted}");
        assert!(!unquoted.contains("unknown directive"), "{unquoted}");

        let no_host = err(" INCLUDE \"lib.asm\"\n");
        assert!(
            no_host.contains("cannot resolve INCLUDE \"lib.asm\""),
            "{no_host}"
        );
        assert!(no_host.contains("cannot read other files"), "{no_host}");

        let refused = Options {
            origin: 0,
            include: Some(alloc::boxed::Box::new(|_: &str| {
                Err("reading /src/lib.asm: No such file".to_string())
            })),
        };
        let why = format!(
            "{}",
            assemble(" INCLUDE \"lib.asm\"\n", refused).unwrap_err()[0]
        );
        assert!(why.contains("reading /src/lib.asm: No such file"), "{why}");

        let itself = Options {
            origin: 0,
            include: Some(alloc::boxed::Box::new(|_: &str| {
                Ok(" INCLUDE \"lib.asm\"\n".to_string())
            })),
        };
        let deep = format!(
            "{}",
            assemble(" INCLUDE \"lib.asm\"\n", itself).unwrap_err()[0]
        );
        assert!(deep.contains("more than 8 deep"), "{deep}");
    }

    #[test]
    fn include_goes_through_the_resolver() {
        let opts = Options {
            origin: 0,
            include: Some(alloc::boxed::Box::new(|name: &str| {
                (name == "lib.asm")
                    .then(|| " NOP\n NOP\n".to_string())
                    .ok_or_else(|| format!("no {name}"))
            })),
        };
        let a = assemble(" INCLUDE \"lib.asm\"\n RET\n", opts).unwrap();
        assert_eq!(a.image.segments[0].bytes, vec![0x00, 0x00, 0xC9]);
    }

    /// Lines after an `INCLUDE` keep their own numbers, and a line from the included file
    /// is reported by that file's name and its own line number.
    ///
    /// Lines were numbered by position in the spliced stream, so after a two-line include
    /// on line 1, the main file's line 2 was reported as line 3, its address went into
    /// `line_addr` against line 3, and an error inside the included file gave a line
    /// number with no file.
    #[test]
    fn lines_after_an_include_keep_their_own_numbers() {
        let with = |lib: &'static str| Options {
            origin: 0,
            include: Some(alloc::boxed::Box::new(move |name: &str| {
                (name == "lib.asm")
                    .then(|| lib.to_string())
                    .ok_or_else(|| format!("no {name}"))
            })),
        };
        let errs = assemble(" INCLUDE \"lib.asm\"\n LD A,FOO\n", with(" NOP\n NOP\n"))
            .expect_err("FOO is not defined");
        assert_eq!((errs[0].line, errs[0].file.as_deref()), (2, None));
        assert!(
            errs[0].to_string().starts_with("line 2, column 7: error:"),
            "{}",
            errs[0]
        );

        let a = assemble(" INCLUDE \"lib.asm\"\n LD A,5\n", with(" NOP\n NOP\n")).unwrap();
        assert_eq!(
            a.line_addr,
            [LineAddr {
                line: 2,
                pc: 2,
                len: 2
            }],
            "the included lines have no line in this source to map to"
        );

        let errs = assemble(" INCLUDE \"lib.asm\"\n RET\n", with(" NOP\n LD A,BAR\n"))
            .expect_err("BAR is not defined");
        assert_eq!(
            (errs[0].line, errs[0].file.as_deref()),
            (2, Some("lib.asm"))
        );
        assert!(
            errs[0]
                .to_string()
                .starts_with("lib.asm line 2, column 7: error:"),
            "{}",
            errs[0]
        );
    }

    /// A downloaded source file is data from a stranger, and every host resolves INCLUDE
    /// by joining the name onto the source's directory — a join that discards its base
    /// when the name is absolute. The diagnostics then echo the offending line, so the
    /// file that was read is printed to whoever ran the assembler.
    #[test]
    fn include_cannot_climb_out_of_the_source_directory() {
        use alloc::rc::Rc;
        use core::cell::RefCell;
        let reached: Rc<RefCell<alloc::vec::Vec<String>>> = Rc::default();
        for name in [
            "/etc/passwd",
            "../../../etc/passwd",
            "sub/../../escape.asm",
            "C:\\Windows\\win.ini",
            "\\\\server\\share\\x.asm",
        ] {
            let seen = Rc::clone(&reached);
            let opts = Options {
                origin: 0,
                include: Some(alloc::boxed::Box::new(move |n: &str| {
                    seen.borrow_mut().push(n.to_string());
                    Ok(" NOP\n".to_string())
                })),
            };
            let src = alloc::format!(" INCLUDE \"{name}\"\n RET\n");
            let errs = assemble(&src, opts).expect_err("must be refused");
            assert!(
                errs[0].message.contains("beside the source"),
                "{name}: {}",
                errs[0].message
            );
        }
        assert!(
            reached.borrow().is_empty(),
            "the host resolver was asked for {:?}",
            reached.borrow()
        );
    }
}
