//! Mapping a modern keyboard onto the Model I's 8 x 8 matrix.

use egui::Key as EKey;
use trs80_core::Key;

/// How host keys reach the matrix.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum KeyMode {
    /// Host *character* to whatever matrix keys produce that character. Typing feels
    /// natural on a modern layout: `?` is one keypress rather than shift-slash on a
    /// keyboard whose shift-slash is something else.
    #[default]
    Symbolic,
    /// Host physical key to matrix key, one for one, with the host's shift going to
    /// the machine's SHIFT. This is what games that read the matrix directly need.
    Positional,
}

impl KeyMode {
    /// The spelling a settings file uses.
    pub const fn name(self) -> &'static str {
        match self {
            KeyMode::Symbolic => "symbolic",
            KeyMode::Positional => "positional",
        }
    }

    pub fn parse(s: &str) -> Option<KeyMode> {
        match s.trim().to_ascii_lowercase().as_str() {
            "symbolic" => Some(KeyMode::Symbolic),
            "positional" => Some(KeyMode::Positional),
            _ => None,
        }
    }
}

/// The keys that have no character and so are always mapped by position.
///
/// `Esc` becomes BREAK because that is the key that stops a running BASIC program,
/// and `Home` becomes CLEAR. Backspace maps to the left arrow, which is what the ROM
/// treats as a destructive backspace.
pub fn special(key: EKey) -> Option<Key> {
    Some(match key {
        EKey::Enter => Key::Enter,
        EKey::Escape => Key::Break,
        EKey::Home => Key::Clear,
        EKey::Backspace => Key::Left,
        // Tab is deliberately absent. egui uses it for focus traversal, so mapping it
        // here made one press both type a right-arrow *and* move focus off the machine.
        // `ArrowRight` below already reaches `Key::Right`, so nothing is lost.
        EKey::ArrowUp => Key::Up,
        EKey::ArrowDown => Key::Down,
        EKey::ArrowLeft => Key::Left,
        EKey::ArrowRight => Key::Right,
        EKey::Space => Key::Space,
        _ => return None,
    })
}

/// Positional mapping for the printable keys.
pub fn positional(key: EKey) -> Option<Key> {
    use EKey::*;
    Some(match key {
        A => Key::A,
        B => Key::B,
        C => Key::C,
        D => Key::D,
        E => Key::E,
        F => Key::F,
        G => Key::G,
        H => Key::H,
        I => Key::I,
        J => Key::J,
        K => Key::K,
        L => Key::L,
        M => Key::M,
        N => Key::N,
        O => Key::O,
        P => Key::P,
        Q => Key::Q,
        R => Key::R,
        S => Key::S,
        T => Key::T,
        U => Key::U,
        V => Key::V,
        W => Key::W,
        X => Key::X,
        Y => Key::Y,
        Z => Key::Z,
        Num0 => Key::Num0,
        Num1 => Key::Num1,
        Num2 => Key::Num2,
        Num3 => Key::Num3,
        Num4 => Key::Num4,
        Num5 => Key::Num5,
        Num6 => Key::Num6,
        Num7 => Key::Num7,
        Num8 => Key::Num8,
        Num9 => Key::Num9,
        Comma => Key::Comma,
        Minus => Key::Minus,
        Period => Key::Period,
        Slash => Key::Slash,
        Semicolon => Key::Semicolon,
        Colon => Key::Colon,
        // The machine's `@` has no key of its own on a modern keyboard; the backtick, at the
        // top left, is the one nothing else here uses.
        Backtick => Key::At,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `@` had no key in positional mode, so `PRINT @` could not be typed.
    #[test]
    fn positional_mode_has_an_at_key() {
        assert_eq!(positional(EKey::Backtick), Some(Key::At));
    }

    #[test]
    fn escape_stops_a_running_program() {
        assert_eq!(special(EKey::Escape), Some(Key::Break));
        assert_eq!(special(EKey::Home), Some(Key::Clear));
        assert_eq!(special(EKey::Backspace), Some(Key::Left));
        assert_eq!(special(EKey::F1), None);
    }

    #[test]
    fn positional_covers_every_matrix_key_with_a_host_equivalent() {
        assert_eq!(positional(EKey::A), Some(Key::A));
        assert_eq!(positional(EKey::Num0), Some(Key::Num0));
        assert_eq!(positional(EKey::Slash), Some(Key::Slash));
        assert_eq!(positional(EKey::F5), None);
    }

    /// Both modes survive being written to a settings file and read back.
    #[test]
    fn every_key_mode_round_trips_through_its_name() {
        for m in [KeyMode::Symbolic, KeyMode::Positional] {
            assert_eq!(KeyMode::parse(m.name()), Some(m), "{}", m.name());
        }
        assert_eq!(KeyMode::parse("nonsense"), None);
    }
}
