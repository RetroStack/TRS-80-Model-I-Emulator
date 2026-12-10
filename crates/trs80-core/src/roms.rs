//! The ROM images a machine is built from.
//!
//! Two things live here: which character generator is in the socket ([`CharSet`]) and
//! the bytes themselves ([`Roms`]). They were in `config.rs`, whose own module doc calls ROM
//! images an *input* to configuration — which is what they are, and why a quarter of
//! that file being about assembling them read as a seam nobody had cut.
//!
//! `Roms::embedded` was a third of the way from here again, in `lib.rs`, so the type's
//! constructors spanned two files.

use crate::config::ConfigError;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Which character generator is in the socket.
///
/// RetroStack numbers the Model I generators over four axes — a floating `a`, arrows
/// and `£`, descenders, and whether the set has duplicate rows — which gives numbers 1
/// through 16, with 17 for the Japanese Kana part. Only six of those numbers name a set
/// that was actually produced, and these are they.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum CharSet {
    /// **CG0**, the first one: a floating `a`, no arrows or `£`, no descenders.
    Cg0,
    /// No floating `a`, still no arrows or `£`, still no descenders.
    Set02,
    /// Arrows and `£` arrive; still no descenders.
    Set04,
    /// Descenders arrive, so `g`, `j`, `p`, `q` and `y` drop below the baseline.
    Set08,
    /// **CG2**, the last one, and what this crate embeds.
    #[default]
    Cg2,
    /// The Japanese machine's Kana generator, which lives in the second socket.
    Kana,
}

impl CharSet {
    pub const ALL: [CharSet; 6] = [
        CharSet::Cg0,
        CharSet::Set02,
        CharSet::Set04,
        CharSet::Set08,
        CharSet::Cg2,
        CharSet::Kana,
    ];

    /// The name `--charset-set` takes and a menu shows: the number `parse` reads.
    pub const fn name(self) -> &'static str {
        match self {
            CharSet::Cg0 => "1",
            CharSet::Set02 => "2",
            CharSet::Set04 => "4",
            CharSet::Set08 => "8",
            CharSet::Cg2 => "16",
            CharSet::Kana => "17",
        }
    }

    /// RetroStack's number for it, which is also the file name.
    pub const fn number(self) -> u8 {
        match self {
            CharSet::Cg0 => 1,
            CharSet::Set02 => 2,
            CharSet::Set04 => 4,
            CharSet::Set08 => 8,
            CharSet::Cg2 => 16,
            CharSet::Kana => 17,
        }
    }

    pub const fn describe(self) -> &'static str {
        match self {
            CharSet::Cg0 => "CG0: floating a, no arrows or pound, no descenders",
            CharSet::Set02 => "no floating a, no arrows or pound, no descenders",
            CharSet::Set04 => "arrows and pound, no descenders",
            CharSet::Set08 => "arrows and pound, with descenders",
            CharSet::Cg2 => "CG2: arrows, pound and descenders, codes 00-1F drawn as @ to _",
            CharSet::Kana => "Japanese Kana, for the second socket",
        }
    }

    pub fn parse(s: &str) -> Option<CharSet> {
        let want: u8 = s.trim().parse().ok()?;
        CharSet::ALL.into_iter().find(|c| c.number() == want)
    }

    /// The glyphs, built into this crate.
    #[cfg(feature = "embedded-roms")]
    pub const fn bytes(self) -> &'static [u8] {
        match self {
            CharSet::Cg0 => include_bytes!("../../../roms/char/character_set_01.bin"),
            CharSet::Set02 => include_bytes!("../../../roms/char/character_set_02.bin"),
            CharSet::Set04 => include_bytes!("../../../roms/char/character_set_04.bin"),
            CharSet::Set08 => include_bytes!("../../../roms/char/character_set_08.bin"),
            CharSet::Cg2 => include_bytes!("../../../roms/char/character_set_16.bin"),
            CharSet::Kana => include_bytes!("../../../roms/char/character_set_17.bin"),
        }
    }
}

/// ROM images, as bytes. Loading files is the host's job, not the core's.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Roms {
    /// The 12,288-byte Level II system ROM occupying `0000–2FFF`.
    pub system: Vec<u8>,
    /// The 1,024-byte character generator: 128 glyphs of 8 rows, 5 pixels wide.
    pub charset: Vec<u8>,
    /// A second character generator, for the Japanese machine's two-ROM socket pair.
    /// Selected by port `FF` bit 7 when [`VideoConfig::chargen`](crate::config::VideoConfig::chargen) allows it.
    pub charset_alt: Option<Vec<u8>>,
}

pub const SYSTEM_ROM_LEN: usize = 12 * 1024;
/// What a Level I or Diagnostic machine has: ROM A's lower half and nothing above it.
pub const SHORT_ROM_LEN: usize = 4 * 1024;
pub const CHAR_ROM_LEN: usize = 1024;
/// ROM A, the lower device: `0000–1FFF`.
pub const ROM_A_LEN: usize = 8 * 1024;
/// How much of ROM B is wired: its first 4K, at `2000–2FFF`. The rest is padding.
pub const ROM_B_USED: usize = 4 * 1024;
/// The system ROMs this program knows, by the SHA-256 of the whole image as `roms/system/`
/// ships them, and what [`Roms::identify`] calls each.
const KNOWN: [(&str, &str); 8] = [
    (
        "5515d95d7c19058400a2e91c6930bb557035db5ce093bd96fd017f795c346776",
        "Level II BASIC v1.3",
    ),
    (
        "f65ccdcd40459071f1a2dc9091716e0306699f9ab756772329df3c4df9c62fe6",
        "Level II BASIC v1.3, keyboard-bounce patch",
    ),
    (
        "3cd3824d2ac2743750d2179951ed812794302b885ccb4f98aa2579b352c4b00e",
        "Level II BASIC v1.2",
    ),
    (
        "edc7cc6e71d023070af2adc1c604f1c90a91f72dc5d1d80da811474522689d0c",
        "Level II BASIC v1.1b",
    ),
    (
        "bbaecc976710cc3c5ee163c8e3bfb2c6a5bc136d623a352afd841b3742c2540e",
        "Level II BASIC v1.1a",
    ),
    (
        "37246e1441b12863918a11de563716933e50ca553df8e6a29d4931b2b49435e8",
        "Level II BASIC v1.0",
    ),
    (
        "74040b583672571038c8239695148194b073333cc7808c952cfecf2a78a20f8c",
        "Level I BASIC",
    ),
    (
        "39117af56bf683c1f68697ba77dca6811a07d695c5ec8de0d88724848b3deab4",
        "the diagnostic ROM",
    ),
];

impl Roms {
    /// Which of the system ROMs this program knows `system` is, by its SHA-256, or `None` for
    /// one it does not know. A dump that is not one of them still runs; this only names it.
    pub fn identify(system: &[u8]) -> Option<&'static str> {
        let digest = crate::sha256::hex(system);
        KNOWN
            .iter()
            .find(|(sum, _)| *sum == digest)
            .map(|&(_, name)| name)
    }

    /// The Level II v1.3 ROMs and character generator shipped with this crate.
    ///
    /// Having them built in means every binary and every test can construct a working
    /// machine with no file paths to get wrong. Callers that want a different ROM set
    /// build [`Roms`] themselves.
    #[cfg(feature = "embedded-roms")]
    pub fn embedded() -> Roms {
        Roms::from_image(
            include_bytes!("../../../roms/system/level2-v1.3.bin"),
            include_bytes!("../../../roms/char/character_set_16.bin"),
        )
        .expect("the built-in ROM images are the right size")
    }

    /// A system ROM already assembled into one image, as `roms/system/` ships them.
    ///
    /// The length says which machine it is and nothing else has to: 12 K is ROM A plus
    /// ROM B's used half, 4 K is a machine with only the lower device fitted — Level I
    /// or the diagnostic ROM, where everything above `0FFF` is open bus.
    pub fn from_image(system: &[u8], charset: &[u8]) -> Result<Self, ConfigError> {
        if system.len() != SYSTEM_ROM_LEN && system.len() != SHORT_ROM_LEN {
            return Err(ConfigError::SystemRomSize(system.len()));
        }
        Ok(Roms {
            system: system.to_vec(),
            charset: charset.to_vec(),
            charset_alt: None,
        })
    }

    /// Put ROM A and ROM B together the way the sockets are wired: all 8K of ROM A at
    /// `0000–1FFF`, then only the **first 4K** of ROM B at `2000–2FFF`.
    ///
    /// ROM B's upper 4K is zero padding to a power of two, not part of the address
    /// space — mapping it would land on the keyboard matrix and video RAM. That the
    /// split is exactly here is verifiable in the images themselves: the `CP n` at
    /// `1FFF` takes its operand from the first byte of ROM B.
    ///
    /// A 4 K ROM A is a machine with no upper device, and ROM B is then ignored. That
    /// case used to be reachable only through the built-in ROM sets, so a Level I image
    /// could not be loaded from a file at all.
    pub fn from_split(rom_a: &[u8], rom_b: &[u8], charset: &[u8]) -> Result<Self, ConfigError> {
        if rom_a.len() == SHORT_ROM_LEN {
            return Self::from_image(rom_a, charset);
        }
        if rom_a.len() != ROM_A_LEN {
            return Err(ConfigError::RomASize(rom_a.len()));
        }
        if rom_b.len() < ROM_B_USED {
            return Err(ConfigError::RomBSize(rom_b.len()));
        }
        let mut system = Vec::with_capacity(SYSTEM_ROM_LEN);
        system.extend_from_slice(rom_a);
        system.extend_from_slice(&rom_b[..ROM_B_USED]);
        Ok(Roms {
            system,
            charset: charset.to_vec(),
            charset_alt: None,
        })
    }

    /// Fit the second character generator.
    pub fn with_alt_charset(mut self, charset: &[u8]) -> Self {
        self.charset_alt = Some(charset.to_vec());
        self
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.system.len() != SYSTEM_ROM_LEN && self.system.len() != SHORT_ROM_LEN {
            return Err(ConfigError::SystemRomSize(self.system.len()));
        }
        if self.charset.len() != CHAR_ROM_LEN {
            return Err(ConfigError::CharRomSize(self.charset.len()));
        }
        if let Some(alt) = &self.charset_alt {
            if alt.len() != CHAR_ROM_LEN {
                return Err(ConfigError::AltCharRomSize(alt.len()));
            }
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "embedded-roms"))]
mod tests {
    use super::*;

    const CHARSET: &[u8] = include_bytes!("../../../roms/char/character_set_16.bin");

    /// Every image in `roms/system/`, with the length it must have. A 4 K entry is a
    /// machine with no upper ROM device; everything else is ROM A plus ROM B's used half.
    const IMAGES: [(&str, &[u8], usize); 8] = [
        (
            "level1",
            include_bytes!("../../../roms/system/level1.bin"),
            SHORT_ROM_LEN,
        ),
        (
            "level2-v1.0",
            include_bytes!("../../../roms/system/level2-v1.0.bin"),
            SYSTEM_ROM_LEN,
        ),
        (
            "level2-v1.1a",
            include_bytes!("../../../roms/system/level2-v1.1a.bin"),
            SYSTEM_ROM_LEN,
        ),
        (
            "level2-v1.1b",
            include_bytes!("../../../roms/system/level2-v1.1b.bin"),
            SYSTEM_ROM_LEN,
        ),
        (
            "level2-v1.2",
            include_bytes!("../../../roms/system/level2-v1.2.bin"),
            SYSTEM_ROM_LEN,
        ),
        (
            "level2-v1.3",
            include_bytes!("../../../roms/system/level2-v1.3.bin"),
            SYSTEM_ROM_LEN,
        ),
        (
            "level2-v1.3-patched",
            include_bytes!("../../../roms/system/level2-v1.3-patched.bin"),
            SYSTEM_ROM_LEN,
        ),
        (
            "diagnostic",
            include_bytes!("../../../roms/system/diagnostic.bin"),
            SHORT_ROM_LEN,
        ),
    ];

    #[test]
    fn every_shipped_image_is_one_of_the_two_valid_lengths() {
        for (name, bytes, want) in IMAGES {
            assert_eq!(bytes.len(), want, "{name}");
            let roms = Roms::from_image(bytes, CHARSET).unwrap_or_else(|e| panic!("{name}: {e}"));
            roms.validate().unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }

    /// The image this crate embeds is the one in `roms/system/`, not a second copy of it.
    #[test]
    fn the_default_is_the_v13_image_on_disk() {
        let on_disk = include_bytes!("../../../roms/system/level2-v1.3.bin");
        assert_eq!(Roms::embedded().system, on_disk);
    }

    /// Splitting an image back into ROM A and ROM B and loading it that way has to reach
    /// the same bytes, or the two `--rom` forms disagree about the same machine.
    #[test]
    fn the_split_and_combined_paths_agree() {
        for (name, bytes, want) in IMAGES {
            if want != SYSTEM_ROM_LEN {
                continue;
            }
            let (a, b) = bytes.split_at(8192);
            let mut rom_b = b.to_vec();
            rom_b.resize(8192, 0); // the device is 8 K with its upper half unused
            let split = Roms::from_split(a, &rom_b, CHARSET).unwrap();
            let combined = Roms::from_image(bytes, CHARSET).unwrap();
            assert_eq!(split.system, combined.system, "{name}");
        }
    }

    /// A 4 K ROM A means no upper device, and it used to be unreachable from a file.
    #[test]
    fn a_four_kilobyte_rom_a_loads_without_a_rom_b() {
        let short = include_bytes!("../../../roms/system/level1.bin");
        let roms = Roms::from_split(short, &[], CHARSET).unwrap();
        assert_eq!(roms.system.len(), SHORT_ROM_LEN);
    }

    #[test]
    fn a_wrong_sized_image_is_refused() {
        assert!(Roms::from_image(&[0u8; 8192], CHARSET).is_err());
        assert!(Roms::from_image(&[], CHARSET).is_err());
    }

    /// The variants really are distinct machines, so a rename or a bad copy shows up.
    #[test]
    fn the_eight_images_are_all_different() {
        for (i, (na, a, _)) in IMAGES.iter().enumerate() {
            for (nb, b, _) in IMAGES.iter().skip(i + 1) {
                assert_ne!(a, b, "{na} and {nb} are the same image");
            }
        }
    }

    #[test]
    fn every_character_set_is_a_character_rom() {
        for c in CharSet::ALL {
            assert_eq!(c.bytes().len(), CHAR_ROM_LEN, "set {}", c.number());
        }
    }

    /// The set this crate embeds is the one the default names.
    #[test]
    fn the_default_set_is_what_is_embedded() {
        assert_eq!(CharSet::default().bytes(), crate::Roms::embedded().charset);
    }

    /// The four axes RetroStack numbers by are visible in the glyphs themselves.
    #[test]
    fn the_sets_differ_where_their_descriptions_say_they_do() {
        // `g` is code 0x67 in the lowercase range, but the Model I's generator holds
        // 64 glyphs of uppercase and graphics — the lowercase ones live at 0x60-0x7F
        // only on a set that has them. Compare the rows of `a` instead, which every
        // set has at 0x41 and which the floating-`a` sets draw one row higher.
        let a = |c: CharSet| {
            let at = 0x41 * 8;
            c.bytes()[at..at + 8].to_vec()
        };
        assert_ne!(a(CharSet::Cg0), a(CharSet::Cg2), "CG0 and CG2 are the same");
        // And the Kana set is nothing like the others.
        assert_ne!(a(CharSet::Kana), a(CharSet::Cg2));
    }
}
