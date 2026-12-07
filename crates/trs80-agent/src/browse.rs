//! Reading memory: a page of it, what a byte might mean, and where a value is.
//!
//! Designed once here so that three front ends draw and do not decide. Before this there were
//! four hex dumpers — [`encode::hex_dump`](crate::encode::hex_dump), the desktop window's use of
//! it, and a hand-rolled one each in Kotlin and Swift — and the two mobile copies decided the
//! character column with `c >= 0x20 && c <= 0x7E`, so a block-graphics byte printed as `.` where
//! the machine would have drawn a shape.
//!
//! Takes a `peek` closure rather than a session, exactly as
//! [`encode::disassemble`](crate::encode::disassemble) does, so every test here runs against a
//! plain array with no machine thread and no mailbox.
//!
//! **Read-only.** `Machine::poke` exists and the agent exposes it, so editing is a later decision
//! rather than a missing capability — and an editable hex grid is a caret, an undo stack and a
//! half-typed-nibble state on three platforms, where a slip corrupts a running program with no
//! error message.

use serde::{Deserialize, Serialize};
use trs80_core::region;
use trs80_core::video::{code_to_char, TextEncoding};

/// One line of a dump: the address, the bytes, and what the machine would show for them.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Row {
    pub addr: u16,
    pub bytes: Vec<u8>,
    /// The same bytes as characters, in the machine's own set.
    pub text: String,
}

/// A page of memory, and what the cursor's address reads as.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Page {
    pub at: u16,
    pub rows: Vec<Row>,
    pub values: Values,
}

/// The bytes at one address, read every way somebody might mean them.
///
/// Typed fields *and* a rendered sentence, which is the pattern
/// [`Placement`](crate::asm::Placement) already sets in this crate: a phone can format an integer
/// perfectly well, and a shared sentence is what stops three platforms inventing three layouts for
/// the same eight numbers.
///
/// Hex, decimal and binary all at once rather than behind a radix toggle. A toggle is a mode you
/// have to check before you can read a number.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Values {
    pub addr: u16,
    pub byte: u8,
    pub signed_byte: i8,
    /// Little-endian: the Z80's own order, and what `LD HL,(nn)` reads.
    pub word_le: u16,
    pub signed_word_le: i16,
    /// Big-endian too, because a table written by hand often is.
    pub word_be: u16,
    pub signed_word_be: i16,
    /// The byte as the machine would display it.
    pub ch: char,
    /// What the little-endian word points at, if it is taken as an address.
    ///
    /// Owned rather than borrowed from the region's own description: this record is decoded from
    /// JSON on both phones, and a borrowed lifetime cannot survive that.
    pub points_at: String,
    /// One line naming all of it, for a front end that would rather print than lay out.
    pub note: String,
}

impl Values {
    fn of(addr: u16, ram_top: u16, peek: &impl Fn(u16) -> u8) -> Values {
        let lo = peek(addr);
        let hi = peek(addr.wrapping_add(1));
        let word_le = u16::from_le_bytes([lo, hi]);
        let word_be = u16::from_be_bytes([lo, hi]);
        let ch = code_to_char(lo, TextEncoding::Ascii);
        let points_at = region(word_le, ram_top).describe().to_owned();
        let note = format!(
            "{addr:04X}: {lo:02X} = {lo} / {} signed, {lo:08b}, '{ch}'; \
             word {word_le:04X} = {word_le} / {} signed (big-endian {word_be:04X})",
            lo as i8, word_le as i16
        );
        Values {
            addr,
            byte: lo,
            signed_byte: lo as i8,
            word_le,
            signed_word_le: word_le as i16,
            word_be,
            signed_word_be: word_be as i16,
            ch,
            points_at,
            note,
        }
    }
}

/// What to look for.
///
/// One type, because Find is one field on three front ends and a search box that behaves
/// differently on each is worse than no search box.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Needle {
    Bytes(Vec<u8>),
    /// Text in the machine's **display codes**, compared through [`code_to_char`] rather than
    /// against ASCII.
    ///
    /// That is what makes searching for `SCORE` find it on the screen and in a message table, and
    /// what finds the arrows at `5B`-`5F` that an ASCII search cannot. Comparing forwards through
    /// the same function the video code uses also means there is no reverse table to keep in step.
    Text {
        text: String,
        ignore_case: bool,
    },
    /// A 16-bit value, little-endian — how an address is stored.
    Word(u16),
}

impl Needle {
    /// One syntax for all three front ends.
    ///
    /// `"SCORE"` in quotes is text; a leading `=` is a 16-bit word in hex (`=7D00`, or the marked
    /// spellings [`parse_addr`](crate::encode::parse_addr) takes, such as `=7D00h`); anything else
    /// is hex bytes (`3E 05`).
    /// Quotes are the marker rather than a mode, because `FADE` is a legitimate pair of bytes and
    /// a legitimate thing to look for as text.
    pub fn parse(s: &str) -> Option<Needle> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        if let Some(rest) = s.strip_prefix('"') {
            let text = rest.strip_suffix('"').unwrap_or(rest);
            if text.is_empty() {
                return None;
            }
            return Some(Needle::Text {
                text: text.to_owned(),
                ignore_case: true,
            });
        }
        if let Some(rest) = s.strip_prefix('=') {
            // Bare digits are hex, like every byte and address beside this field. They used to go
            // to `parse_addr` first, which reads a bare number as decimal whenever it can — so
            // `=7D00` found 7D00h, because it is not decimal, while `=1234` quietly looked for
            // 04D2h. The marked spellings (`0x1234`, `$1234`, `1234h`) still work, through
            // `parse_addr`. More than sixteen bits is refused rather than cut down to some.
            return parse_hex_addr(rest).map(Needle::Word);
        }
        crate::encode::parse_hex(s)
            .filter(|b| !b.is_empty())
            .map(Needle::Bytes)
    }

    /// How many bytes a match covers.
    pub fn len(&self) -> usize {
        match self {
            Needle::Bytes(b) => b.len(),
            Needle::Text { text, .. } => text.chars().count(),
            Needle::Word(_) => 2,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn matches_at(&self, addr: u16, peek: &impl Fn(u16) -> u8) -> bool {
        match self {
            Needle::Bytes(want) => want
                .iter()
                .enumerate()
                .all(|(i, &b)| peek(addr.wrapping_add(i as u16)) == b),
            Needle::Word(w) => {
                let [lo, hi] = w.to_le_bytes();
                peek(addr) == lo && peek(addr.wrapping_add(1)) == hi
            }
            Needle::Text { text, ignore_case } => text.chars().enumerate().all(|(i, want)| {
                let got = code_to_char(peek(addr.wrapping_add(i as u16)), TextEncoding::Ascii);
                if *ignore_case {
                    got.eq_ignore_ascii_case(&want)
                } else {
                    got == want
                }
            }),
        }
    }
}

/// A page of memory starting at `at`, `rows` lines of `width` bytes.
pub fn page(at: u16, rows: u16, width: u16, ram_top: u16, peek: impl Fn(u16) -> u8) -> Page {
    let width = width.max(1);
    let mut out = Vec::with_capacity(rows as usize);
    for r in 0..rows {
        let base = at.wrapping_add(r.wrapping_mul(width));
        let bytes: Vec<u8> = (0..width).map(|i| peek(base.wrapping_add(i))).collect();
        let text = bytes
            .iter()
            .map(|&b| code_to_char(b, TextEncoding::Ascii))
            .collect();
        out.push(Row {
            addr: base,
            bytes,
            text,
        });
    }
    Page {
        at,
        rows: out,
        values: Values::of(at, ram_top, &peek),
    }
}

/// What the bytes at one address read as.
pub fn values(at: u16, ram_top: u16, peek: impl Fn(u16) -> u8) -> Values {
    Values::of(at, ram_top, &peek)
}

/// Every match from `from` to `to` inclusive, up to `limit` of them.
///
/// A linear scan, because the space is 64 KB: an index would be more code, more state to
/// invalidate on every write, and slower to build than the scan it replaced.
///
/// `limit` exists because the honest answer to "find 00" is tens of thousands of addresses, and a
/// front end that asked for all of them would be handed a list nobody can read.
pub fn find(
    needle: &Needle,
    from: u16,
    to: u16,
    limit: usize,
    peek: impl Fn(u16) -> u8,
) -> Vec<u16> {
    let mut hits = Vec::new();
    if needle.is_empty() || limit == 0 {
        return hits;
    }
    let mut addr = from;
    loop {
        if needle.matches_at(addr, &peek) {
            hits.push(addr);
            if hits.len() >= limit {
                break;
            }
        }
        if addr == to {
            break;
        }
        addr = addr.wrapping_add(1);
        // A `from` above `to` would otherwise walk the whole space and come back; stopping when
        // the scan returns to where it began is what makes the range honest either way.
        if addr == from {
            break;
        }
    }
    hits
}

/// The next match at or after `from`, wrapping the address space exactly once.
///
/// Find-again: a search box that stops at `FFFF` makes the reader start over by hand.
pub fn find_next(needle: &Needle, from: u16, peek: impl Fn(u16) -> u8) -> Option<u16> {
    if needle.is_empty() {
        return None;
    }
    let mut addr = from;
    loop {
        if needle.matches_at(addr, &peek) {
            return Some(addr);
        }
        addr = addr.wrapping_add(1);
        if addr == from {
            return None;
        }
    }
}

/// An address as a person debugging types one, beside readouts that are all bare hex: bare hex,
/// because that is what anybody copying one back will type, or marked `0x`, `$`, `&H` or `h`.
/// [`parse_addr`](crate::encode::parse_addr) is the model's rule, and reads a bare `1234` as
/// decimal. More than sixteen bits is refused rather than cut down to some.
///
/// Every address field a person types into uses this: the desktop's debugger, memory browser
/// and Run from, and a memory search's `=` word.
pub fn parse_hex_addr(s: &str) -> Option<u16> {
    let s = s.trim();
    let lower = s.to_ascii_lowercase();
    let digits = lower
        .strip_prefix("0x")
        .or_else(|| lower.strip_prefix("&h"))
        .or_else(|| lower.strip_prefix('$'))
        .or_else(|| lower.strip_suffix('h'))
        .unwrap_or(&lower);
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u16::from_str_radix(digits, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const K16: u16 = 0x7FFF;

    /// An address typed by a person is hex, however it is spelled.
    ///
    /// Bare hex is the case that matters: every address the windows show is bare hex, so it is
    /// what anybody copying one back will type.
    #[test]
    fn an_address_typed_here_is_hex_however_it_is_spelled() {
        for typed in [
            "7D00", "7d00", "0x7D00", "0X7D00", "$7D00", "7D00h", "7D00H", "&H7D00",
        ] {
            assert_eq!(parse_hex_addr(typed), Some(0x7D00), "{typed}");
        }
        assert_eq!(parse_hex_addr(" 3C00 "), Some(0x3C00));
        assert_eq!(parse_hex_addr(""), None);
        assert_eq!(parse_hex_addr("0x"), None);
        assert_eq!(parse_hex_addr("10000"), None, "past the top of the space");
        assert_eq!(parse_hex_addr("zz"), None);
        assert_eq!(parse_hex_addr("+7D00"), None, "only digits");
    }

    /// A machine's worth of memory that a test can write to and a closure can read.
    fn memory() -> Vec<u8> {
        vec![0u8; 0x10000]
    }

    fn put(m: &mut [u8], at: u16, bytes: &[u8]) {
        m[at as usize..at as usize + bytes.len()].copy_from_slice(bytes);
    }

    fn peeker(m: &[u8]) -> impl Fn(u16) -> u8 + '_ {
        move |a: u16| m[a as usize]
    }

    /// The values at an address are every reading of the same two bytes.
    #[test]
    fn one_address_reads_as_every_type_it_might_be() {
        let mut m = memory();
        // FE is 254 unsigned and -2 signed; the word is 7DFE little-endian, FE7D big-endian.
        put(&mut m, 0x4000, &[0xFE, 0x7D]);

        let v = values(0x4000, K16, peeker(&m));
        assert_eq!(v.byte, 0xFE);
        assert_eq!(v.signed_byte, -2);
        assert_eq!(v.word_le, 0x7DFE);
        assert_eq!(v.signed_word_le, 0x7DFE_u16 as i16);
        assert_eq!(v.word_be, 0xFE7D);
        assert_eq!(v.signed_word_be, -387);
        // 7DFE is inside a 16K machine's RAM, so that is what the word points at.
        assert!(v.points_at.contains("RAM"), "{}", v.points_at);
        assert!(v.note.contains("-2 signed"), "{}", v.note);
        assert!(v.note.contains("11111110"), "binary too: {}", v.note);
    }

    /// A 16-bit signed value at the top of RAM reads as negative, which is the case the request
    /// named: `FFFE` is 65,534 and also -2, and which one is meant is the reader's business.
    #[test]
    fn a_word_reads_both_ways_at_once() {
        let mut m = memory();
        put(&mut m, 0x5000, &[0xFE, 0xFF]);
        let v = values(0x5000, K16, peeker(&m));
        assert_eq!(v.word_le, 0xFFFE);
        assert_eq!(v.signed_word_le, -2);
    }

    /// The character column shows what the machine would draw, not what ASCII would.
    ///
    /// The two mobile dumps decided this with `c >= 0x20 && c <= 0x7E`, so every graphics byte
    /// printed as a full stop — and `5B`, which the ROM's own key table returns for the up arrow,
    /// printed as `[`.
    #[test]
    fn the_character_column_is_the_machines_own_set() {
        let mut m = memory();
        put(&mut m, 0x3C00, &[b'H', b'I', 0x5B, 0x80]);
        let p = page(0x3C00, 1, 4, K16, peeker(&m));
        let text = &p.rows[0].text;

        assert!(text.starts_with("HI"), "letters are letters: {text}");
        // In the ASCII encoding the up arrow is `^` rather than a character no font may have.
        assert_eq!(
            text.chars().nth(2),
            Some('^'),
            "the up arrow, not a bracket"
        );
        // And a graphics byte is a graphics byte, not a full stop.
        assert_ne!(
            text.chars().nth(3),
            Some('.'),
            "a block must not read as nothing"
        );
    }

    /// A page is laid out as asked, and wraps at the top of the space rather than panicking.
    #[test]
    fn a_page_is_laid_out_as_asked_and_wraps_at_the_top() {
        let mut m = memory();
        put(&mut m, 0xFFFE, &[0x11, 0x22]);
        put(&mut m, 0x0000, &[0x33, 0x44]);

        let p = page(0xFFFE, 2, 2, K16, peeker(&m));
        assert_eq!(p.rows.len(), 2);
        assert_eq!(p.rows[0].addr, 0xFFFE);
        assert_eq!(p.rows[0].bytes, vec![0x11, 0x22]);
        assert_eq!(p.rows[1].addr, 0x0000, "the row after FFFF is 0000");
        assert_eq!(p.rows[1].bytes, vec![0x33, 0x44]);
    }

    /// Bytes, text and a word are all found, each by the syntax that names it.
    #[test]
    fn every_kind_of_needle_finds_its_own() {
        let mut m = memory();
        put(&mut m, 0x6000, &[0x3E, 0x05]); // LD A,5
        put(&mut m, 0x6100, b"SCORE");
        put(&mut m, 0x6200, &[0x00, 0x7D]); // the word 7D00, little-endian

        let peek = peeker(&m);
        let bytes = Needle::parse("3E 05").expect("hex bytes");
        assert_eq!(find_next(&bytes, 0, &peek), Some(0x6000));

        let text = Needle::parse("\"score\"").expect("quoted text");
        assert_eq!(
            find_next(&text, 0, &peek),
            Some(0x6100),
            "text search ignores case by default"
        );

        let word = Needle::parse("=7D00").expect("a word");
        assert_eq!(find_next(&word, 0, &peek), Some(0x6200));
        assert_eq!(word.len(), 2);
    }

    /// A word's bare digits are hex, whichever digits they happen to be.
    ///
    /// `=1234` is 1234h, as every number beside the find field is. It used to be decimal 1234 —
    /// because it *can* be read as decimal, where `=7D00` cannot — so two words that look alike
    /// searched in two different bases.
    #[test]
    fn a_word_is_hex_whatever_its_digits() {
        for spelling in ["=1234", "=1234h", "=0x1234", "=$1234", "= 1234"] {
            assert_eq!(
                Needle::parse(spelling),
                Some(Needle::Word(0x1234)),
                "{spelling}"
            );
        }
        assert_eq!(
            Needle::parse("=12345"),
            None,
            "seventeen bits is not a word"
        );
    }

    /// Find-again wraps the space exactly once and then gives up.
    #[test]
    fn find_again_wraps_once_and_stops() {
        let mut m = memory();
        put(&mut m, 0x0100, &[0xAB]);
        let peek = peeker(&m);
        let n = Needle::Bytes(vec![0xAB]);

        // Starting past the only match, it comes round to it.
        assert_eq!(find_next(&n, 0x8000, &peek), Some(0x0100));
        // And a needle that is nowhere terminates rather than looping.
        assert_eq!(find_next(&Needle::Bytes(vec![0xCD, 0xEF]), 0, &peek), None);
    }

    /// A search is capped, because the honest answer can be tens of thousands of addresses.
    #[test]
    fn a_search_is_capped_rather_than_endless() {
        let m = memory(); // all zero
        let hits = find(&Needle::Bytes(vec![0x00]), 0, 0xFFFF, 32, peeker(&m));
        assert_eq!(hits.len(), 32, "capped at what was asked for");
        assert_eq!(hits[0], 0);
        assert_eq!(hits[31], 31);
    }

    /// A range that is asked for is the range that is searched.
    #[test]
    fn a_search_keeps_inside_the_range_it_was_given() {
        let mut m = memory();
        put(&mut m, 0x0050, &[0x99]);
        put(&mut m, 0x4000, &[0x99]);
        let hits = find(&Needle::Bytes(vec![0x99]), 0x1000, 0x5000, 16, peeker(&m));
        assert_eq!(hits, vec![0x4000], "the one below the range is not a hit");
    }

    /// What cannot be read as a needle is refused, rather than searched for as something else.
    #[test]
    fn nonsense_is_not_a_needle() {
        assert!(Needle::parse("").is_none());
        assert!(Needle::parse("   ").is_none());
        assert!(
            Needle::parse("\"\"").is_none(),
            "empty quotes match everything"
        );
        assert!(Needle::parse("3E 0").is_none(), "half a byte is not a byte");
        assert!(Needle::parse("=zzzz").is_none());
        // And a bare hex pair that could be read as text is read as bytes, as documented.
        assert_eq!(Needle::parse("FADE"), Some(Needle::Bytes(vec![0xFA, 0xDE])));
    }
}
