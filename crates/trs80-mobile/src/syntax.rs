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
//! Colours written into two view files drift. This is one table, in the machine's own crate,
//! and neither platform can invent a shade the other does not have.

use trs80_asm::hl::{self, Kind};

/// How many kinds there are, so a palette can be indexed by one without a bounds check.
pub const KINDS: usize = 11;

/// A colour per [`Kind`], indexed by its discriminant. `0xAARRGGBB`.
///
/// `Punct` and `Name` take the ordinary text colour, which the app supplies: in a language
/// where most identifiers are the reader's own labels, colouring every one of them would
/// leave nothing uncoloured to read against. Those two are `0` and mean "whatever you would
/// have drawn anyway".
pub const LIGHT: [u32; KINDS] = [
    0xFF6F42C1, // Label
    0xFF005CC5, // Mnemonic
    0xFFB31D28, // Directive
    0xFFE36209, // Register
    0xFF795E26, // Condition
    0xFF098658, // Number
    0xFFA31515, // Text
    0xFF6A737D, // Comment
    0,          // Punct — the ordinary text colour
    0,          // Name — likewise
    0xFFB3261E, // Bad
];

/// The same, against a dark page. A colour chosen for white is invisible on black.
pub const DARK: [u32; KINDS] = [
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

/// One line's spans, flattened to `start, length, kind` triples.
///
/// Flat because it crosses a JNI boundary and a C ABI, where an array of three-field structs
/// is a marshalling problem and an array of ints is not. `start` and `length` are **byte**
/// offsets into the line, which is what the assembler works in; converting them is the app's
/// job, and it is the same conversion tapping a problem already needs.
pub fn spans(line: &str) -> Vec<i32> {
    let mut out = Vec::new();
    for span in hl::spans(line) {
        out.push(span.start as i32);
        out.push(span.len as i32);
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

    /// Every kind has a colour, and the two palettes agree about which are left alone.
    #[test]
    fn both_palettes_cover_every_kind() {
        assert_eq!(LIGHT.len(), KINDS);
        assert_eq!(DARK.len(), KINDS);
        for i in 0..KINDS {
            // `Punct` and `Name` are deliberately unset on both, and nothing else is.
            assert_eq!(
                LIGHT[i] == 0,
                DARK[i] == 0,
                "the two palettes disagree about kind {i}"
            );
            if LIGHT[i] != 0 {
                assert_eq!(LIGHT[i] >> 24, 0xFF, "kind {i} is light and transparent");
                assert_eq!(DARK[i] >> 24, 0xFF, "kind {i} is dark and transparent");
            }
        }
        assert_eq!(LIGHT[kind_index(Kind::Punct)], 0);
        assert_eq!(LIGHT[kind_index(Kind::Name)], 0);
        assert_ne!(LIGHT[kind_index(Kind::Comment)], 0);
    }

    /// The triples describe the line they were given, and stay inside it.
    #[test]
    fn the_triples_stay_inside_the_line() {
        let line = "START:\tLD\tA,(IX+4)\t; go";
        let flat = spans(line);
        assert_eq!(flat.len() % 3, 0, "triples");
        assert!(!flat.is_empty());
        for chunk in flat.chunks(3) {
            let (start, len, kind) = (chunk[0] as usize, chunk[1] as usize, chunk[2] as usize);
            assert!(start + len <= line.len(), "{chunk:?} is past the end");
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

    /// An empty line is no spans rather than a panic.
    #[test]
    fn an_empty_line_is_no_spans() {
        assert!(spans("").is_empty());
    }
}
