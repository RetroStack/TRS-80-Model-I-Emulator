//! The keyword table, preferably read out of the ROM being driven.
//!
//! Level II keeps its keywords at `1650h–1820h`: the first character of each has bit
//! 7 set, the rest are plain ASCII, and the table ends with an `80h` sentinel. The
//! token is the entry's index plus `80h`, which is exactly how CRUNCH counts
//! (`1BFE: LD B,7Fh`, incremented before each comparison).
//!
//! Reading it from the image means the tokeniser cannot drift from the machine it is
//! driving. The compiled-in copy below exists only so the crate works with no ROM to
//! hand, and a test asserts the two are identical.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// Where the table lives in a Level II image.
const TABLE_BASE: usize = 0x1650;
/// First token value.
pub const FIRST_TOKEN: u8 = 0x80;
/// Last token value: the apostrophe.
pub const LAST_TOKEN: u8 = 0xFB;

/// `DATA`: everything up to the next `:` is stored literally.
pub const T_DATA: u8 = 0x88;
/// `REM`: the rest of the line is stored literally.
pub const T_REM: u8 = 0x93;
/// `ELSE`: stored as `3A 95`, and LIST deletes the colon again.
pub const T_ELSE: u8 = 0x95;
/// `GOTO`. The only keyword the ROM skips blanks inside — see [`Tokens::match_at`].
pub const T_GOTO: u8 = 0x8D;
/// `PRINT`, which is also what a bare `?` tokenises to.
pub const T_PRINT: u8 = 0xB2;
/// `'`: stored as `3A 93 FB`, three bytes, and LIST backs up over all four
/// characters of the `:REM` it has already emitted.
pub const T_APOSTROPHE: u8 = 0xFB;
/// Exponentiation. The keyword byte is `5Bh` — the TRS-80's up-arrow glyph — not the
/// `5Eh` a modern reader would expect.
pub const T_POWER: u8 = 0xD1;
/// The byte the ROM stores for [`T_POWER`].
pub const POWER_BYTE: u8 = 0x5B;

/// The Level II v1.3 table, extracted from the ROM and checked against it by test.
#[rustfmt::skip]
const LEVEL2: &[(u8, &str)] = &[
    (0x80, "END"), (0x81, "FOR"), (0x82, "RESET"), (0x83, "SET"), (0x84, "CLS"), (0x85, "CMD"),
    (0x86, "RANDOM"), (0x87, "NEXT"), (0x88, "DATA"), (0x89, "INPUT"), (0x8a, "DIM"),
    (0x8b, "READ"), (0x8c, "LET"), (0x8d, "GOTO"), (0x8e, "RUN"), (0x8f, "IF"),
    (0x90, "RESTORE"), (0x91, "GOSUB"), (0x92, "RETURN"), (0x93, "REM"), (0x94, "STOP"),
    (0x95, "ELSE"), (0x96, "TRON"), (0x97, "TROFF"), (0x98, "DEFSTR"), (0x99, "DEFINT"),
    (0x9a, "DEFSNG"), (0x9b, "DEFDBL"), (0x9c, "LINE"), (0x9d, "EDIT"), (0x9e, "ERROR"),
    (0x9f, "RESUME"), (0xa0, "OUT"), (0xa1, "ON"), (0xa2, "OPEN"), (0xa3, "FIELD"),
    (0xa4, "GET"), (0xa5, "PUT"), (0xa6, "CLOSE"), (0xa7, "LOAD"), (0xa8, "MERGE"),
    (0xa9, "NAME"), (0xaa, "KILL"), (0xab, "LSET"), (0xac, "RSET"), (0xad, "SAVE"),
    (0xae, "SYSTEM"), (0xaf, "LPRINT"), (0xb0, "DEF"), (0xb1, "POKE"), (0xb2, "PRINT"),
    (0xb3, "CONT"), (0xb4, "LIST"), (0xb5, "LLIST"), (0xb6, "DELETE"), (0xb7, "AUTO"),
    (0xb8, "CLEAR"), (0xb9, "CLOAD"), (0xba, "CSAVE"), (0xbb, "NEW"), (0xbc, "TAB("),
    (0xbd, "TO"), (0xbe, "FN"), (0xbf, "USING"), (0xc0, "VARPTR"), (0xc1, "USR"),
    (0xc2, "ERL"), (0xc3, "ERR"), (0xc4, "STRING$"), (0xc5, "INSTR"), (0xc6, "POINT"),
    (0xc7, "TIME$"), (0xc8, "MEM"), (0xc9, "INKEY$"), (0xca, "THEN"), (0xcb, "NOT"),
    (0xcc, "STEP"), (0xcd, "+"), (0xce, "-"), (0xcf, "*"), (0xd0, "/"), (0xd1, "\x5B"),
    (0xd2, "AND"), (0xd3, "OR"), (0xd4, ">"), (0xd5, "="), (0xd6, "<"), (0xd7, "SGN"),
    (0xd8, "INT"), (0xd9, "ABS"), (0xda, "FRE"), (0xdb, "INP"), (0xdc, "POS"), (0xdd, "SQR"),
    (0xde, "RND"), (0xdf, "LOG"), (0xe0, "EXP"), (0xe1, "COS"), (0xe2, "SIN"), (0xe3, "TAN"),
    (0xe4, "ATN"), (0xe5, "PEEK"), (0xe6, "CVI"), (0xe7, "CVS"), (0xe8, "CVD"), (0xe9, "EOF"),
    (0xea, "LOC"), (0xeb, "LOF"), (0xec, "MKI$"), (0xed, "MKS$"), (0xee, "MKD$"),
    (0xef, "CINT"), (0xf0, "CSNG"), (0xf1, "CDBL"), (0xf2, "FIX"), (0xf3, "LEN"),
    (0xf4, "STR$"), (0xf5, "VAL"), (0xf6, "ASC"), (0xf7, "CHR$"), (0xf8, "LEFT$"),
    (0xf9, "RIGHT$"), (0xfa, "MID$"), (0xfb, "'"),
];

/// Keyword table, in the ROM's own order.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Tokens {
    /// `(token, keyword)`, ascending by token — which is also the order CRUNCH scans.
    entries: Vec<(u8, String)>,
}

impl Default for Tokens {
    fn default() -> Self {
        Tokens::level2()
    }
}

impl Tokens {
    /// The compiled-in Level II v1.3 table.
    pub fn level2() -> Tokens {
        Tokens {
            entries: LEVEL2.iter().map(|(t, k)| (*t, k.to_string())).collect(),
        }
    }

    /// The table in `rom`, or the built-in Level II one when `rom` holds none that passes
    /// [`from_rom`](Self::from_rom)'s check: what every caller with a machine's ROM wants.
    pub fn from_rom_or_level2(rom: &[u8]) -> Tokens {
        Tokens::from_rom(rom).unwrap_or_else(Tokens::level2)
    }

    /// Read the table out of a system ROM image.
    ///
    /// Returns `None` unless the result passes a sanity check, so a Level I image or
    /// a patched ROM falls back to the built-in table rather than silently producing
    /// a tokeniser that disagrees with the machine.
    pub fn from_rom(rom: &[u8]) -> Option<Tokens> {
        if rom.len() <= TABLE_BASE {
            return None;
        }
        let mut entries = Vec::new();
        let mut token = FIRST_TOKEN;
        let mut i = TABLE_BASE;
        while i < rom.len() {
            let first = rom[i];
            // A byte without bit 7 cannot start an entry, and 80h (bit 7 with an
            // empty character) is the terminator.
            if first & 0x80 == 0 || first == 0x80 {
                break;
            }
            let mut kw = String::new();
            kw.push((first & 0x7F) as char);
            i += 1;
            while i < rom.len() && rom[i] & 0x80 == 0 && rom[i] != 0 {
                kw.push(rom[i] as char);
                i += 1;
            }
            entries.push((token, kw));
            let Some(next) = token.checked_add(1) else {
                break;
            };
            token = next;
        }
        let t = Tokens { entries };
        t.plausible().then_some(t)
    }

    /// Anchors that a Level II table must satisfy.
    fn plausible(&self) -> bool {
        self.entries.len() == (LAST_TOKEN - FIRST_TOKEN + 1) as usize
            && self.keyword(0x80) == Some("END")
            && self.keyword(T_PRINT) == Some("PRINT")
            && self.keyword(0xBC) == Some("TAB(")
            && self.keyword(T_POWER).map(|k| k.as_bytes()) == Some(&[POWER_BYTE])
            && self.keyword(0xFA) == Some("MID$")
            && self.keyword(T_APOSTROPHE) == Some("'")
    }

    pub fn keyword(&self, token: u8) -> Option<&str> {
        self.entries
            .iter()
            .find(|(t, _)| *t == token)
            .map(|(_, k)| k.as_str())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (u8, &str)> {
        self.entries.iter().map(|(t, k)| (*t, k.as_str()))
    }

    /// Match a keyword at `pos`, returning `(token, characters consumed)`.
    ///
    /// This is the ROM's algorithm — a **linear scan in table order**, not a
    /// longest-match — and it gives the same answer only because no keyword is a
    /// proper prefix of a later one. That invariant is asserted by test rather than
    /// assumed, so a different ROM would be caught rather than mis-tokenised.
    ///
    /// Blanks inside a candidate are skipped **for `GOTO` and nothing else**, which is
    /// why `GO TO` tokenises as `GOTO` while `TAB (` does not tokenise as `TAB(`.
    ///
    /// The gate is explicit in the ROM at `1C23`:
    ///
    /// ```text
    /// 1C23  4F        LD C,A       ; the keyword character to match
    /// 1C24  78        LD A,B       ; the token being tried
    /// 1C25  FE 8D     CP 8Dh       ; ...is it GOTO?
    /// 1C27  20 02     JR NZ,1C2B   ; no  -> compare as-is
    /// 1C29  D7        RST 10h      ; yes -> advance past blanks
    /// ```
    ///
    /// `RST 10h` vectors to `1D78`, which skips `20h`, `09h` and `0Ah` alike, so all
    /// three count as blanks. The first keyword character is compared at `1C18`,
    /// before this loop is entered, so the skip only applies from the second onward.
    pub fn match_at(&self, src: &[u8], pos: usize) -> Option<(u8, usize)> {
        for (token, kw) in &self.entries {
            let mut i = pos;
            let mut ok = true;
            let skips_blanks = *token == T_GOTO;
            for (n, &want) in kw.as_bytes().iter().enumerate() {
                if skips_blanks && n > 0 {
                    while matches!(src.get(i), Some(b' ' | b'\t' | b'\n')) {
                        i += 1;
                    }
                }
                match src.get(i) {
                    Some(&c) if fold(c) == want => i += 1,
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                return Some((*token, i - pos));
            }
        }
        None
    }
}

/// The ROM's case fold: `AND 5Fh` applied to `61h..7Ah` only (`1C09`).
#[inline]
pub fn fold(c: u8) -> u8 {
    if c.is_ascii_lowercase() {
        c & 0x5F
    } else {
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ROM with a table gives its own; one without, a Level I image or a stub, gives the
    /// built-in Level II table. Four callers each wrote the fallback out.
    #[test]
    fn a_rom_without_a_table_falls_back_to_level_two() {
        let rom = trs80_core::Roms::embedded().system;
        assert_eq!(
            Tokens::from_rom_or_level2(&rom),
            Tokens::from_rom(&rom).unwrap()
        );
        assert_eq!(Tokens::from_rom_or_level2(&[0u8; 16]), Tokens::level2());
    }

    #[test]
    fn the_built_in_table_matches_the_rom() {
        let rom = trs80_core::Roms::embedded().system;
        let from_rom = Tokens::from_rom(&rom).expect("Level II table in the ROM");
        assert_eq!(
            from_rom,
            Tokens::level2(),
            "the compiled-in copy has drifted"
        );
        assert_eq!(from_rom.len(), 124);
    }

    /// The ROM scans the table in order and stops at the first match. That is only
    /// equivalent to longest-match because every keyword that is a prefix of another
    /// appears *after* it — `DEFSTR` before `DEF`, `ERROR` before `ERR`, `STRING$`
    /// before `STR$`. If a ROM ever violated this the scan would still be faithful,
    /// but this test would say so.
    #[test]
    fn no_keyword_is_a_prefix_of_a_later_one() {
        let t = Tokens::level2();
        let all: Vec<_> = t.iter().collect();
        for (i, (_, a)) in all.iter().enumerate() {
            for (_, b) in &all[i + 1..] {
                assert!(
                    !b.starts_with(*a),
                    "{a:?} is a prefix of the later keyword {b:?}"
                );
            }
        }
    }

    #[test]
    fn tab_needs_no_special_case_because_the_paren_is_in_the_table() {
        assert_eq!(Tokens::level2().keyword(0xBC), Some("TAB("));
    }

    #[test]
    fn exponentiation_is_stored_as_the_up_arrow_byte() {
        let t = Tokens::level2();
        assert_eq!(t.keyword(T_POWER).unwrap().as_bytes(), &[0x5B]);
    }

    #[test]
    fn a_rom_without_the_table_is_rejected_rather_than_guessed_at() {
        assert!(Tokens::from_rom(&[0u8; 0x2000]).is_none());
        assert!(Tokens::from_rom(&[]).is_none());
    }

    #[test]
    fn go_to_with_a_space_matches_goto() {
        let t = Tokens::level2();
        assert_eq!(t.match_at(b"GO TO 100", 0), Some((0x8D, 5)));
        assert_eq!(t.match_at(b"GOTO 100", 0), Some((0x8D, 4)));
        // The ROM's RST 10h treats tab and newline as blanks too.
        assert_eq!(t.match_at(b"GO\tTO 100", 0), Some((0x8D, 5)));
    }

    /// `1C25 CP 8Dh` gates the blank-skip on GOTO alone, so every other keyword must
    /// match its characters contiguously. Applying the skip to all of them made
    /// `TAB (1)` tokenise as `TAB(` — a program the machine would never produce, on
    /// the path the agent surface and the CLI both use to inject BASIC.
    #[test]
    fn only_goto_looks_through_a_blank() {
        let t = Tokens::level2();
        assert_eq!(t.match_at(b"TAB (1)", 0), None);
        assert_eq!(t.match_at(b"TAB(1)", 0), Some((0xBC, 4)));
        // GOSUB sits one table entry past GOTO, so it is the sharpest neighbour.
        assert_eq!(t.match_at(b"GO SUB 100", 0), None);
        assert_eq!(t.match_at(b"GOSUB 100", 0), Some((0x91, 5)));
        for src in [&b"P RINT"[..], b"IN PUT", b"E ND", b"TH EN", b"T O"] {
            assert_eq!(t.match_at(src, 0), None, "{:?}", core::str::from_utf8(src));
        }
    }

    #[test]
    fn lowercase_input_matches() {
        let t = Tokens::level2();
        assert_eq!(t.match_at(b"print", 0), Some((T_PRINT, 5)));
    }

    #[test]
    fn forest_is_for_followed_by_est() {
        let t = Tokens::level2();
        assert_eq!(t.match_at(b"FOREST=1", 0), Some((0x81, 3)));
    }
}
