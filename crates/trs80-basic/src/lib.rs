//! Level II BASIC: text in, tokenised image out, and back again.
//!
//! # Transcribed from the ROM, not from the documentation
//!
//! The state machine below follows CRUNCH at `1BC0–1C8F` and LIST at `2B8C–2BC4`,
//! including four things the descriptions of this format get wrong:
//!
//! - **`'` is three bytes, `3A 93 FB`** — a colon, a `REM`, and the apostrophe token.
//!   LIST recognises it by backing up over all four characters of the `:REM` it has
//!   already printed (`2B98: DEC BC` four times).
//! - **`?` tokenises to `PRINT`** (`1BE4`), so it is a legitimate input that does not
//!   survive a round trip unchanged.
//! - **`DATA` is not fully literal.** The quote and space tests come *before* the
//!   literal-mode test, so a `"` inside a `DATA` statement still opens a string.
//! - **Case folding is written back into the buffer** (`1C09: AND 5Fh / LD (HL),A`),
//!   so `abc=1` is stored as `ABC=1` — but not inside strings, `REM` or `DATA`.
//!
//! # Injecting a program is more than writing bytes
//!
//! Writing the image and setting `VARTAB` is not enough: BASIC's own edit path runs
//! `CLEAR` at `1B5Dh`, which touches ten locations including the `DATA` pointer, the
//! 26 default variable types, `FRETOP` and the stack pointer. [`Injection`] describes
//! what a caller has to do; the short version is to let the ROM do it by typing `NEW`
//! first, which costs four keystrokes against the 65 ms *per character* that typing
//! the whole program would.

#![no_std]

extern crate alloc;

#[cfg(test)]
extern crate std;

pub mod tokens;

use alloc::string::String;
use alloc::vec::Vec;
pub use tokens::{fold, Tokens, T_APOSTROPHE, T_DATA, T_ELSE, T_POWER, T_PRINT, T_REM};

/// TXTTAB: where a BASIC program starts. Read it from the machine; it moves with the
/// memory-size answer and with disk BASIC.
pub const TXTTAB: u16 = 0x40A4;
/// VARTAB: one past the end of the program.
pub const VARTAB: u16 = 0x40F9;
/// ARYTAB, derived from VARTAB by `CLEAR` (`1B83`).
pub const ARYTAB: u16 = 0x40FB;
/// STREND, likewise.
pub const STREND: u16 = 0x40FD;
/// MEMSIZ: the top of memory BASIC may use.
pub const MEMSIZ: u16 = 0x40B1;

/// Where a Level II program starts on a 16K machine with no disk system: TXTTAB's value there.
///
/// It only affects the next-line links inside an image, and `CLOAD` rebuilds those against
/// wherever the loading machine actually keeps the program (it reads [`TXTTAB`]), so this is a
/// reasonable default for writing a tape rather than a fact about any one machine.
pub const DEFAULT_TXTTAB: u16 = 0x42E9;

/// The longest line body Level II will accept.
pub const MAX_LINE_BODY: usize = 240;
/// The highest line number.
pub const MAX_LINE_NUMBER: u16 = 65529;

/// Why a program could not be tokenised or read back.
///
/// `line` is always the 1-based line of the source text; `number` is the BASIC line number
/// written at its start. The two were both called "line", one per variant, and a list mixed
/// them.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum BasicError {
    /// A line with no number. The ROM would treat it as an immediate command.
    MissingLineNumber {
        line: usize,
    },
    /// The digits as typed, which may be too many to hold in any integer.
    LineNumberTooLarge {
        line: usize,
        number: String,
    },
    LineTooLong {
        line: usize,
        number: u16,
        len: usize,
    },
    OutOfOrder {
        line: usize,
        number: u16,
        previous: u16,
    },
    Duplicate {
        line: usize,
        number: u16,
    },
    /// The image ran out before a line was complete.
    Truncated {
        at: usize,
    },
    /// A character outside ASCII, which the machine has no code for. Stored as it came, its
    /// UTF-8 bytes would be read back as keyword tokens.
    NotInCharacterSet {
        line: usize,
        character: char,
    },
}

impl core::fmt::Display for BasicError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            BasicError::MissingLineNumber { line } => {
                write!(f, "line {line}: no line number")
            }
            BasicError::LineNumberTooLarge { line, number } => write!(
                f,
                "line {line}: BASIC line number {number} is above the maximum {MAX_LINE_NUMBER}"
            ),
            BasicError::LineTooLong { line, number, len } => write!(
                f,
                "line {line}: BASIC line {number} is {len} tokenised bytes, over the \
                 {MAX_LINE_BODY}-byte maximum"
            ),
            BasicError::OutOfOrder {
                line,
                number,
                previous,
            } => write!(
                f,
                "line {line}: BASIC line {number} comes after BASIC line {previous}"
            ),
            BasicError::Duplicate { line, number } => {
                write!(f, "line {line}: BASIC line {number} appears twice")
            }
            BasicError::Truncated { at } => {
                write!(
                    f,
                    "the BASIC program ends partway through a line at byte {at}"
                )
            }
            BasicError::NotInCharacterSet { line, character } => write!(
                f,
                "line {line}: {character} (U+{:04X}) is not a character the machine has",
                *character as u32
            ),
        }
    }
}

impl core::error::Error for BasicError {}

/// One tokenised line. `body` excludes the trailing `00h`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Line {
    pub number: u16,
    pub body: Vec<u8>,
}

/// A whole program, in line-number order.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Program {
    pub lines: Vec<Line>,
}

impl Program {
    /// The exact bytes BASIC expects at `txttab`, with the next-line links resolved.
    ///
    /// Each line is `<next u16> <number u16> <body> 00`, and the program ends with a
    /// `0000` next-line pointer — which is also what `NEW` writes (`1B56`), and what
    /// `CLOAD` looks for when it counts three consecutive zeros.
    pub fn image_at(&self, txttab: u16) -> Vec<u8> {
        let mut out = Vec::new();
        let mut addr = txttab;
        for line in &self.lines {
            // Wrapping, as the address does: a line past 64K has no true link, and
            // [`Injection::prepare`] refuses a program with one before building it.
            let next = addr.wrapping_add((5 + line.body.len()) as u16);
            out.extend_from_slice(&next.to_le_bytes());
            out.extend_from_slice(&line.number.to_le_bytes());
            out.extend_from_slice(&line.body);
            out.push(0);
            addr = next;
        }
        out.extend_from_slice(&[0, 0]);
        out
    }

    /// Parse an in-memory image back into lines.
    pub fn from_image(image: &[u8]) -> Result<Program, BasicError> {
        let mut lines = Vec::new();
        let mut i = 0usize;
        loop {
            if i + 2 > image.len() {
                return Err(BasicError::Truncated { at: i });
            }
            let next = u16::from_le_bytes([image[i], image[i + 1]]);
            if next == 0 {
                return Ok(Program { lines });
            }
            if i + 4 > image.len() {
                return Err(BasicError::Truncated { at: i });
            }
            let number = u16::from_le_bytes([image[i + 2], image[i + 3]]);
            let start = i + 4;
            let end = match image[start..].iter().position(|&b| b == 0) {
                Some(n) => start + n,
                None => return Err(BasicError::Truncated { at: start }),
            };
            lines.push(Line {
                number,
                body: image[start..end].to_vec(),
            });
            i = end + 1;
        }
    }
}

/// Tokenise one line body, given the text after the line number.
///
/// This is CRUNCH. The test order matters and is the ROM's: quote, space, literal
/// mode, `?`, the `30h..3Bh` passthrough, then the table.
pub fn tokenize_body(src: &str, t: &Tokens) -> Vec<u8> {
    let s = normalise(src);
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0usize;
    let mut data_mode = false;

    while i < s.len() {
        let c = s[i];

        // A quote opens a string even inside DATA: the ROM tests it first (`1BD3`).
        if c == b'"' {
            out.push(c);
            i += 1;
            while i < s.len() {
                out.push(s[i]);
                i += 1;
                if s[i - 1] == b'"' {
                    break;
                }
            }
            continue;
        }
        if c == b' ' {
            out.push(c);
            i += 1;
            continue;
        }
        if data_mode {
            // Literal until a colon ends the DATA statement.
            if c == b':' {
                data_mode = false;
            }
            out.push(c);
            i += 1;
            continue;
        }
        if c == b'?' {
            out.push(T_PRINT);
            i += 1;
            continue;
        }
        // Digits, ':' and ';' never reach the keyword table (`1BEB`).
        if (0x30..=0x3B).contains(&c) {
            out.push(c);
            i += 1;
            continue;
        }

        match t.match_at(&s, i) {
            Some((token, used)) => {
                i += used;
                match token {
                    T_ELSE => out.extend_from_slice(&[b':', T_ELSE]),
                    T_APOSTROPHE => {
                        // Three bytes, then the rest of the line verbatim.
                        out.extend_from_slice(&[b':', T_REM, T_APOSTROPHE]);
                        out.extend_from_slice(&s[i..]);
                        return out;
                    }
                    T_REM => {
                        out.push(T_REM);
                        out.extend_from_slice(&s[i..]);
                        return out;
                    }
                    T_DATA => {
                        out.push(T_DATA);
                        data_mode = true;
                    }
                    other => out.push(other),
                }
            }
            None => {
                // No keyword: the folded character is stored, which is why `abc=1`
                // comes back as `ABC=1`.
                out.push(fold(c));
                i += 1;
            }
        }
    }
    out
}

/// Accept `^` for exponentiation by turning it into the byte the ROM's table holds.
fn normalise(src: &str) -> Vec<u8> {
    src.bytes()
        .map(|c| if c == b'^' { tokens::POWER_BYTE } else { c })
        .collect()
}

/// Tokenise a whole program.
pub fn tokenize(src: &str, t: &Tokens) -> Result<Program, Vec<BasicError>> {
    let mut lines = Vec::new();
    let mut errors = Vec::new();
    let mut previous: Option<u16> = None;

    // A byte-order mark is how some editors start a file, not part of line 1.
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    for (n, raw) in src.lines().enumerate() {
        let line = raw.trim_end_matches(['\r', ' ']);
        if line.trim().is_empty() {
            continue;
        }
        // The tokeniser works on bytes, so a character beyond ASCII would go in as the
        // keyword tokens its UTF-8 bytes happen to be: a smart quote as COS, END and LINE.
        if let Some(character) = line.chars().find(|c| !c.is_ascii()) {
            errors.push(BasicError::NotInCharacterSet {
                line: n + 1,
                character,
            });
            continue;
        }
        let digits = line.len() - line.trim_start().len();
        let rest = &line[digits..];
        let ndigits = rest.bytes().take_while(|c| c.is_ascii_digit()).count();
        if ndigits == 0 {
            errors.push(BasicError::MissingLineNumber { line: n + 1 });
            continue;
        }
        // Parsed as u16 and checked against the maximum, so a number too long for any
        // integer is refused by what was typed rather than as u32::MAX.
        let number = match rest[..ndigits].parse::<u16>() {
            Ok(number) if number <= MAX_LINE_NUMBER => number,
            _ => {
                errors.push(BasicError::LineNumberTooLarge {
                    line: n + 1,
                    number: String::from(&rest[..ndigits]),
                });
                continue;
            }
        };
        match previous {
            Some(p) if number == p => errors.push(BasicError::Duplicate {
                line: n + 1,
                number,
            }),
            Some(p) if number < p => errors.push(BasicError::OutOfOrder {
                line: n + 1,
                number,
                previous: p,
            }),
            _ => {}
        }
        previous = Some(number);

        // A single space after the line number is conventional and not part of the
        // body; anything more is the user's and is preserved.
        let body_text = rest[ndigits..]
            .strip_prefix(' ')
            .unwrap_or(&rest[ndigits..]);
        let body = tokenize_body(body_text, t);
        if body.len() > MAX_LINE_BODY {
            errors.push(BasicError::LineTooLong {
                line: n + 1,
                number,
                len: body.len(),
            });
            continue;
        }
        lines.push(Line { number, body });
    }

    if errors.is_empty() {
        Ok(Program { lines })
    } else {
        Err(errors)
    }
}

/// Expand one tokenised body back to text, as LIST does.
pub fn detokenize_body(body: &[u8], t: &Tokens) -> String {
    let mut out = String::with_capacity(body.len() * 2);
    for &b in body {
        if b < 0x80 {
            // 5Bh is the up arrow in this character set, which is what `^` tokenises to
            // inside a string, a REM or DATA as well as the operator. LIST shows it as `^`,
            // and so does this: it came back as `[`.
            out.push(if b == 0x5B { '^' } else { b as char });
            continue;
        }
        match b {
            // LIST has already emitted ":REM"; back over all four characters.
            T_APOSTROPHE => {
                for _ in 0..4 {
                    out.pop();
                }
                out.push('\'');
            }
            // Likewise the colon CRUNCH inserted before ELSE.
            T_ELSE => {
                out.pop();
                out.push_str("ELSE");
            }
            _ => match t.keyword(b) {
                // Show exponentiation as `^`; the stored byte is the up-arrow glyph.
                Some(_) if b == T_POWER => out.push('^'),
                Some(k) => out.push_str(k),
                // Not a token this ROM knows. Show it rather than panicking: this
                // function gets pointed at arbitrary RAM.
                None => {
                    out.push_str("\\x");
                    out.push(hex(b >> 4));
                    out.push(hex(b & 0xF));
                }
            },
        }
    }
    out
}

fn hex(n: u8) -> char {
    char::from_digit(n as u32, 16)
        .unwrap_or('?')
        .to_ascii_uppercase()
}

/// Expand a whole program.
pub fn detokenize(p: &Program, t: &Tokens) -> String {
    let mut out = String::new();
    for line in &p.lines {
        out.push_str(itoa(line.number).as_str());
        out.push(' ');
        out.push_str(&detokenize_body(&line.body, t));
        out.push('\n');
    }
    out
}

fn itoa(mut n: u16) -> String {
    if n == 0 {
        return String::from("0");
    }
    let mut buf = [0u8; 5];
    let mut i = buf.len();
    while n > 0 {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    String::from_utf8_lossy(&buf[i..]).into_owned()
}

/// What a caller must do to put a program into a live machine.
///
/// Writing the image and setting `VARTAB` is necessary but not sufficient: `CLEAR`
/// at `1B5Dh` also resets the `DATA` pointer, the 26 default variable types, `FRETOP`
/// and the stack. Rather than replicate a version-specific list — two entries of
/// which are easy to get subtly wrong in ways that surface hours later as a corrupted
/// string heap — let the ROM do it, then fix up only the three pointers that move
/// with program size.
pub struct Injection {
    pub txttab: u16,
    pub image: Vec<u8>,
}

impl Injection {
    /// Prepare an injection, checking it will fit below `memsiz`.
    ///
    /// `slack` is room left for the stack and string space; BASIC needs somewhere to
    /// run, and a program that exactly fills memory will fail in confusing ways.
    pub fn prepare(p: &Program, txttab: u16, memsiz: u16, slack: u16) -> Result<Injection, TooBig> {
        // Measured before the image is built: a line too long for its 16-bit link cannot be
        // linked at all, and building it first overflowed the link's arithmetic.
        let size = p.lines.iter().map(|l| 5 + l.body.len() as u64).sum::<u64>() + 2;
        let end = u64::from(txttab) + size;
        if end + u64::from(slack) > u64::from(memsiz) {
            return Err(TooBig {
                end: u32::try_from(end).unwrap_or(u32::MAX),
                slack,
                memsiz,
            });
        }
        let image = p.image_at(txttab);
        Ok(Injection { txttab, image })
    }

    /// The value `VARTAB`, `ARYTAB` and `STREND` should all take.
    pub fn vartab(&self) -> u16 {
        self.txttab.wrapping_add(self.image.len() as u16)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TooBig {
    /// Where the program would end: the byte after its terminator.
    pub end: u32,
    /// The room it needs above that, for the stack and strings.
    pub slack: u16,
    /// BASIC's top of memory, which the MEM SIZE answer can lower: not the machine's memory.
    pub memsiz: u16,
}

impl core::fmt::Display for TooBig {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "the program ends at 0x{:04X} and BASIC needs {} bytes above it for the stack and \
             strings, but its memory top (MEMSIZ) is 0x{:04X}",
            self.end, self.slack, self.memsiz
        )
    }
}

impl core::error::Error for TooBig {}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line longer than its 16-bit link can span is refused as too big, not linked: the
    /// link's arithmetic overflowed and panicked for a body a few bytes short of 64K.
    #[test]
    fn a_line_too_long_to_link_is_too_big_rather_than_a_panic() {
        let p = Program {
            lines: vec![Line {
                number: 10,
                body: vec![b' '; 65_533],
            }],
        };
        assert!(Injection::prepare(&p, 0x42E9, 0xFFFF, 0).is_err());
    }
    use alloc::string::ToString;
    use alloc::vec;

    fn tk() -> Tokens {
        Tokens::level2()
    }

    #[test]
    fn a_simple_line_tokenises() {
        // PRINT is B2h; the string is stored verbatim.
        assert_eq!(
            tokenize_body("PRINT\"HI\"", &tk()),
            vec![0xB2, b'"', b'H', b'I', b'"']
        );
    }

    #[test]
    fn a_question_mark_becomes_print() {
        assert_eq!(tokenize_body("?X", &tk()), vec![0xB2, b'X']);
    }

    #[test]
    fn lowercase_is_folded_except_where_it_is_not() {
        assert_eq!(
            tokenize_body("abc=1", &tk()),
            vec![b'A', b'B', b'C', 0xD5, b'1']
        );
        // Inside a string, case survives.
        let s = tokenize_body("PRINT\"hi\"", &tk());
        assert_eq!(&s[1..], b"\"hi\"");
        // And inside REM.
        let r = tokenize_body("REM hello", &tk());
        assert_eq!(&r[1..], b" hello");
    }

    #[test]
    fn an_apostrophe_comment_is_three_bytes() {
        let out = tokenize_body("'note", &tk());
        assert_eq!(&out[..3], &[0x3A, 0x93, 0xFB]);
        assert_eq!(&out[3..], b"note");
    }

    #[test]
    fn else_gets_a_leading_colon() {
        let out = tokenize_body("IF X THEN 10 ELSE 20", &tk());
        // ...THEN 10 <space> : ELSE...
        let pos = out.iter().position(|&b| b == T_ELSE).unwrap();
        assert_eq!(out[pos - 1], b':');
    }

    #[test]
    fn data_is_literal_until_a_colon() {
        let out = tokenize_body("DATA end,for:PRINT", &tk());
        assert_eq!(out[0], T_DATA);
        // `end` and `for` are keywords but are stored as text, and their case
        // survives because the fold never runs in literal mode.
        let text = String::from_utf8_lossy(&out[1..]);
        assert!(text.starts_with(" end,for:"), "{text}");
        assert_eq!(
            *out.last().unwrap(),
            T_PRINT,
            "PRINT after the colon is a token"
        );
    }

    /// The quote test comes before the literal-mode test, so a string inside DATA
    /// still behaves like a string.
    #[test]
    fn a_quote_inside_data_still_opens_a_string() {
        let out = tokenize_body("DATA \"X:Y\",1", &tk());
        let text = String::from_utf8_lossy(&out[1..]);
        assert_eq!(text, " \"X:Y\",1");
    }

    #[test]
    fn rem_swallows_the_rest_of_the_line() {
        let out = tokenize_body("REM GOTO 10", &tk());
        assert_eq!(out[0], T_REM);
        assert_eq!(&out[1..], b" GOTO 10");
    }

    #[test]
    fn a_keyword_inside_a_variable_name_is_still_a_keyword() {
        // FOREST tokenises as FOR followed by EST — a genuine Level II gotcha.
        assert_eq!(
            tokenize_body("FOREST=1", &tk()),
            vec![0x81, b'E', b'S', b'T', 0xD5, b'1']
        );
    }

    /// A file saved with a byte-order mark tokenises, and a character the machine does not
    /// have is refused rather than stored as keyword tokens.
    ///
    /// The tokeniser works on bytes. A leading U+FEFF was not trimmed, so line 1 had "no
    /// line number"; and a smart quote never opened a string, so its three UTF-8 bytes went
    /// in as COS, END and LINE, while `café` stored C3 A9, which BASIC lists as ERR and NAME.
    #[test]
    fn a_bom_is_skipped_and_characters_the_machine_lacks_are_refused() {
        let p = tokenize("\u{feff}10 END\n", &tk()).expect("a BOM-prefixed program tokenises");
        assert_eq!(p.lines[0].number, 10);

        for (src, ch) in [
            ("10 PRINT \u{201c}HI\u{201d}\n", '\u{201c}'),
            ("10 PRINT \"caf\u{e9}\"\n", '\u{e9}'),
        ] {
            let errs = tokenize(src, &tk()).expect_err("refused");
            assert_eq!(
                errs,
                vec![BasicError::NotInCharacterSet {
                    line: 1,
                    character: ch
                }]
            );
            let said = errs[0].to_string();
            assert!(said.starts_with("line 1:") && said.contains(ch), "{said}");
        }
    }

    #[test]
    fn exponentiation_accepts_caret_and_lists_as_caret() {
        let out = tokenize_body("A=2^3", &tk());
        assert!(out.contains(&T_POWER), "{out:?}");
        assert_eq!(detokenize_body(&out, &tk()), "A=2^3");
    }

    #[test]
    fn tab_is_one_token_including_its_paren() {
        let out = tokenize_body("PRINT TAB(10)X", &tk());
        assert_eq!(out[0], T_PRINT);
        assert!(out.contains(&0xBC));
        assert_eq!(detokenize_body(&out, &tk()), "PRINT TAB(10)X");
    }

    #[test]
    fn text_survives_a_round_trip() {
        let t = tk();
        for src in [
            "PRINT\"HELLO\":GOTO 10",
            "FOR I=1 TO 10 STEP 2:NEXT I",
            "IF A>B THEN 100 ELSE 200",
            "'a comment",
            "REM another",
            "DATA 1,2,3:PRINT",
            "A$=LEFT$(B$,3)+MID$(C$,2,4)",
            "POKE 16526,0:X=USR(0)",
            // `^` inside a string and a REM is the same byte as the operator, the up arrow,
            // and comes back as `^`, as LIST shows it. It came back as `[`.
            "PRINT\"2^3\":REM A^B",
        ] {
            let body = tokenize_body(src, &t);
            assert_eq!(detokenize_body(&body, &t), src, "round trip of {src:?}");
        }
    }

    #[test]
    fn the_image_links_lines_together() {
        let p = tokenize("10 PRINT\"A\"\n20 END\n", &tk()).unwrap();
        let image = p.image_at(0x42E9);
        // First line: next pointer, number 10, body, terminator.
        let next = u16::from_le_bytes([image[0], image[1]]);
        assert_eq!(u16::from_le_bytes([image[2], image[3]]), 10);
        assert_eq!(next, 0x42E9 + 5 + p.lines[0].body.len() as u16);
        // The program ends with a null next-line pointer.
        assert_eq!(&image[image.len() - 2..], &[0, 0]);
        assert_eq!(Program::from_image(&image).unwrap(), p);
    }

    #[test]
    fn an_empty_program_is_just_the_terminator() {
        let p = Program::default();
        assert_eq!(p.image_at(0x42E9), vec![0, 0]);
    }

    #[test]
    fn errors_are_reported_rather_than_guessed_at() {
        let t = tk();
        assert!(matches!(
            tokenize("PRINT 1\n", &t).unwrap_err()[0],
            BasicError::MissingLineNumber { .. }
        ));
        assert!(matches!(
            tokenize("70000 END\n", &t).unwrap_err()[0],
            BasicError::LineNumberTooLarge { .. }
        ));
        assert!(matches!(
            tokenize("20 END\n10 END\n", &t).unwrap_err()[0],
            BasicError::OutOfOrder { .. }
        ));
        let long = alloc::format!("10 REM {}\n", "X".repeat(300));
        assert!(matches!(
            tokenize(&long, &t).unwrap_err()[0],
            BasicError::LineTooLong { .. }
        ));
    }

    /// Every error says which line of the source it is about, and calls the number at its
    /// start the BASIC line. Some said one and some the other, both as "line", so a joined
    /// list read "line 3: no line number; line 30 comes after 40". A number too large to
    /// parse was shown as 4294967295.
    #[test]
    fn errors_name_the_source_line_and_the_basic_line() {
        let t = tk();
        let said = |src: &str| tokenize(src, &t).unwrap_err()[0].to_string();
        let order = said("20 END\n10 END\n");
        assert!(order.starts_with("line 2: BASIC line 10"), "{order}");
        let twice = said("10 END\n10 END\n");
        assert!(twice.starts_with("line 2: BASIC line 10"), "{twice}");
        let long = said(&alloc::format!("\n10 REM {}\n", "X".repeat(300)));
        assert!(long.starts_with("line 2: BASIC line 10"), "{long}");
        assert!(long.contains("tokenised bytes"), "{long}");
        let huge = said("99999999999 END\n");
        assert!(huge.contains("99999999999"), "{huge}");
        assert!(!huge.contains("4294967295"), "{huge}");
        let cut = Program::from_image(&[0x05, 0x43]).unwrap_err().to_string();
        assert!(cut.contains("BASIC program"), "{cut}");
    }

    #[test]
    fn a_program_that_does_not_fit_is_refused() {
        let p = tokenize("10 REM SOMETHING\n", &tk()).unwrap();
        assert!(Injection::prepare(&p, 0x42E9, 0x7FFF, 512).is_ok());
        // A 4K machine with the program pushed to the top of memory.
        assert!(Injection::prepare(&p, 0x4F00, 0x4FFF, 512).is_err());
    }

    /// A program too big says where it ends, the room above it BASIC is given, and that the
    /// top is BASIC's MEMSIZ, which the MEM SIZE answer lowers. It said "this machine has",
    /// and folded the 512 bytes for the stack and strings in without a word.
    #[test]
    fn too_big_says_where_it_ends_and_what_the_top_is() {
        let p = tokenize("10 REM SOMETHING\n", &tk()).unwrap();
        let said = Injection::prepare(&p, 0x4F00, 0x4FFF, 512)
            .err()
            .unwrap()
            .to_string();
        assert_eq!(
            said,
            "the program ends at 0x4F12 and BASIC needs 512 bytes above it for the stack \
             and strings, but its memory top (MEMSIZ) is 0x4FFF"
        );
    }

    #[test]
    fn vartab_lands_past_the_terminator() {
        let p = tokenize("10 END\n", &tk()).unwrap();
        let inj = Injection::prepare(&p, 0x42E9, 0x7FFF, 512).unwrap();
        assert_eq!(inj.vartab(), 0x42E9 + inj.image.len() as u16);
    }

    #[test]
    fn arbitrary_ram_does_not_panic_the_detokenizer() {
        let t = tk();
        let junk: Vec<u8> = (0..=255u8).collect();
        let text = detokenize_body(&junk, &t);
        assert!(!text.is_empty());
    }
}
