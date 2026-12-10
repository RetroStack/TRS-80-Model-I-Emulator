//! What a word in the source holds: the value behind a register, an address or a label, for the
//! tip an editor shows over it.
//!
//! One answer for every editor. The desktop shows it where the pointer rests and both phones where
//! a word is tapped; which words answer, and how they read, are decided here, so the three cannot
//! come to disagree about what `(HL)` points at.
//!
//! The word is found with the highlighter's own spans, so a tip is offered on exactly the words
//! the colouring calls registers, numbers and names. A number answers only where the instruction
//! uses it as an address — `LD A,5` loads a five, not whatever is at 0005 — and a label answers
//! with its value from the last build, which is the only place a label has one.
//!
//! Everything said here is ASCII: the desktop draws it with fonts that cover nothing more.

use crate::asm::{self, Built};
use std::collections::HashMap;
use trs80_asm::hl::{self, Kind, Span};
use trs80_asm::lex::{self, Tok};
use trs80_core::{region, Region, Registers};

/// A tip: where its word is, and what to say about it.
#[derive(Clone, PartialEq, Eq, Debug, serde::Serialize)]
pub struct Tip {
    /// Where the word starts, as a byte offset into the whole source.
    pub start: usize,
    /// How long the word is, in bytes.
    pub len: usize,
    /// One line, or two when there is memory to show as well.
    pub text: String,
}

/// Every name the last build defined, with its value and whether it names an address.
///
/// Built from the build itself rather than from its report, whose symbol table is capped for
/// sending: a label past the cap is still a label somebody can point at.
#[derive(Clone, Debug, Default)]
pub struct Names {
    /// What each name is worth, whole, and whether it is an address, which fits in 16 bits.
    map: HashMap<String, (i64, bool)>,
}

impl Names {
    pub fn of(built: &Built) -> Names {
        let mut map = HashMap::new();
        for (value, name) in asm::labels(built) {
            map.insert(name.clone(), (i64::from(*value), true));
        }
        for (value, name) in asm::constants(built) {
            map.insert(name.clone(), (*value, false));
        }
        Names { map }
    }

    fn get(&self, name: &str) -> Option<(i64, bool)> {
        self.map.get(name).copied()
    }
}

/// The tip for the word at `byte_at` in `source`, if that word holds something worth saying.
///
/// `stale` says the source has been edited since the build `names` came from, so a label's value
/// is the last compile's and may have moved. `peek` reads memory without side effects.
pub fn at(
    source: &str,
    byte_at: usize,
    names: &Names,
    stale: bool,
    regs: &Registers,
    ram_top: u16,
    peek: impl Fn(u16) -> u8,
) -> Option<Tip> {
    if byte_at >= source.len() || !source.is_char_boundary(byte_at) {
        return None;
    }
    let line_start = source[..byte_at].rfind('\n').map_or(0, |i| i + 1);
    let line_end = source[byte_at..]
        .find('\n')
        .map_or(source.len(), |i| byte_at + i);
    let line = source[line_start..line_end].trim_end_matches('\r');
    let col = byte_at - line_start;
    let spans = hl::spans(line);
    let i = spans
        .iter()
        .position(|s| (s.start as usize) <= col && col < (s.start + s.len) as usize)?;
    let word = piece(line, &spans[i]);

    let text = match spans[i].kind {
        Kind::Register => register(line, &spans, i, regs, ram_top, &peek)?,
        // `hl` calls these names, because a name is what they look like outside `LD A,I`; a
        // label of that name is the one thing that makes them something else.
        Kind::Name
            if (word.eq_ignore_ascii_case("I") || word.eq_ignore_ascii_case("R"))
                && names.get(word).is_none() =>
        {
            register(line, &spans, i, regs, ram_top, &peek)?
        }
        Kind::Name | Kind::Label => {
            let key = qualified(source, line_start, line, &spans, i)?;
            let (value, is_address) = names.get(&key)?;
            // In hex and decimal when it is not negative; a negative constant in hex is sixteen
            // digits of F that say less than its decimal does.
            let mut text = if value < 0 {
                format!("{word} = {value}")
            } else {
                format!("{word} = {value:04X} ({value})")
            };
            if stale {
                text.push_str(", from the last compile");
            }
            if is_address {
                text.push('\n');
                text.push_str(&memory(value as u16, ram_top, &peek));
            }
            text
        }
        Kind::Number if used_as_address(line, &spans, i) => {
            let value = number(word)?;
            format!(
                "{word} = {value:04X} ({value})\n{}",
                memory(value, ram_top, &peek)
            )
        }
        _ => return None,
    };
    Some(Tip {
        start: line_start + spans[i].start as usize,
        len: spans[i].len as usize,
        text,
    })
}

/// The text of one span.
fn piece<'a>(line: &'a str, s: &Span) -> &'a str {
    &line[s.start as usize..(s.start + s.len) as usize]
}

/// A register's value, and the memory it points at when it is written in parentheses.
fn register(
    line: &str,
    spans: &[Span],
    i: usize,
    regs: &Registers,
    ram_top: u16,
    peek: &impl Fn(u16) -> u8,
) -> Option<String> {
    let name = piece(line, &spans[i]).to_ascii_uppercase();
    let (value, wide) = register_value(&name, regs)?;
    let mut text = if wide {
        format!("{name} = {value:04X} ({value})")
    } else {
        format!("{name} = {value:02X} ({value}{})", character(value as u8))
    };
    let text_at = |j: usize| spans.get(j).map(|s| piece(line, s));
    let opened = i.checked_sub(1).and_then(text_at) == Some("(");
    // `(C)` is a port, not memory; `(AF)` is not a thing. The rest point somewhere.
    let points = wide && !matches!(name.as_str(), "AF" | "AF'");
    if opened && points {
        let displacement = match (text_at(i + 1), text_at(i + 2)) {
            (Some(sign @ ("+" | "-")), Some(d)) => {
                let d = number(d)?;
                if sign == "-" {
                    d.wrapping_neg()
                } else {
                    d
                }
            }
            _ => 0,
        };
        text.push('\n');
        text.push_str(&memory(value.wrapping_add(displacement), ram_top, peek));
    }
    Some(text)
}

/// A register's value, and whether it is sixteen bits wide.
fn register_value(name: &str, r: &Registers) -> Option<(u16, bool)> {
    let hi = |w: u16| (w >> 8, false);
    let lo = |w: u16| (w & 0xFF, false);
    Some(match name {
        "A" => hi(r.af),
        "F" => lo(r.af),
        "B" => hi(r.bc),
        "C" => lo(r.bc),
        "D" => hi(r.de),
        "E" => lo(r.de),
        "H" => hi(r.hl),
        "L" => lo(r.hl),
        "IXH" | "HX" | "XH" => hi(r.ix),
        "IXL" | "LX" | "XL" => lo(r.ix),
        "IYH" | "HY" | "YH" => hi(r.iy),
        "IYL" | "LY" | "YL" => lo(r.iy),
        "I" => (r.i as u16, false),
        "R" => (r.r as u16, false),
        "AF" => (r.af, true),
        "AF'" => (r.af_alt, true),
        "BC" => (r.bc, true),
        "DE" => (r.de, true),
        "HL" => (r.hl, true),
        "SP" => (r.sp, true),
        "IX" => (r.ix, true),
        "IY" => (r.iy, true),
        _ => return None,
    })
}

/// Whether the number at `i` is used as an address by its instruction.
///
/// Three uses, and only these: alone in parentheses, which reads or writes memory there; the
/// target of a jump, call or restart; and the value a sixteen-bit register is loaded with, which
/// is nearly always a pointer. Everything else — `LD A,5`, a displacement, a count — is a number.
fn used_as_address(line: &str, spans: &[Span], i: usize) -> bool {
    let text_at = |j: usize| spans.get(j).map(|s| piece(line, s));
    if i > 0 && text_at(i - 1) == Some("(") && text_at(i + 1) == Some(")") {
        return true;
    }
    let depth = spans[..i].iter().fold(0i32, |d, s| match piece(line, s) {
        "(" => d + 1,
        ")" => d - 1,
        _ => d,
    });
    if depth != 0 {
        return false;
    }
    let Some(m) = spans.iter().position(|s| s.kind == Kind::Mnemonic) else {
        return false;
    };
    match piece(line, &spans[m]).to_ascii_uppercase().as_str() {
        "JP" | "CALL" | "JR" | "DJNZ" | "RST" => m < i,
        // `LD rr,nn`: a pair, a comma, and this number straight after it.
        "LD" => {
            m + 3 == i
                && spans[m + 1].kind == Kind::Register
                && matches!(
                    piece(line, &spans[m + 1]).to_ascii_uppercase().as_str(),
                    "BC" | "DE" | "HL" | "SP" | "IX" | "IY"
                )
                && text_at(m + 2) == Some(",")
        }
        _ => false,
    }
}

/// A number as the assembler reads it, in any notation it accepts. `$` is not a number here: it
/// is wherever the line assembled to, which a tip cannot know.
fn number(text: &str) -> Option<u16> {
    match lex::line(text).ok()?.as_slice() {
        [one] => match one.tok {
            Tok::Num(n) => Some(n as u16),
            _ => None,
        },
        _ => None,
    }
}

/// The name the build knows a word by: a local `.NAME` or `@NAME` belongs to the last label above
/// it, which is how the assembler qualifies one.
fn qualified(
    source: &str,
    line_start: usize,
    line: &str,
    spans: &[Span],
    i: usize,
) -> Option<String> {
    let word = piece(line, &spans[i]);
    if !(word.starts_with('.') || word.starts_with('@')) {
        return Some(word.to_owned());
    }
    // This line's own label scopes its operands, as it does in the assembler, but not itself.
    let here = (spans[i].kind != Kind::Label)
        .then(|| global_label(line))
        .flatten();
    // Searched upward from here, stopping at the first, rather than through the whole file.
    let scope = here.or_else(|| source[..line_start].lines().rev().find_map(global_label))?;
    Some(format!("{scope}{word}"))
}

/// The label a line defines, when it is not a local one.
fn global_label(line: &str) -> Option<String> {
    let first = hl::spans(line).into_iter().next()?;
    let name = piece(line, &first);
    (first.kind == Kind::Label && !name.starts_with('.') && !name.starts_with('@'))
        .then(|| name.to_owned())
}

/// What memory holds at `at`: the byte, the little-endian word, and where that is.
fn memory(at: u16, ram_top: u16, peek: &impl Fn(u16) -> u8) -> String {
    let lo = peek(at);
    let hi = peek(at.wrapping_add(1));
    let word = u16::from_le_bytes([lo, hi]);
    format!(
        "at {at:04X}: {lo:02X} ({lo}{}), word {word:04X}, {}",
        character(lo),
        whereabouts(region(at, ram_top))
    )
}

/// A byte as a quoted character, when it is one a person can read.
fn character(b: u8) -> String {
    if (0x20..0x7F).contains(&b) {
        format!(", '{}'", b as char)
    } else {
        String::new()
    }
}

/// Where an address is, in a few words.
fn whereabouts(r: Region) -> &'static str {
    match r {
        Region::Rom => "in the ROM",
        Region::Ram => "in RAM",
        Region::Video => "in video RAM",
        Region::Unmapped => "in unmapped memory",
        Region::EiLatch => "in the Expansion Interface latches",
        Region::Keyboard => "in the keyboard matrix",
        Region::AboveRam => "past the top of RAM",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small program with one of everything a tip answers for.
    const SRC: &str = "\tORG\t7D00h
COUNT\tEQU\t10
START:\tLD\tHL,3C00h
.LOOP:\tLD\tA,(HL)
\tDJNZ\t.LOOP
\tCALL\t0049h
\tLD\tA,(IX+5)
\tLD\tB,COUNT
\tLD\tA,5
\tEX\tAF,AF'
\tLD\tA,IXH
\tLD\tA,I
\tIN\tA,(C)
\tRET
\tEND\tSTART
";

    fn regs() -> Registers {
        Registers {
            af: 0x4144,
            bc: 0x1234,
            hl: 0x3C00,
            ix: 0x7000,
            sp: 0x7F00,
            af_alt: 0x1234,
            i: 0x3F,
            r: 0x4D,
            ..Default::default()
        }
    }

    /// The screen's first two cells hold a space and an `A`; one byte past IX+5 is zero.
    fn peek(a: u16) -> u8 {
        match a {
            0x3C00 => 0x20,
            0x3C01 => 0x41,
            0x7005 => 0x3E,
            0x7006 => 0x00,
            _ => 0xFF,
        }
    }

    fn names() -> Names {
        let built = crate::asm::build(SRC, 0x7D00, 0x7FFF, None);
        assert!(built.report.ok, "{:?}", built.report.problems);
        Names::of(&built)
    }

    /// The tip over `word`, found on the first line of `src` that starts with `line`.
    fn tip(src: &str, line: &str, word: &str, names: &Names, stale: bool) -> Option<String> {
        let offset = src.find(line).expect(line) + line.find(word).expect(word);
        at_(src, offset, names, stale)
    }

    fn at_(src: &str, offset: usize, names: &Names, stale: bool) -> Option<String> {
        at(src, offset, names, stale, &regs(), 0x7FFF, peek).map(|t| t.text)
    }

    #[test]
    fn a_register_says_its_value_and_a_pointer_what_it_points_at() {
        let n = names();
        assert_eq!(
            tip(SRC, "\tLD\tA,(HL)", "HL", &n, false).as_deref(),
            Some("HL = 3C00 (15360)\nat 3C00: 20 (32, ' '), word 4120, in video RAM")
        );
        assert_eq!(
            tip(SRC, "\tLD\tA,(HL)", "A", &n, false).as_deref(),
            Some("A = 41 (65, 'A')")
        );
    }

    #[test]
    fn an_index_register_points_past_its_displacement_and_the_displacement_says_nothing() {
        let n = names();
        assert_eq!(
            tip(SRC, "\tLD\tA,(IX+5)", "IX", &n, false).as_deref(),
            Some("IX = 7000 (28672)\nat 7005: 3E (62, '>'), word 003E, in RAM")
        );
        assert_eq!(tip(SRC, "\tLD\tA,(IX+5)", "5", &n, false), None);
    }

    #[test]
    fn a_number_answers_only_where_it_is_an_address() {
        let n = names();
        let target = tip(SRC, "\tCALL\t0049h", "0049h", &n, false).unwrap();
        assert!(
            target.starts_with("0049h = 0049 (73)\nat 0049: "),
            "{target}"
        );
        assert!(target.ends_with("in the ROM"), "{target}");

        let pointer = tip(SRC, "START:\tLD\tHL,3C00h", "3C00h", &n, false).unwrap();
        assert!(
            pointer.starts_with("3C00h = 3C00 (15360)\nat 3C00: 20"),
            "{pointer}"
        );

        // A count, not an address.
        assert_eq!(tip(SRC, "\tLD\tA,5", "5", &n, false), None);
    }

    #[test]
    fn a_local_label_is_found_under_the_label_above_it() {
        let n = names();
        // START's code is three bytes, so its local loop starts at 7D03; found only if the name
        // is looked up as the assembler qualified it.
        let local = tip(SRC, "\tDJNZ\t.LOOP", ".LOOP", &n, false).unwrap();
        assert!(
            local.starts_with(".LOOP = 7D03 (32003)\nat 7D03: "),
            "{local}"
        );
        // And where it is defined.
        let defined = tip(SRC, ".LOOP:", ".LOOP", &n, false).unwrap();
        assert!(defined.starts_with(".LOOP = 7D03 (32003)"), "{defined}");
    }

    /// A constant says what it is worth, all of it. Kept as an address it was cut to 16 bits,
    /// so `BIG EQU 100000` read "86A0 (34464)" and `MINUS EQU -1` read "FFFF (65535)".
    #[test]
    fn a_constant_says_its_whole_value() {
        let src = "BIG\tEQU\t100000\nMINUS\tEQU\t-1\n\tORG\t7D00h\n\tRET\n\tEND\t7D00h\n";
        let built = crate::asm::build(src, 0x7D00, 0x7FFF, None);
        assert!(built.report.ok, "{:?}", built.report.problems);
        let n = Names::of(&built);
        assert_eq!(
            tip(src, "BIG", "BIG", &n, false).as_deref(),
            Some("BIG = 186A0 (100000)")
        );
        assert_eq!(
            tip(src, "MINUS", "MINUS", &n, false).as_deref(),
            Some("MINUS = -1")
        );
    }

    #[test]
    fn a_constant_says_its_value_and_no_memory() {
        let n = names();
        assert_eq!(
            tip(SRC, "\tLD\tB,COUNT", "COUNT", &n, false).as_deref(),
            Some("COUNT = 000A (10)")
        );
    }

    #[test]
    fn a_label_after_an_edit_says_it_is_the_last_compile() {
        let n = names();
        let stale = tip(SRC, "\tDJNZ\t.LOOP", ".LOOP", &n, true).unwrap();
        assert!(
            stale.starts_with(".LOOP = 7D03 (32003), from the last compile\n"),
            "{stale}"
        );
    }

    #[test]
    fn with_no_build_a_label_says_nothing() {
        assert_eq!(
            tip(SRC, "\tDJNZ\t.LOOP", ".LOOP", &Names::default(), false),
            None
        );
    }

    #[test]
    fn the_rarer_registers_answer_too() {
        let n = names();
        assert_eq!(
            tip(SRC, "\tEX\tAF,AF'", "AF'", &n, false).as_deref(),
            Some("AF' = 1234 (4660)")
        );
        assert_eq!(
            tip(SRC, "\tLD\tA,IXH", "IXH", &n, false).as_deref(),
            Some("IXH = 70 (112, 'p')")
        );
        assert_eq!(
            tip(SRC, "\tLD\tA,I\n", "I\n", &n, false).as_deref(),
            Some("I = 3F (63, '?')")
        );
        // `(C)` is a port: the register, and no memory.
        assert_eq!(
            tip(SRC, "\tIN\tA,(C)", "C)", &n, false).as_deref(),
            Some("C = 34 (52, '4')")
        );
    }

    #[test]
    fn mnemonics_comments_and_the_spaces_between_say_nothing() {
        let n = names();
        assert_eq!(tip(SRC, "\tCALL\t0049h", "CALL", &n, false), None);
        let src = "\tNOP\t; a comment\n";
        assert_eq!(at_(src, src.find("comment").unwrap(), &n, false), None);
        assert_eq!(at_(src, 0, &n, false), None, "the tab before NOP");
    }

    #[test]
    fn offsets_are_bytes_and_an_accent_above_does_not_move_them() {
        let src = "; h\u{e9}llo\n\tLD\tA,(HL)\n";
        let hl = src.find("HL").unwrap();
        let t = at(src, hl, &Names::default(), false, &regs(), 0x7FFF, peek).unwrap();
        assert_eq!((t.start, t.len), (hl, 2));
        assert!(t.text.starts_with("HL = 3C00"));
        // Inside the accented letter is not a place a word starts.
        let accent = src.find('\u{e9}').unwrap() + 1;
        assert_eq!(at_(src, accent, &Names::default(), false), None);
    }

    #[test]
    fn the_edges_of_the_source_say_nothing() {
        let src = "\tLD\tA,(HL)";
        // Just past the last word, and past the end altogether.
        assert_eq!(at_(src, src.len(), &Names::default(), false), None);
        assert_eq!(at_(src, src.len() + 10, &Names::default(), false), None);
        // The last character of the last word still answers.
        assert!(at_(src, src.len() - 2, &Names::default(), false).is_some());
    }
}
