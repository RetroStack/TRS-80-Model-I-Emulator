//! What each run of a line of source *is*, for anything that has to colour it.
//!
//! # Why this is in the assembler and not in the editor
//!
//! Because it has to agree with the assembler about the same text. Whether `JP` is a
//! mnemonic or a label, whether `DEFM` is a directive, whether `C` after `RET` is the carry
//! flag or register C — every one of those is a question [`crate::inst`] and
//! `is_directive` already answer, and a highlighter that answers them a second time
//! is a highlighter free to disagree. A reader who sees `DEFM` coloured as an ordinary symbol
//! concludes the assembler does not know it, and goes looking for the wrong bug.
//!
//! So the rules here are the assembler's rules, reached through the assembler's own
//! functions, and pinned by tests in both directions.
//!
//! # It classifies by position, with the assembler's label rule
//!
//! Assembly is positional and a person reads it that way: a label, then the operation, then
//! operands. Whether the first word is a label is the assembler's own question, asked through
//! `is_label`: before a colon it is one, and at the left margin it is one unless it is a
//! directive or a mnemonic, so an unindented `ORG` or `LD` is the operation. The slot after
//! any label is the operation, and everything after *that* is operands. An unknown mnemonic
//! is therefore still coloured as a mnemonic, which is right — it is in the operation slot,
//! and the error list is what says it does not exist. Colouring it as a stray symbol would
//! be the editor arguing with itself.

use crate::inst;
use crate::lex::{self, PieceKind};
use crate::{is_directive, is_label};
use alloc::vec::Vec;

/// What a run of source is.
///
/// `#[repr(u8)]` with discriminants written out, because this crosses a JNI boundary and a
/// C ABI as a plain integer. Nothing may renumber these without changing the Kotlin and
/// Swift that read them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind {
    /// A name being defined, at the left margin or before a `:`.
    Label = 0,
    /// Whatever sits in the operation slot, known to [`inst::encode`] or not.
    Mnemonic = 1,
    Directive = 2,
    Register = 3,
    /// A flag on a branch — `NZ`, `C`, `PO` and the rest of [`inst::COND`].
    Condition = 4,
    Number = 5,
    /// A string literal, quotes included.
    Text = 6,
    Comment = 7,
    Punct = 8,
    /// A name being used: a symbol, or a label defined somewhere else.
    Name = 9,
    /// Where the line stopped making sense.
    Bad = 10,
}

impl Kind {
    /// How many kinds there are, so a palette can be indexed by one without a bounds check.
    pub const COUNT: usize = 11;

    /// Every kind, in the order of its discriminant.
    pub const ALL: [Kind; Kind::COUNT] = [
        Kind::Label,
        Kind::Mnemonic,
        Kind::Directive,
        Kind::Register,
        Kind::Condition,
        Kind::Number,
        Kind::Text,
        Kind::Comment,
        Kind::Punct,
        Kind::Name,
        Kind::Bad,
    ];
}

/// A colour per [`Kind`], indexed by its discriminant, against a light page. `0xAARRGGBB`.
///
/// One table for the desktop's assembler and both phones' editors, which each kept a copy and
/// had drifted apart in two places. `Punct` and `Name` take the ordinary text colour, which the
/// front end supplies: in a language where most identifiers are the reader's own labels,
/// colouring every one of them would leave nothing uncoloured to read against. Those two are `0`
/// and mean "whatever you would have drawn anyway". The desktop draws `Bad` in its theme's error
/// colour, beside the error text it marks.
pub const LIGHT: [u32; Kind::COUNT] = [
    0xFF6F42C1, // Label
    0xFF005CC5, // Mnemonic
    0xFFB31D28, // Directive
    // Darker than the #E36209 it was, which measured about 3.5:1 on white. The desktop had
    // already moved; the phones had not.
    0xFFB34700, // Register
    0xFF795E26, // Condition
    0xFF098658, // Number
    0xFFA31515, // Text
    0xFF6A737D, // Comment
    0,          // Punct: the ordinary text colour
    0,          // Name: likewise
    0xFFB3261E, // Bad
];

/// The same, against a dark page. A colour chosen for white is invisible on black.
pub const DARK: [u32; Kind::COUNT] = [
    0xFFC586C0, // Label
    0xFF569CD6, // Mnemonic
    0xFF4EC9B0, // Directive
    0xFF9CDCFE, // Register
    0xFFDCDCAA, // Condition
    0xFFB5CEA8, // Number
    0xFFCE9178, // Text
    0xFF6A9955, // Comment
    0,          // Punct
    0,          // Name
    0xFFF2B8B5, // Bad
];

/// A run of one line, and what it is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Span {
    /// 0-based byte offset into the line, the same as [`lex::Piece::start`].
    pub start: u32,
    pub len: u32,
    pub kind: Kind,
}

/// Classify one line.
///
/// Line-local, and that is a property of the language rather than a simplification here: a
/// comment runs to the end of its line, an unterminated string is an error rather than a
/// continuation, and the assembler has no construct that spans two lines. So a text view can
/// colour the forty lines it is showing and ignore the other two thousand six hundred.
///
/// Whitespace produces no span. There is nothing to say about it, and leaving it out means a
/// caller can paint every span it is given without first checking whether it should.
pub fn spans(line: &str) -> Vec<Span> {
    let pieces = lex::pieces(line);

    // Which pieces are not trivia, so "the first thing on the line" and "the next thing
    // along" can be asked without whitespace getting in the way.
    let real: Vec<usize> = (0..pieces.len())
        .filter(|&i| pieces[i].kind != PieceKind::Space)
        .collect();

    // The label slot is settled before anything else, because whether the first identifier
    // is a label changes what the *second* one is.
    let mut labelled = None;
    if let Some(&first) = real.first() {
        let p = pieces[first];
        if p.kind == PieceKind::Ident {
            let next = real.get(1).map(|&i| pieces[i]);
            let next_text = next.map(|n| &line[n.start..n.start + n.len]);
            let next_is_colon =
                next.is_some_and(|n| n.kind == PieceKind::Punct) && next_text == Some(":");
            let next_word = next.filter(|n| n.kind == PieceKind::Ident).and(next_text);
            let word = &line[p.start..p.start + p.len];
            // Followed by a colon, or at the left margin and not an operation: the
            // assembler's rule, so a line the assembler reads as `ORG` is coloured as one.
            if is_label(word, p.start == 0, next_is_colon, next_word) {
                labelled = Some(first);
            }
        }
    }

    let mut out = Vec::with_capacity(real.len());
    // The operation, once seen, and how many identifiers have followed it. Only the first
    // one can be a condition.
    let mut operation: Option<&str> = None;
    let mut operands = 0usize;

    for (n, p) in pieces.iter().enumerate() {
        let text = &line[p.start..p.start + p.len];
        let kind = match p.kind {
            PieceKind::Space => continue,
            PieceKind::Comment => Kind::Comment,
            PieceKind::Str => Kind::Text,
            PieceKind::Num => Kind::Number,
            PieceKind::Punct => Kind::Punct,
            PieceKind::Bad => Kind::Bad,
            PieceKind::Ident if labelled == Some(n) => Kind::Label,
            PieceKind::Ident if operation.is_none() => {
                operation = Some(text);
                if is_directive(text) {
                    Kind::Directive
                } else {
                    Kind::Mnemonic
                }
            }
            PieceKind::Ident => {
                let first_operand = operands == 0;
                operands += 1;
                classify_operand(operation, first_operand, text)
            }
        };
        out.push(Span {
            start: p.start as u32,
            len: p.len as u32,
            kind,
        });
    }
    out
}

/// An identifier in an operand slot: a register, a flag, or a name.
///
/// The condition-before-register order on a branch is the assembler's own rule, not a
/// guess. `Pass::line` computes `let branch = matches!(word, "JP" | "JR" | "CALL" | "RET")`
/// and hands it to `operands` for exactly this reason: `RET C` returns on carry, while
/// `LD C,5` loads a register, and the only thing that tells them apart is the mnemonic.
fn classify_operand(operation: Option<&str>, first: bool, text: &str) -> Kind {
    let branch = operation.is_some_and(|m| {
        matches!(
            m.to_ascii_uppercase().as_str(),
            "JP" | "JR" | "CALL" | "RET"
        )
    });
    if branch && first && inst::cond(text).is_some() {
        return Kind::Condition;
    }
    if inst::reg8(text).is_some() || inst::reg16(text).is_some() {
        return Kind::Register;
    }
    // Deliberately no hex-looking-identifier case. `FFh` is a *label* to this assembler and
    // `0FFh` is a number — `a_label_that_looks_like_hex_stays_a_label` in `lex` pins that,
    // and colouring `FFh` as a number here would be this module disagreeing with the thing
    // it exists to agree with.
    Kind::Name
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every kind is in `ALL` at its own number, and the two palettes cover every one.
    ///
    /// `Punct` and `Name` are deliberately unset on both, and nothing else is; and nothing set
    /// is transparent.
    #[test]
    fn both_palettes_cover_every_kind() {
        for (i, kind) in Kind::ALL.into_iter().enumerate() {
            assert_eq!(kind as usize, i, "{kind:?}");
            assert_eq!(
                LIGHT[i] == 0,
                DARK[i] == 0,
                "the two palettes disagree about {kind:?}"
            );
            if LIGHT[i] != 0 {
                assert_eq!(LIGHT[i] >> 24, 0xFF, "{kind:?} is light and transparent");
                assert_eq!(DARK[i] >> 24, 0xFF, "{kind:?} is dark and transparent");
            }
        }
        assert_eq!(LIGHT[Kind::Punct as usize], 0);
        assert_eq!(LIGHT[Kind::Name as usize], 0);
        assert_ne!(LIGHT[Kind::Comment as usize], 0);
    }
    use alloc::string::String;
    use alloc::vec;

    /// Every span as `(text, kind)`, which is what a test about colouring actually wants to
    /// read. Asserting on offsets would be asserting on arithmetic done twice.
    /// A word at the left margin is a label only by the assembler's rule: not when it is a
    /// directive or a mnemonic. Every first word at the margin was coloured as a label, so an
    /// unindented `ORG 7D00h` showed as a label, and `LD A,5` coloured `A` as the operation.
    #[test]
    fn the_margin_word_is_a_label_only_where_the_assembler_says() {
        assert_eq!(coloured("ORG 7D00h")[0], ("ORG", Kind::Directive));
        assert_eq!(coloured("LD A,5")[0], ("LD", Kind::Mnemonic));
        assert_eq!(coloured("LD A,5")[1], ("A", Kind::Register));
        assert_eq!(coloured("LOOP NOP")[0], ("LOOP", Kind::Label));
        assert_eq!(coloured("LIST NOP")[0], ("LIST", Kind::Label));
        assert_eq!(coloured("TITLE 'demo'")[0], ("TITLE", Kind::Directive));
    }

    fn coloured(line: &str) -> Vec<(&str, Kind)> {
        spans(line)
            .into_iter()
            .map(|s| {
                let (a, b) = (s.start as usize, (s.start + s.len) as usize);
                (&line[a..b], s.kind)
            })
            .collect()
    }

    /// The shape of an ordinary line: a label, an operation, its operands and a comment.
    #[test]
    fn a_label_an_operation_its_operands_and_a_comment() {
        assert_eq!(
            coloured("START:\tLD\tA,COUNT\t; go"),
            vec![
                ("START", Kind::Label),
                (":", Kind::Punct),
                ("LD", Kind::Mnemonic),
                ("A", Kind::Register),
                (",", Kind::Punct),
                ("COUNT", Kind::Name),
                ("; go", Kind::Comment),
            ]
        );
    }

    /// A label is written two ways, and a line indented with neither is just an instruction.
    #[test]
    fn a_label_is_the_left_margin_or_a_colon() {
        // At the margin, with no colon — the EDTASM style.
        assert_eq!(coloured("LOOP\tNOP")[0], ("LOOP", Kind::Label));
        // Indented, with a colon.
        assert_eq!(coloured("  LOOP:\tNOP")[0], ("LOOP", Kind::Label));
        // Indented, no colon: this is the operation slot, not a label.
        assert_eq!(coloured("\tNOP")[0], ("NOP", Kind::Mnemonic));
        // And a label does not eat the operation after it.
        assert_eq!(coloured("LOOP\tDJNZ\tLOOP")[1], ("DJNZ", Kind::Mnemonic));
        // The same name used rather than defined is a name, not a second label.
        assert_eq!(coloured("LOOP\tDJNZ\tLOOP")[2], ("LOOP", Kind::Name));
    }

    /// **The rule that needs the assembler's own answer.** `C` is a register or a flag
    /// depending entirely on the mnemonic in front of it.
    ///
    /// `Pass::line` computes `let branch = matches!(word, "JP" | "JR" | "CALL" | "RET")` for
    /// exactly this reason and hands it to `operands`. Getting it wrong here would colour
    /// `RET C` as if it returned a register.
    #[test]
    fn a_condition_is_told_from_a_register_by_its_mnemonic() {
        assert_eq!(coloured("\tRET\tC")[1], ("C", Kind::Condition));
        assert_eq!(coloured("\tJP\tNZ,0")[1], ("NZ", Kind::Condition));
        assert_eq!(coloured("\tCALL\tZ,0")[1], ("Z", Kind::Condition));

        // The same letter, one instruction along.
        assert_eq!(coloured("\tLD\tC,5")[1], ("C", Kind::Register));
        assert_eq!(coloured("\tINC\tC")[1], ("C", Kind::Register));

        // Only the *first* operand can be a flag: `JP` takes one or the other, never both.
        let sbc = coloured("\tSBC\tHL,BC");
        assert_eq!(sbc[1], ("HL", Kind::Register));
        assert_eq!(sbc[3], ("BC", Kind::Register));

        // And a branch to a plain address still has a register or a name, not a flag.
        assert_eq!(coloured("\tJP\t(HL)")[2], ("HL", Kind::Register));
        assert_eq!(coloured("\tJP\tSTART")[1], ("START", Kind::Name));
    }

    /// A directive is not a mnemonic, and the answer comes from `is_directive` rather than
    /// from a second list kept here.
    #[test]
    fn a_directive_is_not_a_mnemonic() {
        for (line, word) in [
            ("\tORG\t7D00h", "ORG"),
            ("\tDEFB\t1", "DEFB"),
            ("\tDEFM\t\"x\"", "DEFM"),
            ("NAME\tEQU\t1", "EQU"),
            ("\t.ORG\t0", ".ORG"),
        ] {
            let got = coloured(line);
            let at = got.iter().position(|&(t, _)| t == word).expect(word);
            assert_eq!(got[at], (word, Kind::Directive), "{line:?}");
        }
        // An unknown operation is still the operation. The problem list says it does not
        // exist; the colour says where it sits.
        assert_eq!(coloured("\tLDX\tA")[0], ("LDX", Kind::Mnemonic));
    }

    /// Numbers in every notation the lexer accepts, and the one that is deliberately not a
    /// number.
    #[test]
    fn numbers_and_the_label_that_looks_like_one() {
        let got = coloured("\tDEFB\t%1010,&HFF,0FFh,10,$3C00,$");
        let numbers: Vec<&str> = got
            .iter()
            .filter(|(_, k)| *k == Kind::Number)
            .map(|(t, _)| *t)
            .collect();
        assert_eq!(numbers, vec!["%1010", "&HFF", "0FFh", "10", "$3C00", "$"]);

        // `FFh` is a label to this assembler — `a_label_that_looks_like_hex_stays_a_label`
        // in `lex` pins that — so it must not colour as a number here.
        assert_eq!(coloured("\tDEFB\tFFh")[1], ("FFh", Kind::Name));
    }

    /// A string is one span, quotes and all, including the doubled-quote escape.
    #[test]
    fn a_string_is_one_span_with_its_quotes() {
        assert_eq!(coloured("\tDEFM\t\"hi\"")[1], ("\"hi\"", Kind::Text));
        assert_eq!(
            coloured("\tDEFM\t\"say \"\"hi\"\"\"")[1],
            ("\"say \"\"hi\"\"\"", Kind::Text)
        );
    }

    /// A line the lexer refuses still colours, up to the point it stopped making sense.
    ///
    /// This is the state a file is in most of the time while somebody is typing in it. An
    /// editor that renders nothing until the line parses is an editor you cannot type in.
    #[test]
    fn a_line_that_does_not_lex_still_colours() {
        let got = coloured("\tDEFM\t\"unterminated");
        assert_eq!(got[0], ("DEFM", Kind::Directive));
        assert_eq!(got[1], ("\"unterminated", Kind::Bad));
    }

    /// Spans are ordered, non-overlapping, inside the line, and cover everything that is not
    /// whitespace — so a caller can paint them all without checking any of that itself.
    #[test]
    fn spans_are_ordered_and_cover_everything_but_whitespace() {
        // Long enough to be worth saying something about, and shaped like real source.
        let mut src = String::new();
        for i in 0..130 {
            src.push_str(&alloc::format!("L{i}:\tLD\tA,(IX+4)\t; step {i}\n"));
        }

        for line in src.lines() {
            let got = spans(line);
            let mut at = 0u32;
            for s in &got {
                assert!(s.start >= at, "out of order in {line:?}: {got:?}");
                assert!(s.len > 0, "an empty span in {line:?}");
                // Everything skipped between spans must be whitespace and nothing else.
                let gap = &line[at as usize..s.start as usize];
                assert!(
                    gap.chars().all(char::is_whitespace),
                    "{gap:?} was skipped in {line:?}"
                );
                at = s.start + s.len;
                assert!(at as usize <= line.len(), "past the end of {line:?}");
            }
            assert!(
                line[at as usize..].chars().all(char::is_whitespace),
                "the tail of {line:?} was skipped"
            );
        }
    }
}
