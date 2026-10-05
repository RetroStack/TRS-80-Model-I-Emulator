//! The Model I keyboard, as data: the matrix positions and the layout to draw.
//!
//! # Why the layout lives here
//!
//! A phone has no keyboard, so the app draws one — and a drawn keyboard has to agree
//! with the matrix about which key is which. Putting the layout in the app would mean
//! two of them, one per platform, drifting from each other and from the machine. Here it
//! is one table, and the only thing the app decides is how a key *looks*.
//!
//! It is the real machine's layout rather than a phone keyboard with extra buttons. The
//! Model I has no lowercase without the modification, no Escape, no function keys and no
//! Backspace — `←` is the backspace, `@` is where a person expects `'` to be, and
//! `BREAK` is the key that stops a program. A QWERTY overlay would hide all of that and
//! leave someone typing `SHIFT`-`0` to get the `@` they can see on their own keyboard.
//!
//! # Shift
//!
//! Shift is a real key in the matrix — row 7, bit 0 — not a modifier the app applies. It
//! is posted down and up like any other, because the ROM reads the whole matrix and
//! debounces it, and a synthesised shift that arrived in the same scan as its letter
//! would be seen as neither.

use trs80_core::keyboard::Key;

/// Which control is pressing a key.
///
/// # Why this exists, and why it is not a reference count
///
/// Two surfaces can reach the same matrix position: the drawn keyboard has arrow keys and a
/// space bar, and so does the game pad over the screen. `Keyboard::set` is a plain bit clear
/// with no count, so with both posting as one source, lifting a thumb from the pad's SPACE
/// would release the space bar the other hand is holding — and a joystick held up while the
/// drawn UP is tapped and released would silently stop the game moving.
///
/// The obvious fix is a count of who is holding what. It is also the wrong one, because the
/// machine already has the right one. `InputSource` exists for exactly this and says so in
/// its own documentation: *"Sources are wire-OR'd exactly as parallel switches on the real
/// matrix would be, so an agent releasing a key cannot cancel one a human is physically
/// holding down."* Two parallel switches on one matrix position is what two controls on one
/// key physically are.
///
/// So the pad gets a plane of its own and the two cannot cancel each other, with no counting
/// and — importantly — **no change to the snapshot format**. `Keyboard::planes` is
/// `[[u8; 8]; INPUT_SOURCES]` and is serialised, so adding a fourth source would grow every
/// saved state, fail `snapshot_format`'s golden length and hash, and need a
/// `SNAPSHOT_VERSION` bump that invalidates every `.snap` anyone has. Using the third source
/// that already exists costs nothing at all.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Source {
    /// The drawn keyboard, and anything else a finger presses directly.
    Keyboard = 0,
    /// The game pad drawn over the screen.
    Pad = 1,
}

impl Source {
    /// Every source, so a test can walk them and the app's constants cannot drift.
    pub const ALL: [Source; 2] = [Source::Keyboard, Source::Pad];

    /// The number the app passes across the boundary.
    pub const fn code(self) -> i32 {
        self as i32
    }

    pub fn from_code(n: i32) -> Option<Source> {
        match n {
            0 => Some(Source::Keyboard),
            1 => Some(Source::Pad),
            _ => None,
        }
    }

    /// Which plane of the matrix this presses into.
    ///
    /// `Script` rather than `Agent` for the pad: `Agent` is what the tool surface uses, and a
    /// machine driven by a model and a machine driven by a thumb should not share a plane or
    /// they would be able to release each other's keys — which is the bug this is fixing.
    pub const fn input(self) -> trs80_core::InputSource {
        match self {
            Source::Keyboard => trs80_core::InputSource::Human,
            Source::Pad => trs80_core::InputSource::Script,
        }
    }
}

/// What kind of key a cap is, so a view can style it without knowing which key it is.
///
/// The real machine's caps are not all alike: the commands are marked differently from the
/// letters, and the arrows are a cluster of their own. Deciding that here rather than by
/// matching on `Key` in two apps keeps one answer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Family {
    /// A letter, or `@`.
    Char = 0,
    /// A digit or a punctuation key — the ones with two legends on them.
    Digit = 1,
    /// `BREAK`, `CLEAR`, `ENTER`.
    Command = 2,
    Arrow = 3,
    Space = 4,
    Shift = 5,
}

/// One key on the drawn keyboard.
#[derive(Clone, Copy, Debug)]
pub struct Cap {
    pub key: Key,
    /// What is printed on it.
    pub label: &'static str,
    /// What `SHIFT` produces, when that is a different character worth showing. `""`
    /// where shift does nothing visible — the letters, and the keys that are already
    /// commands.
    pub shifted: &'static str,
    /// Width in quarter-key units, so a layout can be laid out with integer arithmetic
    /// and still give `SPACE` and `ENTER` the room they have on the real machine.
    pub units: u8,
    /// Quarter-units of bare case before this cap.
    ///
    /// The real rows are staggered, the way a typewriter's are, and without that no amount
    /// of colour makes a drawn keyboard look like one. Only the first cap of a row carries
    /// a non-zero value.
    pub indent: u8,
    pub family: Family,
}

/// The machine's own colours, so the two platforms cannot draw different keyboards.
///
/// `0xAARRGGBB`, which is what both `Color(...)` in Compose and a `Color(red:green:blue:)`
/// in SwiftUI can be built from without either side inventing a shade.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    /// The case the keys sit in: the Model I's light silver-grey.
    pub case: u32,
    /// A letter or digit cap.
    pub cap: u32,
    /// `BREAK`, `CLEAR`, `ENTER`, `SHIFT` — marked apart from the letters, as they are on
    /// the machine.
    pub cap_command: u32,
    /// The main legend.
    pub legend: u32,
    /// The shifted legend, printed small above the main one.
    pub legend_small: u32,
    /// The lit top and left edge of a cap, and the shaded bottom and right.
    pub bevel_light: u32,
    pub bevel_dark: u32,
    /// A cap with a finger on it.
    pub lit: u32,
}

/// The Model I's keyboard, as colours.
pub const PALETTE: Palette = Palette {
    case: 0xFFC9C6BC,
    cap: 0xFF3A3A3C,
    cap_command: 0xFF4A4A4E,
    legend: 0xFFF2F2F0,
    legend_small: 0xFFB9B9B5,
    bevel_light: 0xFF5C5C60,
    bevel_dark: 0xFF1E1E20,
    lit: 0xFF8C8C92,
};

/// A letter, one unit wide.
const fn cap(key: Key, label: &'static str, shifted: &'static str) -> Cap {
    Cap {
        key,
        label,
        shifted,
        units: 4,
        indent: 0,
        family: Family::Char,
    }
}

/// A digit or a punctuation key — the ones that carry two legends.
const fn num(key: Key, label: &'static str, shifted: &'static str) -> Cap {
    Cap {
        family: Family::Digit,
        ..cap(key, label, shifted)
    }
}

const fn wide(key: Key, label: &'static str, units: u8) -> Cap {
    Cap {
        key,
        label,
        shifted: "",
        units,
        indent: 0,
        family: Family::Command,
    }
}

const fn arrow(key: Key, label: &'static str) -> Cap {
    Cap {
        family: Family::Arrow,
        ..wide(key, label, 4)
    }
}

const fn shift() -> Cap {
    Cap {
        family: Family::Shift,
        ..wide(Key::Shift, "SHIFT", 6)
    }
}

/// The same cap, pushed right by `indent` quarter-units of bare case.
const fn stagger(c: Cap, indent: u8) -> Cap {
    Cap { indent, ..c }
}

/// How wide the widest row is, in quarter-units, including its indent.
///
/// Every row is drawn to **this** scale rather than to its own width. Laid out per row, each
/// row stretches to fill the panel and the columns stop lining up — which is most of what
/// makes a drawn keyboard look like a phone keypad instead of a keyboard.
pub const ROW_UNITS: u16 = {
    let mut widest = 0u16;
    let mut r = 0;
    while r < ROWS.len() {
        let row = ROWS[r];
        let mut total = 0u16;
        let mut c = 0;
        while c < row.len() {
            total += row[c].units as u16 + row[c].indent as u16;
            c += 1;
        }
        if total > widest {
            widest = total;
        }
        r += 1;
    }
    widest
};

/// The five rows, in the order they sit on the machine, each key where a Model I has it.
///
/// The arrows open and close the letter rows: `↑` and `↓` at the left of the Q and A rows,
/// `←` and `→` at the right of the Q row. `BREAK` ends the number row and `CLEAR` the A
/// row, each one key wide, and the space bar runs from under `C` to under the comma.
///
/// The shifted legends are the machine's, not a modern keyboard's: `SHIFT`-`2` is `"`
/// and not `@`, because `@` has a key of its own next to `P`. Getting this wrong is the
/// kind of mistake that only shows up when someone tries to type a string in BASIC.
pub const ROWS: [&[Cap]; 5] = [
    &[
        // Half a key in from the arrows' column, as on the machine.
        stagger(num(Key::Num1, "1", "!"), 2),
        num(Key::Num2, "2", "\""),
        num(Key::Num3, "3", "#"),
        num(Key::Num4, "4", "$"),
        num(Key::Num5, "5", "%"),
        num(Key::Num6, "6", "&"),
        num(Key::Num7, "7", "'"),
        num(Key::Num8, "8", "("),
        num(Key::Num9, "9", ")"),
        num(Key::Num0, "0", ""),
        num(Key::Colon, ":", "*"),
        num(Key::Minus, "-", "="),
        wide(Key::Break, "BREAK", 4),
    ],
    &[
        arrow(Key::Up, "\u{2191}"),
        cap(Key::Q, "Q", ""),
        cap(Key::W, "W", ""),
        cap(Key::E, "E", ""),
        cap(Key::R, "R", ""),
        cap(Key::T, "T", ""),
        cap(Key::Y, "Y", ""),
        cap(Key::U, "U", ""),
        cap(Key::I, "I", ""),
        cap(Key::O, "O", ""),
        cap(Key::P, "P", ""),
        cap(Key::At, "@", ""),
        arrow(Key::Left, "\u{2190}"),
        arrow(Key::Right, "\u{2192}"),
    ],
    &[
        stagger(arrow(Key::Down, "\u{2193}"), 1),
        cap(Key::A, "A", ""),
        cap(Key::S, "S", ""),
        cap(Key::D, "D", ""),
        cap(Key::F, "F", ""),
        cap(Key::G, "G", ""),
        cap(Key::H, "H", ""),
        cap(Key::J, "J", ""),
        cap(Key::K, "K", ""),
        cap(Key::L, "L", ""),
        num(Key::Semicolon, ";", "+"),
        wide(Key::Enter, "ENTER", 8),
        // The right-most key of all.
        wide(Key::Clear, "CLEAR", 4),
    ],
    &[
        stagger(shift(), 1),
        cap(Key::Z, "Z", ""),
        cap(Key::X, "X", ""),
        cap(Key::C, "C", ""),
        cap(Key::V, "V", ""),
        cap(Key::B, "B", ""),
        cap(Key::N, "N", ""),
        cap(Key::M, "M", ""),
        num(Key::Comma, ",", "<"),
        num(Key::Period, ".", ">"),
        num(Key::Slash, "/", "?"),
        // The second SHIFT, at the right-hand end of the letter rows as it is on the
        // machine. Both switches are wired to one matrix position, which is why
        // `only_shift_repeats` allows this one code to appear twice and nothing else to.
        shift(),
    ],
    // Six keys wide, from under `C` to under the comma, as on the machine.
    &[stagger(
        Cap {
            family: Family::Space,
            ..wide(Key::Space, "SPACE", 24)
        },
        15,
    )],
];

/// Every key on the drawn keyboard, flattened, in row order.
pub fn caps() -> impl Iterator<Item = (usize, Cap)> {
    ROWS.iter()
        .enumerate()
        .flat_map(|(row, keys)| keys.iter().map(move |c| (row, *c)))
}

/// What is printed on the cap for a matrix position, if the drawn keyboard has one.
///
/// Used to name a game-pad button after the key it posts, so a pad configured to `CLEAR`
/// says CLEAR on it without the app keeping a second table of legends.
pub fn label_of(code: u8) -> Option<&'static str> {
    ROWS.iter()
        .flat_map(|row| row.iter())
        .find(|c| c.key as u8 == code)
        .map(|c| c.label)
}

/// The matrix position a key code names, for the app's key-down and key-up calls.
///
/// The app passes the raw discriminant across the boundary, which is the matrix position
/// itself — `row * 8 + bit`. That is the machine's own numbering, so there is no second
/// encoding to keep in step, but it does mean the values are sparse: rows 3 and 7 are
/// short, so 27–31 and 57–63 name nothing.
pub fn from_code(code: u8) -> Option<Key> {
    use Key::*;
    Some(match code {
        0 => At,
        1 => A,
        2 => B,
        3 => C,
        4 => D,
        5 => E,
        6 => F,
        7 => G,
        8 => H,
        9 => I,
        10 => J,
        11 => K,
        12 => L,
        13 => M,
        14 => N,
        15 => O,
        16 => P,
        17 => Q,
        18 => R,
        19 => S,
        20 => T,
        21 => U,
        22 => V,
        23 => W,
        24 => X,
        25 => Y,
        26 => Z,
        32 => Num0,
        33 => Num1,
        34 => Num2,
        35 => Num3,
        36 => Num4,
        37 => Num5,
        38 => Num6,
        39 => Num7,
        40 => Num8,
        41 => Num9,
        42 => Colon,
        43 => Semicolon,
        44 => Comma,
        45 => Minus,
        46 => Period,
        47 => Slash,
        48 => Enter,
        49 => Clear,
        50 => Break,
        51 => Up,
        52 => Down,
        53 => Left,
        54 => Right,
        55 => Space,
        56 => Shift,
        _ => return None,
    })
}

/// A character from a hardware keyboard — a Bluetooth one, or a tablet's cover — as the
/// key and shift state that produce it.
///
/// Straight through to the core, so a physical keyboard and the drawn one cannot
/// disagree about what `@` is. `lowercase_mod` matters: without the modification the
/// machine has no lowercase at all, and a lowercase letter has to arrive as the
/// uppercase key rather than be dropped.
pub fn from_char(c: char, lowercase_mod: bool) -> Option<(Key, bool)> {
    trs80_core::keyboard::ascii_to_key(c, lowercase_mod)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Every key in the matrix is reachable from the drawn keyboard.
    ///
    /// The one that gets left out is always the same one — `@`, which a modern layout
    /// has no obvious place for — and without it a BASIC program cannot be typed at all.
    #[test]
    fn the_drawn_keyboard_can_reach_every_key() {
        let drawn: BTreeSet<u8> = caps().map(|(_, c)| c.key as u8).collect();
        let all: BTreeSet<u8> = (0u8..=56).filter(|c| from_code(*c).is_some()).collect();
        let missing: Vec<u8> = all.difference(&drawn).copied().collect();
        assert!(
            missing.is_empty(),
            "unreachable matrix positions: {missing:?}"
        );
    }

    /// And it offers nothing twice — except `SHIFT`, which the machine itself has twice.
    ///
    /// The Model I has a shift key at each end of the letter rows, both wired to one matrix
    /// position, so the drawn keyboard has two caps carrying code 56. Every other code must
    /// still appear exactly once.
    ///
    /// **This is not a weakening of the old rule, it is the same rule with one stated
    /// exception**, and it is the only guard there is:
    /// `the_drawn_keyboard_can_reach_every_key` collects codes into a `BTreeSet` and is
    /// therefore blind to duplicates, so a typo that put `A` on two caps would pass it.
    ///
    /// The reason the old rule existed — "a finger lifted from one would release a key the
    /// other is still holding" — does not apply here, and that is worth being explicit
    /// about rather than assuming. Shift never enters the held set: it is a latch, held in
    /// `ShiftLatch` on both platforms, so both caps share one state and one post. A second
    /// cap for any *other* key would still be the bug the old rule described.
    #[test]
    fn only_shift_repeats() {
        let mut seen = BTreeSet::new();
        let mut shifts = 0;
        for (row, c) in caps() {
            if c.key == Key::Shift {
                shifts += 1;
                assert_eq!(
                    c.family,
                    Family::Shift,
                    "a cap carrying code 56 must be styled as a shift key (row {row})"
                );
                continue;
            }
            assert!(
                seen.insert(c.key as u8),
                "{:?} appears twice (row {row})",
                c.key
            );
        }
        assert_eq!(shifts, 2, "the machine has two shift keys, left and right");
    }

    /// Every cap is one of the kinds a view knows how to draw, and the kinds match the keys.
    #[test]
    fn a_caps_family_matches_what_it_is() {
        for (row, c) in caps() {
            let want = match c.key {
                Key::Shift => Family::Shift,
                Key::Space => Family::Space,
                Key::Up | Key::Down | Key::Left | Key::Right => Family::Arrow,
                Key::Enter | Key::Clear | Key::Break => Family::Command,
                // Everything with a second legend is a digit or punctuation key; the
                // letters and `@` have none.
                _ if !c.shifted.is_empty() => Family::Digit,
                _ => c.family,
            };
            assert_eq!(c.family, want, "{:?} in row {row}", c.key);
        }
    }

    /// Where a key's cap is: its row, and its left and right edges in quarter-units from the
    /// left edge of the widest row.
    fn place(key: Key) -> (usize, u16, u16) {
        for (r, row) in ROWS.iter().enumerate() {
            let mut x = 0u16;
            for c in row.iter() {
                x += c.indent as u16;
                if c.key == key {
                    return (r, x, x + c.units as u16);
                }
                x += c.units as u16;
            }
        }
        panic!("{key:?} is not drawn")
    }

    /// Every key is where a Model I has it, as measured from the machine.
    #[test]
    fn the_keys_are_where_a_model_i_has_them() {
        const KEY: u16 = 4;

        // `↑` and `↓` open the Q and A rows: `1` sits half a key right of `↑`, and `↓` ends
        // where `A` begins.
        assert_eq!((ROWS[1][0].key, ROWS[2][0].key), (Key::Up, Key::Down));
        assert_eq!(place(Key::Num1).1, place(Key::Up).1 + KEY / 2);
        assert_eq!(place(Key::Down).2, place(Key::A).1);

        // `←` and `→` close the Q row, after `@`.
        let q: Vec<Key> = ROWS[1].iter().map(|c| c.key).collect();
        assert_eq!(q[q.len() - 3..], [Key::At, Key::Left, Key::Right]);

        // BREAK closes the number row, one key wide.
        assert_eq!(ROWS[0].last().map(|c| c.key), Some(Key::Break));
        let (row, left, right) = place(Key::Break);
        assert_eq!((row, right - left), (0, KEY));

        // ENTER follows `;`, two keys wide, and CLEAR follows it, one key wide, ending
        // furthest right of all.
        let (row, enter, enter_end) = place(Key::Enter);
        assert_eq!(
            (row, enter, enter_end - enter),
            (2, place(Key::Semicolon).2, 2 * KEY)
        );
        let (row, clear, clear_end) = place(Key::Clear);
        assert_eq!((row, clear, clear_end - clear), (2, enter_end, KEY));
        assert_eq!(clear_end, ROW_UNITS, "CLEAR ends furthest right");

        // The space bar spans exactly from `C`'s left edge to the comma's right edge.
        let (_, space, space_end) = place(Key::Space);
        assert_eq!((space, space_end), (place(Key::C).1, place(Key::Comma).2));
    }

    /// Rows are drawn to one scale, and the indents stagger them the way a typewriter's are.
    #[test]
    fn the_rows_are_staggered_and_share_one_scale() {
        let widest = ROWS
            .iter()
            .map(|r| {
                r.iter()
                    .map(|c| c.units as u16 + c.indent as u16)
                    .sum::<u16>()
            })
            .max()
            .expect("there are rows");
        assert_eq!(ROW_UNITS, widest, "ROW_UNITS must be the widest row");

        // Only the first cap of a row may be indented: an indent anywhere else would be a
        // gap in the middle of a row, which is not a thing this keyboard has.
        for (r, row) in ROWS.iter().enumerate() {
            for (c, capped) in row.iter().enumerate().skip(1) {
                assert_eq!(capped.indent, 0, "row {r} cap {c} is indented mid-row");
            }
        }

        // The rows step right, as they do on the machine: Q, A and Z sit half a key, three
        // quarters of one and a key and a quarter right of `1`.
        let one = place(Key::Num1).1;
        assert_eq!(place(Key::Q).1 - one, 2);
        assert_eq!(place(Key::A).1 - one, 3);
        assert_eq!(place(Key::Z).1 - one, 5);
        assert!(
            ROWS[4][0].indent > 0,
            "the space bar sits under the letters, not flush left"
        );
    }

    /// The code the app sends is the matrix position, and the gaps name nothing.
    #[test]
    fn a_key_code_is_its_matrix_position() {
        for code in 0u8..64 {
            match from_code(code) {
                Some(key) => assert_eq!(key as u8, code, "code {code} is not its own key"),
                // Rows 3 and 7 are short on the real machine; those positions decode to
                // no key at all and must be refused rather than folded onto a neighbour.
                None => assert!(
                    (27..=31).contains(&code) || (57..=63).contains(&code),
                    "code {code} should have decoded"
                ),
            }
        }
    }

    /// The shifted legends are the machine's, not a PC's.
    ///
    /// `SHIFT`-`2` is `"` on a Model I. Printing `@` there — which is what a modern
    /// keyboard shows — sends someone hunting for the quote they need for `PRINT "HI"`,
    /// and the `@` key is right there next to `P`.
    #[test]
    fn the_shifted_legends_are_the_machines_own() {
        let find = |k: Key| caps().find(|(_, c)| c.key == k).expect("key is drawn").1;
        assert_eq!(find(Key::Num2).shifted, "\"");
        assert_eq!(find(Key::Num6).shifted, "&");
        assert_eq!(find(Key::Num7).shifted, "'");
        assert_eq!(find(Key::Colon).shifted, "*");
        assert_eq!(find(Key::Semicolon).shifted, "+");
        assert_eq!(find(Key::At).label, "@", "@ has a key of its own");
    }

    /// A character from a real keyboard reaches the same key the drawn one would send.
    #[test]
    fn a_typed_character_lands_on_the_key_that_shows_it() {
        assert_eq!(from_char('A', false), Some((Key::A, false)));
        // No lowercase modification: a lowercase letter is still the uppercase key.
        assert_eq!(from_char('a', false), Some((Key::A, false)));
        assert_eq!(from_char('@', false), Some((Key::At, false)));
        assert_eq!(from_char('"', false), Some((Key::Num2, true)));
    }

    /// Every row adds up to something a phone can show without a horizontal scroll.
    ///
    /// The longest row is what sets the key size, and a row that silently grew past it
    /// would shrink every key on every row. Quarter-units, so the widest row, the A row, is
    /// a quarter of indent and 14 keys of 4 — 57 quarters.
    #[test]
    fn no_row_is_wider_than_the_layout_allows() {
        for (i, row) in ROWS.iter().enumerate() {
            let units: u32 = row.iter().map(|c| c.units as u32).sum();
            assert!(units <= 60, "row {i} is {units} quarter-units wide");
            assert!(units > 0, "row {i} is empty");
        }
        assert_eq!(ROW_UNITS, 57);
        // And the space bar is the width of six keys, as it is on the machine.
        assert_eq!(ROWS[4][0].units, 24);
    }

    /// The two sources reach different planes, so neither can release the other's key.
    ///
    /// **The bug this exists for**, as a test: hold UP on the pad, then press and release the
    /// drawn keyboard's own UP, and the pad must still be holding it.
    #[test]
    fn the_pad_and_the_keyboard_do_not_release_each_other() {
        use trs80_core::keyboard::{Key, Keyboard};

        let mut k = Keyboard::default();
        k.set(Source::Pad.input(), Key::Up, true);
        assert!(k.is_down(Key::Up));

        k.set(Source::Keyboard.input(), Key::Up, true);
        k.set(Source::Keyboard.input(), Key::Up, false);
        assert!(
            k.is_down(Key::Up),
            "a thumb lifting off the drawn arrow must not release the joystick"
        );

        k.set(Source::Pad.input(), Key::Up, false);
        assert!(
            !k.is_down(Key::Up),
            "and when the joystick lets go, it is up"
        );
    }

    /// Releasing everything has to mean everything, or the pad comes back from the background
    /// still believing it is holding something.
    #[test]
    fn releasing_everything_clears_both_planes() {
        use trs80_core::keyboard::{Key, Keyboard};

        let mut k = Keyboard::default();
        k.set(Source::Keyboard.input(), Key::A, true);
        k.set(Source::Pad.input(), Key::Space, true);
        for s in Source::ALL {
            k.release_all(s.input());
        }
        assert!(!k.any_down(), "both planes, not just the one in front");
    }

    /// The numbers the app sends are the numbers this understands.
    #[test]
    fn every_source_survives_the_trip_as_a_number() {
        for s in Source::ALL {
            assert_eq!(Source::from_code(s.code()), Some(s), "{s:?}");
        }
        assert_eq!(Source::from_code(2), None, "an unknown source is refused");
        assert_eq!(Source::from_code(-1), None);
        // The pad must not share a plane with the tool surface: a model and a thumb driving
        // the same machine would be able to release each other's keys.
        assert_ne!(Source::Pad.input(), trs80_core::InputSource::Agent);
        assert_ne!(Source::Pad.input(), Source::Keyboard.input());
    }
}
