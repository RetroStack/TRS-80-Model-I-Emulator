//! Whether a file name names a Windows device.
//!
//! `CON`, `NUL`, `COM1` and the rest name no file in any folder on Windows, with or without an
//! extension: reading `CON` waits on the keyboard, and writing `NUL.cmd` goes nowhere. Three
//! crates take a name from outside and have to know: the assembler's `INCLUDE`, the
//! RetroStore's file names, and the media library's `place`. The rule lives here, in the one
//! crate all three build on, so it is written once.

/// Whether `part`, one component of a path, is a Windows device however it is spelled.
///
/// It is read the way Windows reads it: up to the first `.` or `:`, with trailing spaces
/// dropped, in any case, so `CON .asm` and `con:` are the console. `CONIN$` and `CONOUT$` are
/// devices too, and `COM` and `LPT` take a superscript digit as readily as a plain one.
pub fn is_windows_device(part: &str) -> bool {
    let stem = part.split(['.', ':']).next().unwrap_or(part);
    let stem = stem.trim_end_matches(' ');
    let numbered = |prefix: &str| {
        stem.get(..3)
            .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
            && matches!(
                &stem[3..],
                "1" | "2"
                    | "3"
                    | "4"
                    | "5"
                    | "6"
                    | "7"
                    | "8"
                    | "9"
                    | "\u{b9}"
                    | "\u{b2}"
                    | "\u{b3}"
            )
    };
    ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"]
        .iter()
        .any(|d| stem.eq_ignore_ascii_case(d))
        || numbered("COM")
        || numbered("LPT")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_spelling_of_a_device_is_one() {
        for name in [
            "CON",
            "con.asm",
            "NUL",
            "aux",
            "PRN.txt",
            "COM1",
            "lpt9.txt",
            "CON ",
            "nul .asm",
            "con:",
            "CON.",
            "CONIN$",
            "conout$.asm",
            "COM\u{b9}",
            "lpt\u{b3}.txt",
        ] {
            assert!(is_windows_device(name), "{name:?}");
        }
    }

    #[test]
    fn a_name_that_only_starts_like_a_device_is_a_file() {
        for name in [
            "console.asm",
            "com10.asm",
            "COM0",
            "nullify",
            "LPT",
            "lib",
            "prn_1",
        ] {
            assert!(!is_windows_device(name), "{name:?}");
        }
    }
}
