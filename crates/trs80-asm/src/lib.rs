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
mod tests {
    include!("tests.rs");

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
