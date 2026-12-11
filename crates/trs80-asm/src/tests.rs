
use super::*;
use crate::diag::spelt;
use crate::source::{
    include_names_a_device, include_names_a_neighbour, MAX_INCLUDES, MAX_INCLUDE_DEPTH,
};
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
