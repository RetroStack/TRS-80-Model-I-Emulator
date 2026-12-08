//! Text pasted into the machine, the same way on every front end.
//!
//! What has a key on a Model I goes in at the ROM's pace, as typing; what has none is left out
//! and counted rather than dropped without a word. The browser view had this, written in its
//! own script; the window and both phones had no paste at all.

/// What of a piece of text can be typed: line endings as ENTER, and only the characters a
/// Model I has a key for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Typeable {
    pub text: String,
    /// Characters with no key, left out.
    pub dropped: usize,
}

/// Keep what can be typed of `text`. `lowercase_mod` decides whether lowercase reaches the
/// machine as lowercase, as [`trs80_core::keyboard::ascii_to_key`] does; either way it has a key.
pub fn typeable(text: &str, lowercase_mod: bool) -> Typeable {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut kept = String::with_capacity(text.len());
    let mut dropped = 0;
    for ch in text.chars() {
        match trs80_core::keyboard::ascii_to_key(ch, lowercase_mod) {
            Some(_) => kept.push(ch),
            None => dropped += 1,
        }
    }
    Typeable {
        text: kept,
        dropped,
    }
}

impl Typeable {
    /// What to tell the person: how much is being typed, and what was left out. `Err` when
    /// nothing in it can be typed, which is a paste that did nothing and should say so.
    pub fn said(&self) -> Result<String, String> {
        let n = self.text.chars().count();
        if n == 0 {
            return Err(match self.dropped {
                0 => "nothing to type".to_string(),
                _ => "nothing in that has a key on a Model I".to_string(),
            });
        }
        let typing = match n {
            1 => "typing 1 character".to_string(),
            n => format!("typing {n} characters"),
        };
        Ok(match self.dropped {
            0 => typing,
            1 => format!("{typing}; 1 character has no key on a Model I and was left out"),
            d => format!("{typing}; {d} characters have no key on a Model I and were left out"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A listing copied from anywhere: its line endings become ENTER, and what has no key is
    /// counted, not typed as nothing.
    #[test]
    fn what_has_no_key_is_left_out_and_counted() {
        let t = typeable("10 PRINT \"HÉ\"\r\n20 GOTO 10\r", false);
        assert_eq!(t.text, "10 PRINT \"H\"\n20 GOTO 10\n");
        assert_eq!(t.dropped, 1);
        assert_eq!(
            t.said().unwrap(),
            "typing 24 characters; 1 character has no key on a Model I and was left out"
        );
    }

    #[test]
    fn nothing_typeable_is_said() {
        assert!(typeable("", false).said().is_err());
        assert_eq!(
            typeable("€€", false).said().unwrap_err(),
            "nothing in that has a key on a Model I"
        );
        assert_eq!(
            typeable("print 1", false).said().unwrap(),
            "typing 7 characters"
        );
    }
}
