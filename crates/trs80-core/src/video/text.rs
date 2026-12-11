//! The screen as text: what each character code reads as, in Unicode or plain ASCII, the
//! block graphics included.

use super::*;

/// How to turn display codes into text.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum TextEncoding {
    /// Plain ASCII, with the four arrow glyphs kept as arrows and block graphics
    /// rendered as Unicode sextants, whose 2 x 3 bit layout happens to match the
    /// TRS-80's exactly.
    #[default]
    Unicode,
    /// Strict 7-bit ASCII: arrows become `^ v < >` and any block graphic becomes `#`
    /// (or a space when empty). For transports that cannot carry UTF-8.
    Ascii,
}

/// Convert a display code to a character.
///
/// The `5B`–`5F` positions are arrows and an underscore in this character set, not
/// the `[ \ ] ^ _` an ASCII table would suggest — the ROM's own key table agrees,
/// returning `5B` for the up-arrow key.
pub fn code_to_char(code: u8, enc: TextEncoding) -> char {
    // 00–1F share glyphs with 40–5F, the arrows and the underscore included; on a machine
    // whose D6 is regenerated they are unreachable, but a lowercase-modded machine can store
    // them directly.
    let code = if code < 0x20 { code | 0x40 } else { code };
    match code {
        // D7 alone selects graphics; D6 is not decoded, so C0-FF draw the same blocks
        // as 80-BF. On a stock machine `store_mask` clears D6 before anything gets
        // here, but with the lowercase mod fitted the mask is the identity and these
        // codes are storable — and they were reading back as blanks while the pixel
        // paths drew them, which also made Stop::ScreenContains unable to see them.
        0x80..=0xFF => return block_char(code & 0x3F, enc),
        0x5B => {
            return if enc == TextEncoding::Ascii {
                '^'
            } else {
                '↑'
            }
        }
        0x5C => {
            return if enc == TextEncoding::Ascii {
                'v'
            } else {
                '↓'
            }
        }
        0x5D => {
            return if enc == TextEncoding::Ascii {
                '<'
            } else {
                '←'
            }
        }
        0x5E => {
            return if enc == TextEncoding::Ascii {
                '>'
            } else {
                '→'
            }
        }
        0x5F => return '_',
        _ => {}
    }
    match code {
        0x20..=0x5A => code as char,
        0x60 => {
            if enc == TextEncoding::Ascii {
                '#'
            } else {
                '£'
            }
        }
        0x61..=0x7A => code as char,
        0x7B => '{',
        0x7C => '|',
        0x7D => '}',
        0x7E => {
            if enc == TextEncoding::Ascii {
                '~'
            } else {
                '¥'
            }
        }
        0x7F => {
            if enc == TextEncoding::Ascii {
                '#'
            } else {
                '▒'
            }
        }
        _ => ' ',
    }
}

/// Map a 6-bit block-graphics pattern to a character.
///
/// Unicode's "Symbols for Legacy Computing" sextants use precisely the TRS-80's bit
/// order — bit 0 top-left through bit 5 bottom-right — so the mapping is a direct
/// index, with the four patterns that already had characters (empty, full, left half,
/// right half) skipped in the block and substituted here.
fn block_char(mask: u8, enc: TextEncoding) -> char {
    if enc == TextEncoding::Ascii {
        return if mask == 0 { ' ' } else { '#' };
    }
    match mask {
        0 => ' ',
        21 => '▌',
        42 => '▐',
        63 => '█',
        m => {
            let skips = (m > 21) as u32 + (m > 42) as u32;
            char::from_u32(0x1FB00 + m as u32 - 1 - skips).unwrap_or('?')
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `1B`-`1F` are the arrows and the underscore on a lowercase-modded machine, as `5B`-`5F`
    /// are. The fold to `40`-`5F` came after the arrows were matched, so they read as spaces.
    #[test]
    fn the_low_codes_read_as_the_arrows_they_draw() {
        assert_eq!(code_to_char(0x1B, TextEncoding::Unicode), '↑');
        assert_eq!(code_to_char(0x1E, TextEncoding::Ascii), '>');
        assert_eq!(code_to_char(0x1F, TextEncoding::Unicode), '_');
        assert_eq!(code_to_char(0x01, TextEncoding::Unicode), 'A');
    }

    #[test]
    fn sextants_match_the_trs80_bit_layout() {
        assert_eq!(block_char(0, TextEncoding::Unicode), ' ');
        assert_eq!(block_char(63, TextEncoding::Unicode), '█');
        assert_eq!(block_char(21, TextEncoding::Unicode), '▌'); // both left cells
        assert_eq!(block_char(42, TextEncoding::Unicode), '▐'); // both right cells
        assert_eq!(block_char(1, TextEncoding::Unicode), '\u{1FB00}');
        assert_eq!(block_char(62, TextEncoding::Unicode), '\u{1FB3B}');
        // Every pattern maps to a distinct character.
        let mut seen = alloc::collections::BTreeSet::new();
        for m in 0..64u8 {
            assert!(seen.insert(block_char(m, TextEncoding::Unicode)), "dup {m}");
        }
    }

    #[test]
    fn arrows_are_arrows_not_brackets() {
        assert_eq!(code_to_char(0x5B, TextEncoding::Unicode), '↑');
        assert_eq!(code_to_char(0x5F, TextEncoding::Unicode), '_');
        assert_eq!(code_to_char(0x41, TextEncoding::Unicode), 'A');
        assert_eq!(code_to_char(0x01, TextEncoding::Unicode), 'A');
    }
}
