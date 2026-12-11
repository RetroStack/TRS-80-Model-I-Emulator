//! Colouring one line of assembly.
//!
//! # Why the app is not told what a word means
//!
//! Because the assembler already knows, and a second opinion is a second opinion that can
//! disagree. Whether `JP` is a mnemonic or a label, whether `DEFM` is a directive, whether
//! `C` after `RET` is the carry flag or register C — `trs80_asm::hl` answers all of those by
//! asking the same functions the compiler asks. A reader who sees `DEFM` drawn as an ordinary
//! symbol concludes the assembler does not know it, and goes looking for the wrong bug.
//!
//! # Why it is a line at a time
//!
//! Because the language is. A comment runs to the end of its line, an unterminated string is
//! an error rather than a continuation, and there is no construct that spans two lines. So an
//! editor colours the forty lines it is showing and ignores the other two thousand six
//! hundred — which is the whole reason a long file stays typeable.
//!
//! # Why the colours come from here too
//!
//! Colours written into two view files drift. They are [`trs80_asm::hl::LIGHT`] and
//! [`trs80_asm::hl::DARK`], the desktop's too, and no platform can invent a shade the others do
//! not have.

use trs80_asm::hl::{self, Kind};
pub use trs80_asm::hl::{DARK, LIGHT};

/// How many kinds there are, [`Kind::COUNT`]. Written out because the apps' contract tests read
/// it from this file.
pub const KINDS: usize = 11;
const _: () = assert!(KINDS == Kind::COUNT);

/// One line's spans, flattened to `start, length, kind` triples.
///
/// Flat because it crosses a JNI boundary and a C ABI, where an array of three-field structs
/// is a marshalling problem and an array of ints is not. `start` and `length` are in **UTF-16
/// units**, as both apps' text views count: the assembler's byte offsets are turned into them
/// here, once, where each app turned every span itself.
pub fn spans(line: &str) -> Vec<i32> {
    let units = |s: &str| s.chars().map(char::len_utf16).sum::<usize>() as i32;
    let mut out = Vec::new();
    for span in hl::spans(line) {
        let start = span.start as usize;
        let end = (start + span.len as usize).min(line.len());
        let (Some(head), Some(body)) = (line.get(..start), line.get(start..end)) else {
            continue;
        };
        out.push(units(head));
        out.push(units(body));
        out.push(kind_index(span.kind) as i32);
    }
    out
}

/// A kind's place in [`LIGHT`] and [`DARK`].
///
/// Written out rather than cast, so that renumbering `Kind` upstream is a compile error here
/// instead of a quietly wrong colour.
const fn kind_index(kind: Kind) -> usize {
    match kind {
        Kind::Label => 0,
        Kind::Mnemonic => 1,
        Kind::Directive => 2,
        Kind::Register => 3,
        Kind::Condition => 4,
        Kind::Number => 5,
        Kind::Text => 6,
        Kind::Comment => 7,
        Kind::Punct => 8,
        Kind::Name => 9,
        Kind::Bad => 10,
    }
}

/// Both palettes, for the app to pick from by theme.
pub fn palette_json() -> String {
    serde_json::json!({ "light": LIGHT, "dark": DARK }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The triples describe the line they were given, and stay inside it.
    #[test]
    fn the_triples_stay_inside_the_line() {
        let line = "START:\tLD\tA,(IX+4)\t; go";
        let flat = spans(line);
        assert_eq!(flat.len() % 3, 0, "triples");
        assert!(!flat.is_empty());
        for chunk in flat.chunks(3) {
            let (start, len, kind) = (chunk[0] as usize, chunk[1] as usize, chunk[2] as usize);
            assert!(
                start + len <= line.encode_utf16().count(),
                "{chunk:?} is past the end"
            );
            assert!(len > 0, "an empty span");
            assert!(kind < KINDS, "kind {kind} has no colour");
        }
    }

    /// A line the lexer refuses still colours, which is the state a file is in most of the
    /// time somebody is typing in it.
    #[test]
    fn a_line_that_does_not_lex_still_colours() {
        let flat = spans("\tDEFM\t\"unterminated");
        assert!(!flat.is_empty());
        let last = &flat[flat.len() - 3..];
        assert_eq!(last[2] as usize, kind_index(Kind::Bad));
    }

    /// Spans are counted in UTF-16 units, as the apps' text views count: an accented
    /// character in a comment is one unit and two bytes, and the next line's colours must not
    /// shift for it. Each app converted from bytes, twice.
    #[test]
    fn spans_are_counted_as_the_apps_count() {
        let line = "\tLD\tA,5\t; café é 𝄞";
        let flat = spans(line);
        let units: Vec<u16> = line.encode_utf16().collect();
        let comment = flat
            .chunks(3)
            .find(|c| c[2] as usize == kind_index(Kind::Comment))
            .expect("a comment span");
        let (start, len) = (comment[0] as usize, comment[1] as usize);
        assert_eq!(
            start + len,
            units.len(),
            "the comment runs to the end, in UTF-16 units"
        );
        assert_eq!(
            String::from_utf16(&units[start..start + len]).unwrap(),
            "; café é 𝄞"
        );
    }

    /// An empty line is no spans rather than a panic.
    #[test]
    fn an_empty_line_is_no_spans() {
        assert!(spans("").is_empty());
    }
}
