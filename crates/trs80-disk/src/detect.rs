//! Which container a file is, and converting between them.
//!
//! Sniffing is by content and never by extension, because the three formats travel
//! under whatever name someone gave them — `.dsk` is used for all three — and a
//! misidentified container reads as a disk full of garbage rather than as an error.
//!
//! The order matters. DMK has a real header and is checked first; JV3 has two header
//! blocks whose shape a random file rarely satisfies; JV1 is last because its only
//! test is a length that divides evenly, which almost anything can pass.
//!
//! Conversion is [`parse`] followed by [`Format::write`] for a different format. There
//! is nothing else to it, because every container decodes to the same tracks — but the
//! target may refuse, and it says what it could not express rather than dropping it.

use crate::{dmk, jv1, jv3, DiskImage, ImageError};
use alloc::vec::Vec;

/// The three containers a Model I disk travels in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    /// A bare sector array. Single density, one side, 256-byte sectors — nothing else.
    Jv1,
    /// A header table plus sector data. Carries density, address marks and CRC errors.
    Jv3,
    /// The whole track, gaps and all. The only one that can hold everything.
    Dmk,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Dmk, Format::Jv3, Format::Jv1];

    /// What this format is usually called.
    pub const fn name(self) -> &'static str {
        match self {
            Format::Jv1 => "JV1",
            Format::Jv3 => "JV3",
            Format::Dmk => "DMK",
        }
    }

    /// The extension it is usually written with — though `.dsk` is used for all three,
    /// which is why nothing here decides by extension.
    pub const fn extension(self) -> &'static str {
        match self {
            Format::Jv1 => "jv1",
            Format::Jv3 => "jv3",
            Format::Dmk => "dmk",
        }
    }

    /// The container an extension names, case-insensitively.
    ///
    /// The inverse of [`Format::extension`], and the one place that table lives. Two
    /// crates had written it out privately — with the same three arms and, in one case,
    /// the same error message — so a fourth container would have had to be added in
    /// three places.
    ///
    /// Takes the extension rather than a path because this crate is `no_std` and cannot
    /// name a `Path`; every caller has one to hand.
    pub fn from_extension(ext: &str) -> Option<Format> {
        Format::ALL
            .into_iter()
            .find(|f| f.extension().eq_ignore_ascii_case(ext))
    }

    /// Whether these bytes could be this format.
    pub fn plausible(self, bytes: &[u8]) -> bool {
        match self {
            Format::Jv1 => jv1::plausible(bytes),
            Format::Jv3 => jv3::plausible(bytes),
            Format::Dmk => dmk::plausible(bytes),
        }
    }

    pub fn parse(self, bytes: &[u8]) -> Result<DiskImage, ImageError> {
        match self {
            Format::Jv1 => jv1::parse(bytes),
            Format::Jv3 => jv3::parse(bytes),
            Format::Dmk => dmk::parse(bytes),
        }
    }

    pub fn write(self, image: &DiskImage) -> Result<Vec<u8>, ImageError> {
        match self {
            Format::Jv1 => jv1::write(image),
            Format::Jv3 => jv3::write(image),
            Format::Dmk => dmk::write(image),
        }
    }
}

/// Work out which container these bytes are.
pub fn sniff(bytes: &[u8]) -> Option<Format> {
    Format::ALL.into_iter().find(|f| f.plausible(bytes))
}

/// Decode a file whose format is not known in advance.
pub fn parse(bytes: &[u8]) -> Result<(Format, DiskImage), ImageError> {
    // A file that sniffs as one format but fails to decode is not a reason to try the
    // next: JV1 accepts almost any length, so falling through would turn a corrupt DMK
    // into a plausible-looking disk of nonsense.
    let format = sniff(bytes).ok_or(ImageError::Unrecognised)?;
    Ok((format, format.parse(bytes)?))
}

/// Read one container and write another.
pub fn convert(bytes: &[u8], to: Format) -> Result<Vec<u8>, ImageError> {
    let (_, image) = parse(bytes)?;
    to.write(&image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{blank_image, Layout};
    use crate::Density;

    /// The one table mapping an extension to a container. Two crates had written it out
    /// privately, so a fourth format would have needed adding in three places.
    #[test]
    fn an_extension_names_its_container_either_way_round() {
        for f in Format::ALL {
            assert_eq!(Format::from_extension(f.extension()), Some(f));
            assert_eq!(
                Format::from_extension(&f.extension().to_ascii_uppercase()),
                Some(f),
                "the CLI accepts .JV1 on a filename, so --format JV1 should agree"
            );
        }
        assert_eq!(Format::from_extension("td0"), None);
        assert_eq!(Format::from_extension(""), None);
    }

    fn sd() -> DiskImage {
        jv1::blank(35)
    }

    fn dd() -> DiskImage {
        blank_image(&Layout::TRSDOS_DD)
    }

    #[test]
    fn each_format_recognises_what_it_wrote() {
        for f in Format::ALL {
            let bytes = f
                .write(&sd())
                .expect("a plain SD disk fits every container");
            assert_eq!(sniff(&bytes), Some(f), "{} was not recognised", f.name());
        }
    }

    /// The whole point of sniffing by content: nothing here looks at the name.
    #[test]
    fn a_disk_survives_every_conversion_that_can_hold_it() {
        let start = jv1::write(&sd()).unwrap();
        let dmk = convert(&start, Format::Dmk).unwrap();
        let jv3 = convert(&dmk, Format::Jv3).unwrap();
        let back = convert(&jv3, Format::Jv1).unwrap();
        assert_eq!(
            back, start,
            "a round trip through DMK and JV3 changed the disk"
        );
    }

    /// JV1 cannot hold double density, and says so rather than dropping it.
    #[test]
    fn a_container_that_cannot_hold_a_disk_names_what_it_could_not_express() {
        let image = dd();
        // Track 1, not 0: a double-density disk keeps track 0 in FM so it can boot.
        assert_eq!(image.track(1, 0).unwrap().density(), Density::Double);
        match jv1::write(&image) {
            Err(ImageError::Unrepresentable { format, why }) => {
                assert_eq!(format, "JV1");
                assert!(!why.is_empty());
            }
            other => panic!("JV1 should have refused a double-density disk: {other:?}"),
        }
        // DMK and JV3 both can.
        assert!(dmk::write(&image).is_ok());
        assert!(jv3::write(&image).is_ok());
    }

    /// A file no format recognises says so, naming the formats tried. It was "not a disk
    /// image in this format", though no format had been chosen.
    #[test]
    fn nothing_at_all_is_not_a_disk() {
        use alloc::string::ToString;
        assert_eq!(sniff(&[]), None);
        assert!(matches!(parse(&[]), Err(ImageError::Unrecognised)));
        assert_eq!(sniff(&[0u8; 17]), None, "a length no format can explain");
        let said = parse(&[0u8; 17]).unwrap_err().to_string();
        for f in Format::ALL {
            assert!(said.contains(f.name()), "{said}");
        }
    }

    /// A truncated file must be refused, not silently read as a smaller disk.
    #[test]
    fn a_truncated_image_does_not_become_a_shorter_one() {
        let bytes = dmk::write(&sd()).unwrap();
        for cut in [1usize, 8, 15, 100, bytes.len() / 2, bytes.len() - 1] {
            let short = &bytes[..cut];
            if let Ok((f, _)) = parse(short) {
                assert_ne!(
                    f,
                    Format::Dmk,
                    "a DMK cut to {cut} bytes still parsed as a whole one"
                );
            }
        }
    }
}
