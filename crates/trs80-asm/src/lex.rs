//! Tokens, numbers and string literals.
//!
//! # Both dialects at once, without having to guess
//!
//! EDTASM and modern assemblers differ in two places that change meaning: `$` (the
//! current program counter, or a hex prefix) and `*` (a full-line comment in column
//! one, or multiplication). Both resolve from context without needing to detect a
//! dialect at all:
//!
//! - `$` immediately followed by hex digits is a number; a bare `$` is the PC.
//! - `*` in column one starts a comment; anywhere else it multiplies.
//!
//! So a file can mix the two and still assemble to the right bytes, which is what you
//! want when the source came half from a 1980 listing and half from a modern editor.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Tok {
    /// A label, mnemonic, directive or register name.
    Ident(String),
    Num(i64),
    Str(Vec<u8>),
    Punct(char),
    /// `$` used as the current program counter.
    Here,
}

impl core::fmt::Display for Tok {
    /// What the user typed, not what the lexer called it. These reach the terminal and,
    /// through `trs80_file op:"load" kind:"asm"`, a language model — which was being
    /// handed `Punct(')')` and `Num(5)` and expected to make sense of them.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Tok::Ident(s) => write!(f, "`{s}`"),
            Tok::Num(n) => write!(f, "`{n}`"),
            Tok::Str(b) => write!(f, "the string \"{}\"", String::from_utf8_lossy(b)),
            Tok::Punct(c) => write!(f, "`{c}`"),
            Tok::Here => f.write_str("`$`"),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Spanned {
    pub tok: Tok,
    pub col: usize,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LexError {
    pub col: usize,
    pub message: String,
}

impl core::fmt::Display for LexError {
    /// The column counted from 1, as every diagnostic counts it; `col` itself is from 0.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "column {}: {}", self.col + 1, self.message)
    }
}

impl core::error::Error for LexError {}

fn err(col: usize, message: &str) -> LexError {
    LexError {
        col,
        message: String::from(message),
    }
}

/// Whether `s` is a name this assembler reads as one: a label, an `EQU` or a symbol.
pub fn is_identifier(s: &str) -> bool {
    let b = s.as_bytes();
    b.first().is_some_and(|&c| is_ident_start(c)) && b[1..].iter().all(|&c| is_ident_body(c))
}

fn is_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || matches!(c, b'_' | b'.' | b'@' | b'?')
}

fn is_ident_body(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'@' | b'?')
}

fn digit_val(c: u8) -> Option<i64> {
    match c {
        b'0'..=b'9' => Some((c - b'0') as i64),
        b'a'..=b'f' => Some((c - b'a' + 10) as i64),
        b'A'..=b'F' => Some((c - b'A' + 10) as i64),
        _ => None,
    }
}

/// Tokenise one line. Comments and trailing whitespace are dropped.
pub fn line(src: &str) -> Result<Vec<Spanned>, LexError> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;

    // A `*` or `;` in column one is a whole-line comment.
    if matches!(b.first(), Some(b'*') | Some(b';')) {
        return Ok(out);
    }

    while i < b.len() {
        let c = b[i];
        let col = i;
        match c {
            b' ' | b'\t' | b'\r' => i += 1,
            b';' => break,
            b'"' | b'\'' => {
                let quote = c;
                let mut s = Vec::new();
                i += 1;
                loop {
                    match b.get(i) {
                        None => return Err(err(col, "unterminated string")),
                        // A doubled quote is an escaped one. Backslash is deliberately
                        // *not* an escape: it is a printable TRS-80 character, and
                        // eating it would silently corrupt data.
                        Some(&q) if q == quote => {
                            if b.get(i + 1) == Some(&quote) {
                                s.push(quote);
                                i += 2;
                            } else {
                                i += 1;
                                break;
                            }
                        }
                        Some(&ch) => {
                            s.push(ch);
                            i += 1;
                        }
                    }
                }
                out.push(Spanned {
                    tok: Tok::Str(s),
                    col,
                });
            }
            b'$' => {
                let start = i + 1;
                let end = b[start..]
                    .iter()
                    .take_while(|c| c.is_ascii_hexdigit())
                    .count()
                    + start;
                if end > start {
                    let v = parse_radix(&b[start..end], 16)
                        .map_err(|bad| err(col, &number_said(bad, 16, "$")))?;
                    out.push(Spanned {
                        tok: Tok::Num(v),
                        col,
                    });
                    i = end;
                } else {
                    out.push(Spanned {
                        tok: Tok::Here,
                        col,
                    });
                    i += 1;
                }
            }
            b'%' if b.get(i + 1).is_some_and(|c| matches!(c, b'0' | b'1')) => {
                let end = i
                    + 1
                    + b[i + 1..]
                        .iter()
                        .take_while(|c| matches!(c, b'0' | b'1'))
                        .count();
                let v = parse_radix(&b[i + 1..end], 2)
                    .map_err(|bad| err(col, &number_said(bad, 2, "%")))?;
                out.push(Spanned {
                    tok: Tok::Num(v),
                    col,
                });
                i = end;
            }
            // BASIC-style &H / &B / &O, which is what `parse_addr` in the agent interface
            // already accepts, so a value pasted from there works. Any other `&` is AND.
            b'&' if amp_radix(b, i).is_some() => {
                let radix = amp_radix(b, i).unwrap_or(16);
                let start = i + 2;
                let end = start
                    + b[start..]
                        .iter()
                        .take_while(|&&c| digit_val(c).is_some_and(|d| d < radix))
                        .count();
                let v = parse_radix(&b[start..end], radix)
                    .map_err(|bad| err(col, &number_said(bad, radix, "&")))?;
                out.push(Spanned {
                    tok: Tok::Num(v),
                    col,
                });
                i = end;
            }
            c if c.is_ascii_digit() => {
                let (v, next) = number(b, i).map_err(|said| err(col, &said))?;
                out.push(Spanned {
                    tok: Tok::Num(v),
                    col,
                });
                i = next;
            }
            c if is_ident_start(c) => {
                let mut end = i;
                while end < b.len() && is_ident_body(b[end]) {
                    end += 1;
                }
                // A `'` directly after identifier characters belongs to the
                // identifier, so `EX AF,AF'` does not open a string and swallow the
                // rest of the line.
                if b.get(end) == Some(&b'\'') {
                    end += 1;
                }
                out.push(Spanned {
                    tok: Tok::Ident(String::from_utf8_lossy(&b[i..end]).into_owned()),
                    col,
                });
                i = end;
            }
            _ => {
                out.push(Spanned {
                    tok: Tok::Punct(c as char),
                    col,
                });
                i += 1;
            }
        }
    }
    Ok(out)
}

/// What a run of bytes in a line is, without saying yet what it *means*.
///
/// [`Piece`] is [`Spanned`]'s counterpart for anyone who has to put the line back on a
/// screen rather than assemble it. Three things make [`line()`] unusable for that, and all
/// three are deliberate on its part:
///
/// - **No extents.** `Spanned` has a start and no end, and the end cannot be recovered from
///   the token: `Tok::Num` has thrown the source text away — `100`, `64h` and `$40` all
///   arrive as the same `i64` — and `Tok::Str` has collapsed its doubled quotes.
/// - **No comments.** `;` breaks out of the loop and a `*` or `;` in column one returns
///   nothing at all, so the one thing most worth greying out is invisible.
/// - **No whitespace**, which a gutter and a caret both need to agree with the text about.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PieceKind {
    /// A label, mnemonic, directive, register or symbol — [`line()`] cannot tell these apart
    /// either. Which one it is is [`crate::hl`]'s question.
    Ident,
    Num,
    Str,
    Punct,
    Comment,
    Space,
    /// From where the line stopped making sense to the end of it. [`line()`] would have
    /// returned `Err` here and given up on the whole line; a screen still has to draw it.
    Bad,
}

/// A run of bytes in one line, and what kind of run it is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Piece {
    pub kind: PieceKind,
    /// 0-based byte offset, the same as [`Spanned::col`].
    pub start: usize,
    pub len: usize,
}

/// Scan one line into pieces, keeping everything — comments, whitespace and all.
///
/// Never fails. Where [`line()`] returns `Err` and abandons the line, this marks the rest of
/// it [`PieceKind::Bad`] and stops, because a text view still has to draw those bytes.
///
/// This is a second scanner beside [`line()`] rather than a refactor of it. `line` is the
/// assembler's hot path, run twice over every line of every source; widening `Spanned` to
/// carry extents and trivia would slow the thing that matters for the sake of the thing
/// that does not. The two are pinned to each other by a test instead —
/// `pieces_and_line_see_the_same_tokens` — which is the arrangement that keeps a
/// highlighter from quietly disagreeing with the compiler about where a token is.
/// The radix of a BASIC-style number at `i`, the `&`: `&H`, `&B` or `&O` with a digit of that
/// radix after the letter. Anything else is the AND operator, so `MASK&0Fh` and `3&BIT0` read
/// as written; every `&` that was not a number was refused, though `|` and `^` worked.
fn amp_radix(b: &[u8], i: usize) -> Option<i64> {
    let radix = match b.get(i + 1)?.to_ascii_uppercase() {
        b'H' => 16,
        b'B' => 2,
        b'O' => 8,
        _ => return None,
    };
    digit_val(*b.get(i + 2)?)
        .filter(|&d| d < radix)
        .map(|_| radix)
}

pub fn pieces(src: &str) -> Vec<Piece> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut push = |kind: PieceKind, start: usize, end: usize| {
        if end > start {
            out.push(Piece {
                kind,
                start,
                len: end - start,
            });
        }
    };

    // A `*` or `;` in column one is a whole-line comment — the same rule `line` applies by
    // returning no tokens for it.
    if matches!(b.first(), Some(b'*') | Some(b';')) {
        push(PieceKind::Comment, 0, b.len());
        return out;
    }

    while i < b.len() {
        let c = b[i];
        let start = i;
        match c {
            b' ' | b'\t' | b'\r' => {
                while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\r') {
                    i += 1;
                }
                push(PieceKind::Space, start, i);
            }
            b';' => {
                push(PieceKind::Comment, start, b.len());
                i = b.len();
            }
            b'"' | b'\'' => {
                let quote = c;
                i += 1;
                let mut closed = false;
                while let Some(&ch) = b.get(i) {
                    if ch != quote {
                        i += 1;
                        continue;
                    }
                    // A doubled quote is an escaped one, exactly as `line` reads it.
                    if b.get(i + 1) == Some(&quote) {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    closed = true;
                    break;
                }
                push(
                    if closed {
                        PieceKind::Str
                    } else {
                        PieceKind::Bad
                    },
                    start,
                    i,
                );
            }
            b'$' => {
                let digits = b[i + 1..]
                    .iter()
                    .take_while(|c| c.is_ascii_hexdigit())
                    .count();
                // `$` with hex after it is a number; a bare `$` is the program counter,
                // which is a value too, so both colour the same way.
                if digits > 0 && parse_radix(&b[i + 1..i + 1 + digits], 16).is_err() {
                    push(PieceKind::Bad, start, b.len());
                    return out;
                }
                i += 1 + digits;
                push(PieceKind::Num, start, i);
            }
            b'%' if b.get(i + 1).is_some_and(|c| matches!(c, b'0' | b'1')) => {
                i += 1;
                while i < b.len() && matches!(b[i], b'0' | b'1') {
                    i += 1;
                }
                if parse_radix(&b[start + 1..i], 2).is_err() {
                    push(PieceKind::Bad, start, b.len());
                    return out;
                }
                push(PieceKind::Num, start, i);
            }
            b'&' if amp_radix(b, i).is_some() => {
                let radix = amp_radix(b, i).unwrap_or(16);
                i += 2;
                while i < b.len() && digit_val(b[i]).is_some_and(|d| d < radix) {
                    i += 1;
                }
                if parse_radix(&b[start + 2..i], radix).is_err() {
                    push(PieceKind::Bad, start, b.len());
                    return out;
                }
                push(PieceKind::Num, start, i);
            }
            c if c.is_ascii_digit() => match number(b, i) {
                Ok((_, next)) => {
                    i = next;
                    push(PieceKind::Num, start, i);
                }
                Err(_) => {
                    push(PieceKind::Bad, start, b.len());
                    return out;
                }
            },
            c if is_ident_start(c) => {
                while i < b.len() && is_ident_body(b[i]) {
                    i += 1;
                }
                // A `'` straight after identifier characters belongs to the identifier, so
                // `EX AF,AF'` does not open a string and swallow the rest of the line.
                if b.get(i) == Some(&b'\'') {
                    i += 1;
                }
                push(PieceKind::Ident, start, i);
            }
            _ => {
                i += 1;
                push(PieceKind::Punct, start, i);
            }
        }
    }
    out
}

/// What is wrong with a number's digits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BadNumber {
    /// A prefix with nothing after it: `0x`.
    Empty,
    /// A digit the radix does not have: the 9 in `19Q`.
    Digit(u8),
    /// More than 64 bits.
    TooLarge,
}

/// A bad number in words. `prefix` is what came before the digits, for the empty case. All
/// three cases said `bad number`.
fn number_said(bad: BadNumber, radix: i64, prefix: &str) -> String {
    let (a, name) = match radix {
        16 => ("a", "hex"),
        8 => ("an", "octal"),
        2 => ("a", "binary"),
        _ => ("a", "decimal"),
    };
    match bad {
        BadNumber::Empty => format!("{prefix} needs {name} digits after it"),
        BadNumber::Digit(c) => format!("{} is not {a} {name} digit", c as char),
        BadNumber::TooLarge => String::from("the number is too large"),
    }
}

fn parse_radix(digits: &[u8], radix: i64) -> Result<i64, BadNumber> {
    if digits.is_empty() {
        return Err(BadNumber::Empty);
    }
    let mut v: i64 = 0;
    for &c in digits {
        let d = digit_val(c)
            .filter(|&d| d < radix)
            .ok_or(BadNumber::Digit(c))?;
        v = v
            .checked_mul(radix)
            .and_then(|v| v.checked_add(d))
            .ok_or(BadNumber::TooLarge)?;
    }
    Ok(v)
}

/// Parse a number starting at `i`, returning its value and the index after it.
///
/// A number must start with a digit, which is exactly what separates `0FFh` from a
/// label called `FFh`.
fn number(b: &[u8], i: usize) -> Result<(i64, usize), String> {
    let read = |digits: &[u8], radix: i64, prefix: &str| {
        parse_radix(digits, radix).map_err(|bad| number_said(bad, radix, prefix))
    };
    // Scan the maximal run of hex digits first and let a suffix decide the radix.
    //
    // Order matters here. Checking the `0b` prefix first would read `0B1Fh` — a
    // perfectly ordinary hex constant that appears all over the Level II ROM — as the
    // binary literal `0b1` followed by the stray identifier `Fh`.
    let end = i + b[i..].iter().take_while(|c| c.is_ascii_hexdigit()).count();
    // `0o17` and `0Q17` are the prefix form, not the octal digit 0 followed by a
    // stray 17. Neither `o` nor `q` is a hex digit, so the run above stops after the
    // leading zero and the suffix arm below would otherwise claim them — which it did,
    // silently yielding 0 and leaving the digits as a separate token.
    let octal_prefix = end == i + 1
        && b[i] == b'0'
        && matches!(
            b.get(end).map(|c| c.to_ascii_uppercase()),
            Some(b'O') | Some(b'Q')
        )
        && b.get(end + 1).is_some_and(|c| (b'0'..=b'7').contains(c));
    if !octal_prefix {
        match b.get(end).map(|c| c.to_ascii_uppercase()) {
            Some(b'H') => return read(&b[i..end], 16, "").map(|v| (v, end + 1)),
            Some(b'O') | Some(b'Q') => return read(&b[i..end], 8, "").map(|v| (v, end + 1)),
            _ => {}
        }
    }
    // No suffix, so a `0x` / `0b` / `0o` prefix may be in play.
    if b[i] == b'0' {
        match b.get(i + 1).map(|c| c.to_ascii_uppercase()) {
            Some(b'X') => {
                let e = i
                    + 2
                    + b[i + 2..]
                        .iter()
                        .take_while(|c| c.is_ascii_hexdigit())
                        .count();
                return read(&b[i + 2..e], 16, "0x").map(|v| (v, e));
            }
            Some(b'B') if b.get(i + 2).is_some_and(|c| matches!(c, b'0' | b'1')) => {
                let e = i
                    + 2
                    + b[i + 2..]
                        .iter()
                        .take_while(|c| matches!(c, b'0' | b'1'))
                        .count();
                return read(&b[i + 2..e], 2, "0b").map(|v| (v, e));
            }
            Some(b'O') | Some(b'Q') => {
                let e = i
                    + 2
                    + b[i + 2..]
                        .iter()
                        .take_while(|c| (b'0'..=b'7').contains(c))
                        .count();
                return read(&b[i + 2..e], 8, "0o").map(|v| (v, e));
            }
            _ => {}
        }
    }
    {
        // No suffix: decimal, so only the leading decimal digits count.
        let dec_end = i + b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
        // A trailing `B` means binary in some dialects, but only if the digits
        // are all 0 or 1 — otherwise it is the start of the next token.
        if b.get(dec_end).map(|c| c.to_ascii_uppercase()) == Some(b'B')
            && b[i..dec_end].iter().all(|c| matches!(c, b'0' | b'1'))
            && dec_end > i
        {
            return read(&b[i..dec_end], 2, "").map(|v| (v, dec_end + 1));
        }
        read(&b[i..dec_end], 10, "").map(|v| (v, dec_end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bad number says what is wrong with it. A wrong digit, no digits and too many all
    /// said `bad number`.
    #[test]
    fn a_bad_number_says_why() {
        let said = |src: &str| line(src).unwrap_err().message;
        assert_eq!(said(" DB 19Q"), "9 is not an octal digit");
        assert_eq!(said(" DB 1FQ"), "F is not an octal digit");
        assert_eq!(said(" DB 0x"), "0x needs hex digits after it");
        assert_eq!(said(" DB 99999999999999999999"), "the number is too large");
        assert_eq!(said(" DB $FFFFFFFFFFFFFFFFFF"), "the number is too large");
    }

    /// A lexer error counts its column from 1, as every diagnostic does.
    #[test]
    fn a_lex_error_counts_columns_from_one() {
        use alloc::string::ToString;
        let e = line("\"abc").unwrap_err();
        assert_eq!(e.to_string(), "column 1: unterminated string");
    }
    use alloc::vec;

    fn toks(s: &str) -> Vec<Tok> {
        line(s).unwrap().into_iter().map(|t| t.tok).collect()
    }

    #[test]
    fn every_number_form_parses() {
        for (src, want) in [
            ("255", 255),
            ("0FFh", 255),
            ("0ffH", 255),
            ("3C00h", 0x3C00),
            ("0xFF", 255),
            ("$FF", 255),
            ("%1010", 10),
            ("0b1010", 10),
            ("1010b", 10),
            ("377o", 255),
            ("377q", 255),
            ("&HFF", 255),
            ("&B1010", 10),
            ("&O377", 255),
            // A hex constant that starts `0B` must not be read as binary — this shape
            // appears throughout the Level II ROM's disassembly.
            ("0B1Fh", 0x0B1F),
            ("0B065h", 0xB065),
            ("0BCDEh", 0xBCDE),
            // The `0o` / `0Q` prefix forms. Neither letter is a hex digit, so the
            // suffix arm used to claim them and yield a bare 0, leaving the digits
            // behind as a separate token.
            ("0o17", 15),
            ("0O17", 15),
            ("0q17", 15),
            ("0Q17", 15),
        ] {
            assert_eq!(toks(src), vec![Tok::Num(want)], "parsing {src:?}");
        }
    }

    /// The rule that lets both dialects coexist: `$` with hex after it is a number,
    /// bare `$` is the program counter.
    #[test]
    fn dollar_is_a_number_or_the_pc_depending_on_what_follows() {
        assert_eq!(toks("$3C00"), vec![Tok::Num(0x3C00)]);
        assert_eq!(toks("$"), vec![Tok::Here]);
        assert_eq!(toks("$+2"), vec![Tok::Here, Tok::Punct('+'), Tok::Num(2)]);
    }

    /// Lines worth scanning both ways: every shape the lexer has a branch for.
    const CORPUS: &[&str] = &[
        "",
        "; a whole-line comment",
        "* an EDTASM whole-line comment",
        "START:\tLD\tA,5\t\t; load it",
        "\tORG\t7D00h",
        "LOOP\tDJNZ\tLOOP",
        // `&` both ways: a number, and AND.
        "\tDB\t&HFF,0F3h&0Fh,3&BIT0",
        "\tLD\tHL,$3C00",
        "\tLD\tA,(HL)",
        "\tJP\tNZ,START",
        "\tRET\tC",
        "\tEX\tAF,AF'",
        "\tDEFM\t\"hello\"",
        "\tDEFM\t\"say \"\"hi\"\"\"",
        "\tDEFB\t%1010,&HFF,&B11,&O17,0FFh,10",
        "\tDEFW\t$+2",
        "\tLD\tA,$",
        ".LOCAL\tRET",
        "@AT\tNOP",
        "\tLD\tIXH,B",
        "\tBIT\t7,(IX+3)",
        "NAME\tEQU\t1+2*(3-4)",
        "\tLD\tA,'x'",
        // `&H` with no digit after it is AND and a name, in both.
        "\tLD\tA,&H",
        "\tDB\t1&H",
    ];

    /// **The pin between the two scanners.** Whatever `pieces` thinks is a token, `line`
    /// must think so too, in the same place and in the same order.
    ///
    /// `pieces` is a second scanner over the same grammar, written because `line` throws
    /// away the extents, the comments and the whitespace a screen needs. Two scanners is a
    /// standing invitation to drift, and a highlighter that disagrees with the compiler
    /// about where a token starts puts the caret in the wrong place. This is what stops
    /// that being discovered by a person instead of by a test.
    #[test]
    fn pieces_and_line_see_the_same_tokens() {
        for src in CORPUS {
            let Ok(toks) = line(src) else { continue };
            let scanned: Vec<Piece> = pieces(src)
                .into_iter()
                .filter(|p| !matches!(p.kind, PieceKind::Space | PieceKind::Comment))
                .collect();
            assert_eq!(
                scanned.len(),
                toks.len(),
                "different token counts for {src:?}\n  pieces {scanned:?}\n  line   {toks:?}"
            );
            for (p, t) in scanned.iter().zip(&toks) {
                assert_eq!(
                    p.start, t.col,
                    "different columns for {src:?}: piece {p:?} against token {t:?}"
                );
            }
        }
    }

    /// Every byte of the line is in exactly one piece, so a caller can paint the whole line
    /// from them and a caret can be placed anywhere in it.
    #[test]
    fn pieces_cover_every_byte_exactly_once() {
        for src in CORPUS {
            let ps = pieces(src);
            let mut at = 0usize;
            for p in &ps {
                assert_eq!(p.start, at, "a gap or an overlap in {src:?}: {ps:?}");
                assert!(p.len > 0, "an empty piece in {src:?}: {ps:?}");
                at = p.start + p.len;
            }
            assert_eq!(at, src.len(), "the tail of {src:?} is uncovered: {ps:?}");
        }
    }

    /// A comment is one piece, whether it starts the line or ends it, and `line` sees
    /// neither.
    #[test]
    fn a_comment_is_one_piece_and_runs_to_the_end() {
        for src in ["; all of it", "* all of it"] {
            assert_eq!(
                pieces(src),
                vec![Piece {
                    kind: PieceKind::Comment,
                    start: 0,
                    len: src.len()
                }],
                "{src:?}"
            );
            assert!(line(src).unwrap().is_empty(), "{src:?}");
        }
        let trailing = pieces("\tNOP\t; and the rest");
        let comment = trailing.last().expect("a trailing comment is a piece");
        assert_eq!(comment.kind, PieceKind::Comment);
        assert_eq!(comment.start + comment.len, "\tNOP\t; and the rest".len());
    }

    /// Where `line` gives up on the line, `pieces` marks the rest bad and hands it back —
    /// because the text still has to be drawn, and drawing nothing is not an option.
    #[test]
    fn what_does_not_lex_becomes_bad_to_the_end_of_the_line() {
        for src in [
            "\tDEFM \"unterminated",
            // A hex number past 64 bits. (`&Z1` was here, but an `&` that does not open a
            // number is AND now.)
            "\tDEFB 0FFFFFFFFFFFFFFFFFFFFFFh",
            "\tDEFB 99999999999999999999",
            // The prefixed forms past 64 bits, which coloured as numbers the lexer refuses.
            "\tDEFW $FFFFFFFFFFFFFFFFFFFF",
            "\tDEFW &HFFFFFFFFFFFFFFFFFFFF",
            "\tDEFB %11111111111111111111111111111111111111111111111111111111111111111111",
        ] {
            assert!(
                line(src).is_err(),
                "this test needs a line that fails: {src:?}"
            );
            let ps = pieces(src);
            let last = ps.last().unwrap_or_else(|| panic!("no pieces for {src:?}"));
            assert_eq!(last.kind, PieceKind::Bad, "{src:?}: {ps:?}");
            assert_eq!(
                last.start + last.len,
                src.len(),
                "bad should run to the end of {src:?}: {ps:?}"
            );
        }
    }

    /// A number must start with a digit, which is what keeps `0FFh` a number and
    /// `FFh` a label.
    #[test]
    fn a_label_that_looks_like_hex_stays_a_label() {
        assert_eq!(toks("FFh"), vec![Tok::Ident("FFh".into())]);
        assert_eq!(toks("0FFh"), vec![Tok::Num(255)]);
    }

    #[test]
    fn af_prime_is_one_identifier() {
        assert_eq!(
            toks("EX AF,AF'"),
            vec![
                Tok::Ident("EX".into()),
                Tok::Ident("AF".into()),
                Tok::Punct(','),
                Tok::Ident("AF'".into()),
            ],
            "a quote after identifier characters must not open a string"
        );
    }

    #[test]
    fn strings_use_doubled_quotes_and_keep_backslashes() {
        assert_eq!(toks("'IT''S'"), vec![Tok::Str(b"IT'S".to_vec())]);
        assert_eq!(toks(r#""a\b""#), vec![Tok::Str(br"a\b".to_vec())]);
    }

    #[test]
    fn comments_are_dropped() {
        assert!(toks("; whole line").is_empty());
        assert!(toks("* whole line").is_empty());
        assert_eq!(toks("NOP ; trailing"), vec![Tok::Ident("NOP".into())]);
        // A star that is not in column one multiplies.
        assert_eq!(
            toks(" DB 2*3"),
            vec![
                Tok::Ident("DB".into()),
                Tok::Num(2),
                Tok::Punct('*'),
                Tok::Num(3)
            ]
        );
    }

    #[test]
    fn local_labels_and_directives_lex_as_identifiers() {
        assert_eq!(toks(".LOOP:")[0], Tok::Ident(".LOOP".into()));
        assert_eq!(toks(" .END")[0], Tok::Ident(".END".into()));
    }
}
