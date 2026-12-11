//! The memory-mapped 8 x 8 key matrix, and the timing needed to drive it from text.
//!
//! There is no keyboard controller: the matrix rows hang directly off address lines
//! `A0`–`A7` in the `3800–3BFF` window, and a read returns the bitwise OR of every
//! row the address selects. `38FF` is therefore "is any key down?", and `3800` always
//! reads zero. A set bit means pressed. Address bits `A8`/`A9` are not decoded, so
//! the 256-byte window repeats four times.
//!
//! # Why typing needs timing
//!
//! The ROM's driver at `03E3` is edge-triggered: it XORs each row against a saved
//! copy in `4036–403C` and ANDs with the current reading, so it reports only *newly*
//! pressed keys. On accepting one it then burns about 17 ms re-reading the row to
//! debounce it, and another 47 ms before returning — roughly 65 ms during which it is
//! not scanning at all.
//!
//! Two consequences shape [`TypingTiming`]: a key must stay down long enough to
//! survive the debounce re-read, and it must then stay *up* long enough for a scan to
//! observe the release, or the saved state never clears and the next press of the
//! same key is silently swallowed. Getting this wrong is the classic way emulated
//! typing drops the second `P` of `PRINT`.

use crate::CYCLES_PER_FRAME;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

pub const KEYBOARD_BASE: u16 = 0x3800;
pub const KEYBOARD_END: u16 = 0x3BFF;

/// Who is pressing keys. Sources are wire-OR'd exactly as parallel switches on the
/// real matrix would be, so an agent releasing a key cannot cancel one a human is
/// physically holding down.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[repr(usize)]
pub enum InputSource {
    Human = 0,
    Agent = 1,
    Script = 2,
}

pub const INPUT_SOURCES: usize = 3;

/// A position in the key matrix, numbered `row * 8 + bit`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash, Serialize, Deserialize)]
#[repr(u8)]
#[rustfmt::skip]
pub enum Key {
    At = 0, A, B, C, D, E, F, G,
    H = 8, I, J, K, L, M, N, O,
    P = 16, Q, R, S, T, U, V, W,
    X = 24, Y, Z,
    Num0 = 32, Num1, Num2, Num3, Num4, Num5, Num6, Num7,
    Num8 = 40, Num9, Colon, Semicolon, Comma, Minus, Period, Slash,
    Enter = 48, Clear, Break, Up, Down, Left, Right, Space,
    Shift = 56,
}

impl Key {
    /// `(row, bit)` in the matrix.
    #[inline]
    pub const fn pos(self) -> (usize, u8) {
        let n = self as u8;
        ((n / 8) as usize, n % 8)
    }

    /// The address that selects this key's row, e.g. `3801` for row 0.
    pub const fn row_address(self) -> u16 {
        KEYBOARD_BASE | (1u16 << (self as u8 / 8))
    }

    /// Look up a key by the name the CLI and the agent interface accept.
    /// The names [`from_name`](Self::from_name) accepts, one per key, so a caller
    /// refusing a bad one can say what it wanted. Synonyms (`RETURN`, `ESC`, `BS`,
    /// `TAB`, `HOME`, `DOT`) are deliberately left out — this is the list to print,
    /// not everything that parses. Any single character is also accepted, and is not
    /// listable.
    pub const NAMES: [&'static str; 16] = [
        "ENTER",
        "CLEAR",
        "BREAK",
        "UP",
        "DOWN",
        "LEFT",
        "RIGHT",
        "SPACE",
        "SHIFT",
        "AT",
        "COLON",
        "SEMICOLON",
        "COMMA",
        "MINUS",
        "PERIOD",
        "SLASH",
    ];

    pub fn from_name(name: &str) -> Option<Key> {
        use Key::*;
        Some(match name.to_ascii_uppercase().as_str() {
            "ENTER" | "RETURN" | "CR" => Enter,
            "CLEAR" | "HOME" => Clear,
            "BREAK" | "ESC" | "ESCAPE" => Break,
            "UP" => Up,
            "DOWN" => Down,
            "LEFT" | "BACKSPACE" | "BS" => Left,
            "RIGHT" | "TAB" => Right,
            "SPACE" => Space,
            "SHIFT" => Shift,
            "AT" => At,
            "COLON" => Colon,
            "SEMICOLON" => Semicolon,
            "COMMA" => Comma,
            "MINUS" => Minus,
            "PERIOD" | "DOT" => Period,
            "SLASH" => Slash,
            s => {
                let b = s.as_bytes();
                if b.len() != 1 {
                    return None;
                }
                return Key::from_ascii(b[0]).map(|(k, _)| k);
            }
        })
    }

    /// Every ASCII byte some key types, ascending: the characters [`from_ascii`](Key::from_ascii)
    /// maps. What the browser view lets through when text is pasted or typed into it.
    pub fn typeable() -> impl Iterator<Item = u8> {
        (0..128u8).filter(|&b| Key::from_ascii(b).is_some())
    }

    /// Which key (and whether shifted) produces an ASCII character.
    ///
    /// Shifted letters give lowercase on real hardware; the caller decides whether to
    /// ask for that — see [`ascii_to_key`].
    pub fn from_ascii(c: u8) -> Option<(Key, bool)> {
        use Key::*;
        let k = match c {
            b'@' => (At, false),
            b'`' => (At, true),
            b'A'..=b'Z' => (Key::from_code(c - b'A' + 1)?, false),
            b'a'..=b'z' => (Key::from_code(c - b'a' + 1)?, true),
            b'0'..=b'9' => (Key::from_code(32 + (c - b'0'))?, false),
            b':' => (Colon, false),
            b';' => (Semicolon, false),
            b',' => (Comma, false),
            b'-' => (Minus, false),
            b'.' => (Period, false),
            b'/' => (Slash, false),
            b' ' => (Space, false),
            b'\n' | b'\r' => (Enter, false),
            b'\t' => (Right, false),
            0x08 => (Left, false),
            // The up-arrow key really does produce 5Bh — the ROM's own key table at
            // 0050h says so, and 5Bh is the up-arrow glyph in this character set.
            // The other three arrows produce control codes, not printable ASCII, so
            // they have no character mapping and must be named explicitly.
            // `^` reaches the same key. There is no caret on a Model I keyboard, but
            // the up-arrow *is* BASIC's exponent operator, so typing the character
            // everyone writes it with today produces exactly the byte the machine's
            // own key produces. Without this, `A=2^3` silently loses its operator and
            // evaluates as `A=23`.
            b'[' | b'^' => (Up, false),
            // The shifted number row and punctuation, per the ROM's own tables.
            b'!' => (Num1, true),
            b'"' => (Num2, true),
            b'#' => (Num3, true),
            b'$' => (Num4, true),
            b'%' => (Num5, true),
            b'&' => (Num6, true),
            b'\'' => (Num7, true),
            b'(' => (Num8, true),
            b')' => (Num9, true),
            b'*' => (Colon, true),
            b'+' => (Semicolon, true),
            b'<' => (Comma, true),
            b'=' => (Minus, true),
            b'>' => (Period, true),
            b'?' => (Slash, true),
            _ => return None,
        };
        Some(k)
    }

    /// The key at matrix position `n`, `row * 8 + bit`, which is its discriminant. Written
    /// out rather than transmuted because the enum has holes: 27–31 and 57–63 are positions
    /// the matrix does not wire up, and they name no key. The phones' bridge kept its own
    /// copy of this table.
    #[rustfmt::skip]
    pub fn from_code(n: u8) -> Option<Key> {
        use Key::*;
        Some(match n {
            0 => At, 1 => A, 2 => B, 3 => C, 4 => D, 5 => E, 6 => F, 7 => G,
            8 => H, 9 => I, 10 => J, 11 => K, 12 => L, 13 => M, 14 => N, 15 => O,
            16 => P, 17 => Q, 18 => R, 19 => S, 20 => T, 21 => U, 22 => V, 23 => W,
            24 => X, 25 => Y, 26 => Z,
            32 => Num0, 33 => Num1, 34 => Num2, 35 => Num3,
            36 => Num4, 37 => Num5, 38 => Num6, 39 => Num7,
            40 => Num8, 41 => Num9, 42 => Colon, 43 => Semicolon,
            44 => Comma, 45 => Minus, 46 => Period, 47 => Slash,
            48 => Enter, 49 => Clear, 50 => Break, 51 => Up,
            52 => Down, 53 => Left, 54 => Right, 55 => Space,
            56 => Shift,
            _ => return None,
        })
    }
}

/// Resolve a character to a keystroke.
///
/// On a stock machine lowercase is folded to uppercase: the video driver would render
/// it as uppercase anyway, and BASIC needs uppercase keywords, so typing `print` and
/// getting `PRINT` is what the user meant. With the lowercase mod fitted the shifted
/// form is used so lowercase really reaches the machine.
pub fn ascii_to_key(c: char, lowercase_mod: bool) -> Option<(Key, bool)> {
    let b = u8::try_from(c as u32).ok()?;
    let (key, shift) = Key::from_ascii(b)?;
    if !lowercase_mod && c.is_ascii_lowercase() {
        return Some((key, false));
    }
    Some((key, shift))
}

/// The state of the matrix, one plane per input source.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Keyboard {
    planes: [[u8; 8]; INPUT_SOURCES],
}

impl Keyboard {
    pub fn new() -> Self {
        Self::default()
    }

    /// Read the matrix at `addr`. Every row whose address bit is set is enabled, and
    /// the enabled rows are wire-OR'd together onto the data bus.
    pub fn read(&self, addr: u16) -> u8 {
        let select = addr as u8;
        let mut v = 0u8;
        for row in 0..8 {
            if select & (1 << row) != 0 {
                for plane in &self.planes {
                    v |= plane[row];
                }
            }
        }
        v
    }

    pub fn set(&mut self, source: InputSource, key: Key, down: bool) {
        let (row, bit) = key.pos();
        let plane = &mut self.planes[source as usize][row];
        if down {
            *plane |= 1 << bit;
        } else {
            *plane &= !(1 << bit);
        }
    }

    pub fn is_down(&self, key: Key) -> bool {
        let (row, bit) = key.pos();
        self.planes.iter().any(|p| p[row] & (1 << bit) != 0)
    }

    /// Release every key held by one source, leaving the others alone.
    pub fn release_all(&mut self, source: InputSource) {
        self.planes[source as usize] = [0; 8];
    }

    pub fn any_down(&self) -> bool {
        self.planes.iter().flatten().any(|&r| r != 0)
    }
}

/// How long keys are held and how long the gaps between them are.
///
/// Both defaults are derived from the ROM's own delay loops: the key must outlast the
/// ~17 ms debounce re-read, and the gap must outlast the ~65 ms during which the
/// driver is not scanning, or the release goes unnoticed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct TypingTiming {
    /// How long a key stays down.
    pub hold: u64,
    /// Gap between releasing one key and pressing the next.
    pub gap: u64,
    /// How far ahead of the key SHIFT goes down, and how far behind it comes up.
    /// SHIFT lives on its own row and the driver samples it only *after* it has found
    /// the pressed key, so pressing both on the same scan is a race.
    pub shift_lead: u64,
}

impl TypingTiming {
    /// Comfortably outside every ROM timing window. About 150 ms of emulated time per
    /// character, which is a few microseconds of wall clock at full speed.
    pub const SAFE: TypingTiming = TypingTiming {
        hold: 3 * CYCLES_PER_FRAME,
        gap: 6 * CYCLES_PER_FRAME,
        shift_lead: CYCLES_PER_FRAME,
    };

    /// Tuned down to about 100 ms per character while still clearing both windows.
    pub const FAST: TypingTiming = TypingTiming {
        hold: 2 * CYCLES_PER_FRAME,
        gap: 4 * CYCLES_PER_FRAME,
        shift_lead: CYCLES_PER_FRAME,
    };

    /// Emulated cycles one character costs.
    pub const fn per_char(&self) -> u64 {
        self.hold + self.gap
    }
}

impl Default for TypingTiming {
    fn default() -> Self {
        Self::FAST
    }
}

/// A key transition scheduled at an exact cycle.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct KeyEvent {
    pub at: u64,
    pub key: Key,
    pub down: bool,
}

/// Expand text into cycle-stamped key transitions, starting at `start`.
///
/// Returns the events together with the cycle at which the last key comes back up,
/// so the caller knows exactly how far to run the machine.
pub fn expand_text(
    text: &str,
    start: u64,
    timing: &TypingTiming,
    lowercase_mod: bool,
) -> (Vec<KeyEvent>, u64) {
    let mut events = Vec::with_capacity(text.len() * 4);
    // Leave room for SHIFT to lead the very first keystroke.
    let mut t = start + timing.shift_lead;

    for ch in text.chars() {
        let Some((key, shift)) = ascii_to_key(ch, lowercase_mod) else {
            continue;
        };
        if shift {
            events.push(KeyEvent {
                at: t - timing.shift_lead,
                key: Key::Shift,
                down: true,
            });
        }
        events.push(KeyEvent {
            at: t,
            key,
            down: true,
        });
        events.push(KeyEvent {
            at: t + timing.hold,
            key,
            down: false,
        });
        if shift {
            events.push(KeyEvent {
                at: t + timing.hold + timing.shift_lead,
                key: Key::Shift,
                down: false,
            });
        }
        t += timing.per_char();
    }

    let end = events.iter().map(|e| e.at).max().unwrap_or(start);
    (events, end)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The characters a key types, as the browser view offers them: the bytes `from_ascii`
    /// maps and no others. The page kept its own copy of the set.
    #[test]
    fn the_typeable_characters_are_the_ones_a_key_types() {
        let all: Vec<u8> = Key::typeable().collect();
        assert!(all.contains(&b'A') && all.contains(&b'^') && all.contains(&b'\n'));
        assert!(!all.contains(&b'{') && !all.contains(&0x7F));
        for b in 0..128u8 {
            assert_eq!(all.contains(&b), Key::from_ascii(b).is_some(), "{b:#04X}");
        }
    }

    /// The key at a matrix position is one table, which the phones' bridge asks: it kept a copy.
    /// Every position the matrix wires names its key, and the holes name none.
    #[test]
    fn every_matrix_position_names_its_key_or_none() {
        for n in 0..=255u8 {
            match Key::from_code(n) {
                Some(k) => assert_eq!(k as u8, n),
                None => assert!((27..=31).contains(&n) || n > 56, "{n}"),
            }
        }
    }

    /// Every name the key list offers is one `from_name` takes back. The list is what error
    /// messages and the agent's schema show, so a name in it that is refused is a lie.
    #[test]
    fn every_listed_key_name_is_taken_back() {
        for name in Key::NAMES {
            assert!(Key::from_name(name).is_some(), "{name}");
        }
    }

    #[test]
    fn rows_sit_at_the_documented_addresses() {
        assert_eq!(Key::At.row_address(), 0x3801);
        assert_eq!(Key::H.row_address(), 0x3802);
        assert_eq!(Key::P.row_address(), 0x3804);
        assert_eq!(Key::X.row_address(), 0x3808);
        assert_eq!(Key::Num0.row_address(), 0x3810);
        assert_eq!(Key::Num8.row_address(), 0x3820);
        assert_eq!(Key::Enter.row_address(), 0x3840);
        assert_eq!(Key::Shift.row_address(), 0x3880);
    }

    #[test]
    fn matrix_layout_matches_the_hardware_table() {
        // Row 0 reads @ A B C D E F G from bit 0 up; row 6 is the control cluster.
        assert_eq!(Key::At.pos(), (0, 0));
        assert_eq!(Key::G.pos(), (0, 7));
        assert_eq!(Key::O.pos(), (1, 7));
        assert_eq!(Key::W.pos(), (2, 7));
        assert_eq!(Key::Z.pos(), (3, 2));
        assert_eq!(Key::Num7.pos(), (4, 7));
        assert_eq!(Key::Slash.pos(), (5, 7));
        assert_eq!(Key::Enter.pos(), (6, 0));
        assert_eq!(Key::Break.pos(), (6, 2));
        assert_eq!(Key::Space.pos(), (6, 7));
        assert_eq!(Key::Shift.pos(), (7, 0));
    }

    #[test]
    fn reads_wire_or_every_selected_row() {
        let mut kb = Keyboard::new();
        kb.set(InputSource::Human, Key::A, true); // row 0 bit 1
        kb.set(InputSource::Human, Key::J, true); // row 1 bit 2

        assert_eq!(kb.read(0x3801), 0b0000_0010);
        assert_eq!(kb.read(0x3802), 0b0000_0100);
        assert_eq!(kb.read(0x3803), 0b0000_0110, "rows 0 and 1 OR'd together");
        assert_eq!(kb.read(0x38FF), 0b0000_0110, "the any-key test");
        assert_eq!(kb.read(0x3800), 0, "no rows selected");
        // The JKL screen-dump check the field service manual documents.
        let mut kb2 = Keyboard::new();
        for k in [Key::J, Key::K, Key::L] {
            kb2.set(InputSource::Human, k, true);
        }
        assert_eq!(kb2.read(0x3802), 28);
    }

    #[test]
    fn sources_are_independent_but_combine() {
        let mut kb = Keyboard::new();
        kb.set(InputSource::Human, Key::A, true);
        kb.set(InputSource::Agent, Key::A, true);
        // The agent letting go must not lift the human's finger.
        kb.set(InputSource::Agent, Key::A, false);
        assert!(kb.is_down(Key::A));
        kb.set(InputSource::Human, Key::A, false);
        assert!(!kb.is_down(Key::A));
    }

    #[test]
    fn ascii_maps_through_the_shift_table() {
        assert_eq!(Key::from_ascii(b'A'), Some((Key::A, false)));
        assert_eq!(Key::from_ascii(b'a'), Some((Key::A, true)));
        assert_eq!(Key::from_ascii(b'?'), Some((Key::Slash, true)));
        assert_eq!(Key::from_ascii(b'"'), Some((Key::Num2, true)));
        assert_eq!(Key::from_ascii(b'*'), Some((Key::Colon, true)));
        assert_eq!(Key::from_ascii(b'\n'), Some((Key::Enter, false)));
        assert_eq!(Key::from_ascii(0x08), Some((Key::Left, false)));
        // Space through Z is fully typeable, and so is the up-arrow key — reachable
        // as '[', which is the byte it actually produces, and as '^', which is how
        // everyone writes BASIC's exponent operator today.
        for c in (0x20u8..=0x5A).chain(*b"[^") {
            assert!(Key::from_ascii(c).is_some(), "{:?} unmapped", c as char);
        }
        assert_eq!(Key::from_ascii(b'^'), Key::from_ascii(b'['));
        // 5C, 5D and 5F are the down, left and right arrows and the underscore:
        // glyphs the display has but the keyboard cannot produce as characters.
        // Callers reach those keys by name.
        for c in *b"\\]_" {
            assert_eq!(
                Key::from_ascii(c),
                None,
                "{:?} should not be typeable",
                c as char
            );
        }
        assert_eq!(Key::from_name("DOWN"), Some(Key::Down));
    }

    /// Four characters carry keys that are not characters, and callers depend on it.
    ///
    /// The browser view sends arrows and Enter and Backspace *inside* `text` rather
    /// than as named keys, because a single string keeps them in order with the
    /// letters around them and gets the ROM's inter-key gap laid out for free. That
    /// only works while these four map where they map, so this is the contract rather
    /// than an incidental convenience.
    #[test]
    fn four_characters_stand_in_for_keys_that_have_none() {
        assert_eq!(Key::from_ascii(b'\n'), Some((Key::Enter, false)));
        assert_eq!(Key::from_ascii(b'\t'), Some((Key::Right, false)));
        assert_eq!(Key::from_ascii(0x08), Some((Key::Left, false)));
        assert_eq!(Key::from_ascii(b'['), Some((Key::Up, false)));
        // Down is the one that has to be named, which is why a caller needs both paths.
        assert!(!(0..=0x7F).any(|c| Key::from_ascii(c) == Some((Key::Down, false))));
        assert_eq!(Key::from_name("DOWN"), Some(Key::Down));
    }

    #[test]
    fn lowercase_folds_to_uppercase_without_the_mod() {
        assert_eq!(ascii_to_key('p', false), Some((Key::P, false)));
        assert_eq!(ascii_to_key('p', true), Some((Key::P, true)));
        assert_eq!(ascii_to_key('P', false), Some((Key::P, false)));
    }

    #[test]
    fn typing_releases_each_key_before_repeating_it() {
        let (events, end) = expand_text("PP", 0, &TypingTiming::FAST, false);
        let presses: Vec<_> = events.iter().filter(|e| e.key == Key::P).collect();
        assert_eq!(presses.len(), 4, "two presses and two releases");
        assert!(presses[0].down && !presses[1].down);
        // The release of the first P must land before the second is pressed, with a
        // gap long enough for the driver to come out of its blind window and see it.
        assert!(presses[1].at < presses[2].at);
        assert!(presses[2].at - presses[1].at >= 4 * CYCLES_PER_FRAME);
        assert_eq!(end, presses[3].at);
    }

    #[test]
    fn shift_leads_and_trails_the_key_it_modifies() {
        let (events, _) = expand_text("?", 0, &TypingTiming::FAST, false);
        let shift_down = events
            .iter()
            .find(|e| e.key == Key::Shift && e.down)
            .unwrap();
        let shift_up = events
            .iter()
            .find(|e| e.key == Key::Shift && !e.down)
            .unwrap();
        let key_down = events
            .iter()
            .find(|e| e.key == Key::Slash && e.down)
            .unwrap();
        let key_up = events
            .iter()
            .find(|e| e.key == Key::Slash && !e.down)
            .unwrap();
        assert!(shift_down.at < key_down.at);
        assert!(shift_up.at > key_up.at);
    }

    #[test]
    fn unmappable_characters_are_skipped_not_fatal() {
        let (events, _) = expand_text("A\u{263A}B", 0, &TypingTiming::FAST, false);
        let keys: Vec<Key> = events.iter().filter(|e| e.down).map(|e| e.key).collect();
        assert_eq!(keys, [Key::A, Key::B]);
    }
}
