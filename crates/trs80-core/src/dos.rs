//! The operating systems this emulator knows how to run, by name.
//!
//! A DOS is a floppy image, and floppy images of other people's operating systems are
//! not this project's to ship. What *is* ours is knowing which ones exist, what hardware
//! each needs, and where each is archived — so `--dos ldos` can fit the machine correctly
//! and say where to get the disk, instead of leaving a newcomer to work out that a Model
//! I DOS is a 35-track single-density JV1 and that LDOS wants the lowercase modification.
//!
//! Shaped like [`CharSet`](crate::CharSet) deliberately: `ALL`, `name`, `describe`, `parse`.
//! The three read alike because they are the same kind of thing — a named catalogue of
//! software you choose between, with consequences for how the machine is put together.
//!
//! Everything here is `&'static` data with no file access, because this crate has none.
//! Finding an image on disk is `trs80-host`'s job and downloading one is the CLI's.
//!
//! # No licence field
//!
//! Each entry says where it is *archived*, which is a fact, and nothing about who may
//! copy it, which is not this project's to assert. The status genuinely differs per
//! title, and one archive states its own terms in the file itself — `trs80 dos fetch`
//! prints those verbatim when it finds them, which is reporting rather than claiming.

use crate::Doubler;
use serde::{Deserialize, Serialize};

/// A disk operating system for the Model I.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Dos {
    /// LDOS 5.3.1, the last of the line, released 1991 by MISOSYS.
    #[default]
    Ldos,
    /// Radio Shack's own, and what a stock Model I with an Expansion Interface came with.
    Trsdos23,
    /// Apparat's, and the one most Model I owners moved to.
    Newdos80,
}

impl Dos {
    pub const ALL: [Dos; 3] = [Dos::Ldos, Dos::Trsdos23, Dos::Newdos80];

    /// What `--dos` takes.
    pub const fn name(self) -> &'static str {
        match self {
            Dos::Ldos => "ldos",
            Dos::Trsdos23 => "trsdos23",
            Dos::Newdos80 => "newdos80",
        }
    }

    /// How the system names itself once it is up.
    pub const fn title(self) -> &'static str {
        match self {
            Dos::Ldos => "LDOS 5.3.1",
            Dos::Trsdos23 => "TRSDOS 2.3",
            Dos::Newdos80 => "NEWDOS/80 2.0",
        }
    }

    pub const fn describe(self) -> &'static str {
        match self {
            Dos::Ldos => "the last of the line, 1991, and wants the lowercase modification",
            Dos::Trsdos23 => "Radio Shack's own, and what a Model I shipped with",
            Dos::Newdos80 => "Apparat's, and where most Model I owners ended up",
        }
    }

    /// The double-density adapter this system expects, if any.
    ///
    /// All three of these are single-density Model I systems, so all three want none: `--dos`
    /// knows single-density systems only. TRSDOS 2.7DD, which boots on either doubler, is
    /// not in the catalogue, since a Percom build and a Radio Shack build would each need an
    /// image verified as these are. The field is what would stop `--dos` from silently
    /// building a machine such a disk cannot boot.
    pub const fn doubler(self) -> Doubler {
        match self {
            Dos::Ldos | Dos::Trsdos23 | Dos::Newdos80 => Doubler::None,
        }
    }

    /// Whether the system's own display assumes the lowercase modification.
    ///
    /// Verified by booting each one: without it, LDOS's banner renders its copyright
    /// line as `C/092)'(4 1991 MISOSYS` rather than `Copyright`. The machine is not
    /// wrong — a stock Model I really does that — but a user who typed `--dos ldos` and
    /// got mojibake has been told nothing useful.
    pub const fn lowercase(self) -> bool {
        match self {
            Dos::Ldos => true,
            Dos::Trsdos23 | Dos::Newdos80 => false,
        }
    }

    /// What the image is called once it is in the disk directory.
    ///
    /// Fixed here rather than taken from the archive, because the archives disagree with
    /// each other and with themselves — one of these travels as `XENOS_trsdos-drive0.DSK`.
    pub const fn filename(self) -> &'static str {
        match self {
            Dos::Ldos => "ldos-5.3.1.dsk",
            Dos::Trsdos23 => "trsdos-2.3.dsk",
            Dos::Newdos80 => "newdos-80-2.0.dsk",
        }
    }

    /// How big the image this catalogue was written against is, in bytes.
    ///
    /// Taken off the file, as [`Dos::sha256`] was. Checked before the digest because it is
    /// free and rules out nearly everything.
    pub const fn size(self) -> usize {
        match self {
            Dos::Ldos | Dos::Trsdos23 => 89_600,
            Dos::Newdos80 => 204_800,
        }
    }

    /// The SHA-256 of the image this catalogue was written against, as lowercase hex.
    ///
    /// What makes an image *this* system rather than something called by its name: a disk
    /// that turns up with a different name, or none, is still recognised by
    /// [`Dos::recognise`], and one that has changed since is not.
    pub const fn sha256(self) -> &'static str {
        match self {
            Dos::Ldos => "1a5ba5407140f1289ff873117ecfcf4ca6266e2ae2668662e6fb92d048b4b788",
            Dos::Trsdos23 => "e6253cb3a9bb47f59493817de1719907e8b91b03de6c9f468e6e4d8174c06f3f",
            Dos::Newdos80 => "8635baef3ad113ff67282bd1f692bde3c033d9e4510eac8579274e44ae53560f",
        }
    }

    /// Which of these systems an image is, going by its bytes rather than its name.
    pub fn recognise(image: &[u8]) -> Option<Dos> {
        let mut digest = None;
        Dos::ALL.into_iter().find(|dos| {
            image.len() == dos.size()
                && *digest.get_or_insert_with(|| crate::sha256::hex(image)) == dos.sha256()
        })
    }

    /// Where the image is archived. A fact about a URL, not a claim about a licence.
    pub const fn source(self) -> &'static str {
        match self {
            Dos::Ldos => "https://www.tim-mann.org/misosys.html",
            Dos::Trsdos23 | Dos::Newdos80 => {
                "https://www.classic-computers.org.nz/system-80/software_archive.htm"
            }
        }
    }

    /// Accepts the name, case-insensitively, with `_` or `.` written either way.
    ///
    /// The same shape as `CharSet::parse`, so `trsdos-2.3`, `trsdos_23` and `trsdos23`
    /// all land in the same place.
    pub fn parse(s: &str) -> Option<Dos> {
        let want = s
            .trim()
            .to_ascii_lowercase()
            .replace(['_', '-', '.', '/'], "");
        Dos::ALL.into_iter().find(|d| {
            let name = d.name().replace(['_', '-', '.', '/'], "");
            name == want
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    #[test]
    fn a_system_can_be_named_the_way_people_write_it() {
        assert_eq!(Dos::parse("ldos"), Some(Dos::Ldos));
        assert_eq!(Dos::parse("LDOS"), Some(Dos::Ldos));
        assert_eq!(Dos::parse("trsdos23"), Some(Dos::Trsdos23));
        assert_eq!(Dos::parse("trsdos-2.3"), Some(Dos::Trsdos23));
        assert_eq!(Dos::parse("trsdos_23"), Some(Dos::Trsdos23));
        assert_eq!(Dos::parse("newdos/80"), Some(Dos::Newdos80));
        assert_eq!(Dos::parse("cpm"), None);
    }

    /// Every name round-trips, and no two entries collide once punctuation is stripped.
    #[test]
    fn every_name_is_distinct_and_parses_back() {
        let mut seen: Vec<&str> = Vec::new();
        for dos in Dos::ALL {
            assert_eq!(Dos::parse(dos.name()), Some(dos));
            assert!(!seen.contains(&dos.name()), "{} repeats", dos.name());
            seen.push(dos.name());

            assert!(!dos.title().is_empty());
            assert!(!dos.describe().is_empty());
            assert!(dos.filename().ends_with(".dsk"), "{}", dos.name());
            assert!(dos.source().starts_with("https://"), "{}", dos.name());
        }
    }

    /// An image is known by its bytes: the right size is not enough, and the digest is
    /// worked out once however many systems share that size.
    #[test]
    fn an_image_is_known_by_its_bytes_not_its_size() {
        assert_eq!(Dos::recognise(&[]), None);
        // LDOS's size, and TRSDOS 2.3's, but neither's bytes.
        assert_eq!(Dos::recognise(&alloc::vec![0xE5; 89_600]), None);
        for dos in Dos::ALL {
            assert_eq!(dos.sha256().len(), 64, "{}", dos.name());
            assert!(dos
                .sha256()
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
        }
    }

    /// The catalogue's own claim about LDOS, kept honest.
    ///
    /// `the_lowercase_claim_holds` in the CLI's `dos` tests boots it and checks the
    /// banner; this is the cheap half that runs everywhere.
    #[test]
    fn only_ldos_asks_for_the_lowercase_modification() {
        assert!(Dos::Ldos.lowercase());
        assert!(!Dos::Trsdos23.lowercase());
        assert!(!Dos::Newdos80.lowercase());
    }
}
