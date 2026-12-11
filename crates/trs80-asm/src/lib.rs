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

mod diag;
pub mod expr;
pub mod hl;
pub mod inst;
pub mod lex;
pub mod out;
mod pass;
mod source;

use diag::diag;
pub use diag::{Diagnostic, Severity};
use pass::{Pass, Symbols};
use source::{flatten, Spliced, SrcLine};

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use expr::{Ctx, Parser};
use inst::{Op, Reg16};
use lex::{Spanned, Tok};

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

#[cfg(test)]
mod tests;
