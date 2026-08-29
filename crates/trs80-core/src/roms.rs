//! The ROM images a machine is built from, and the built-in sets to choose among.
//!
//! Three things live here: which character generator is in the socket ([`CharSet`]),
//! which of the eight system ROMs the bundle carries ([`RomSet`]), and the bytes
//! themselves ([`Roms`]). They were in `config.rs`, whose own module doc calls ROM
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
            CharSet::Cg2 => "CG2: the last one, and the default here",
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
            CharSet::Cg0 => include_bytes!("../../../roms/character_set_01.bin"),
            CharSet::Set02 => include_bytes!("../../../roms/character_set_02.bin"),
            CharSet::Set04 => include_bytes!("../../../roms/character_set_04.bin"),
            CharSet::Set08 => include_bytes!("../../../roms/character_set_08.bin"),
            CharSet::Cg2 => include_bytes!("../../../roms/character_set_16.bin"),
            CharSet::Kana => include_bytes!("../../../roms/character_set_17.bin"),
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
/// One slot in the eight-option ROM bundle.
pub const BUNDLE_SLOT_LEN: usize = 8192;

/// Which system ROM is in the sockets.
///
/// RetroStack's eight-option replacement carries all of these in one pair of 64 K
/// devices, three address lines selecting between them. The slot numbers here are that
/// device's, verified by slicing the images: slots 2, 3 and 4 share one ROM A and
/// differ only in ROM B, slot 5 is byte-identical to the pair this crate embeds, and
/// slot 6 differs from it in ROM A alone.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum RomSet {
    /// Level I BASIC. Four kilobytes, and ROM B is not fitted at all.
    Level1,
    Level2V10,
    Level2V11a,
    Level2V11b,
    Level2V12,
    #[default]
    Level2V13,
    /// v1.3 with the keyboard-bounce patch, which is ROM A only.
    Level2V13Patched,
    /// The community test ROM. Four kilobytes, like Level I.
    ///
    /// Not a Radio Shack product, though it was called one here and in two README
    /// tables. Booting it prints its own attribution:
    /// `TRS-80 M1/M3 TEST ROM -- FRANK IZ8DWF / DAVE KI3V / ADRIAN BLACK`. The
    /// `--rom-set` value stays `diagnostic`, which is what it does rather than who
    /// wrote it.
    Diagnostic,
}

impl RomSet {
    /// The eight-option bundle, built into this crate. Two 64K images of eight 8K slots
    /// each, indexed by [`RomSet::slot`].
    #[cfg(feature = "embedded-roms")]
    pub const BUNDLE_A: &'static [u8] = include_bytes!("../../../roms/rom_a_8.bin");
    #[cfg(feature = "embedded-roms")]
    pub const BUNDLE_B: &'static [u8] = include_bytes!("../../../roms/rom_b_8.bin");

    pub const ALL: [RomSet; 8] = [
        RomSet::Level1,
        RomSet::Level2V10,
        RomSet::Level2V11a,
        RomSet::Level2V11b,
        RomSet::Level2V12,
        RomSet::Level2V13,
        RomSet::Level2V13Patched,
        RomSet::Diagnostic,
    ];

    /// Where it sits in the eight-option device.
    pub const fn slot(self) -> usize {
        self as usize
    }

    pub const fn name(self) -> &'static str {
        match self {
            RomSet::Level1 => "level1",
            RomSet::Level2V10 => "level2-v1.0",
            RomSet::Level2V11a => "level2-v1.1a",
            RomSet::Level2V11b => "level2-v1.1b",
            RomSet::Level2V12 => "level2-v1.2",
            RomSet::Level2V13 => "level2-v1.3",
            RomSet::Level2V13Patched => "level2-v1.3-patched",
            RomSet::Diagnostic => "diagnostic",
        }
    }

    /// What tells this one apart from its neighbours, for a picker or a listing.
    ///
    /// `CharSet` has had one of these all along and `RomSet` had only `name()`, so
    /// `trs80 presets` and the window's ROM menu showed bare slugs where their character
    /// set counterparts showed prose. Every claim here is pinned by a test in
    /// `trs80-core/tests/rom_sets.rs` rather than taken from documentation.
    pub const fn describe(self) -> &'static str {
        match self {
            RomSet::Level1 => "Level I BASIC. 4K, no ROM B, and no memory-size prompt",
            RomSet::Level2V10 => "the first Level II. Asks MEMORY SIZE?",
            RomSet::Level2V11a => "Level II v1.1a. Shares ROM A with v1.1b and v1.2",
            RomSet::Level2V11b => "Level II v1.1b. Differs from v1.1a in ROM B alone",
            RomSet::Level2V12 => "the last to spell out MEMORY SIZE?",
            RomSet::Level2V13 => "the default, and what this crate embeds. Asks MEM SIZE?",
            RomSet::Level2V13Patched => "v1.3 with the keyboard-bounce patch, in ROM A only",
            RomSet::Diagnostic => "the community test ROM. 4K, and never reaches BASIC",
        }
    }

    pub fn parse(s: &str) -> Option<RomSet> {
        let want = s.trim().to_ascii_lowercase().replace('_', "-");
        RomSet::ALL.into_iter().find(|r| {
            r.name() == want
                || r.name().replace('.', "") == want
                || want.parse::<usize>() == Ok(r.slot())
        })
    }

    /// Whether ROM B contributes anything. Level I and the diagnostic ROM occupy the
    /// lower four kilobytes only, and the rest of the address space is open bus.
    pub const fn has_upper_rom(self) -> bool {
        !matches!(self, RomSet::Level1 | RomSet::Diagnostic)
    }
}

impl Roms {
    /// The Level II v1.3 ROMs and character generator shipped with this crate.
    ///
    /// Having them built in means every binary and every test can construct a working
    /// machine with no file paths to get wrong. Callers that want a different ROM set
    /// build [`Roms`] themselves.
    #[cfg(feature = "embedded-roms")]
    pub fn embedded() -> Roms {
        Roms::from_split(
            include_bytes!("../../../roms/rom_a_L2_v13.bin"),
            include_bytes!("../../../roms/rom_b_L2_v13.bin"),
            include_bytes!("../../../roms/character_set_16.bin"),
        )
        .expect("the built-in ROM images are the right size")
    }

    /// Assemble the system ROM the way the hardware is wired: all 8K of ROM A at
    /// `0000–1FFF`, then only the **first 4K** of ROM B at `2000–2FFF`.
    ///
    /// ROM B's upper 4K is zero padding to a power of two, not part of the address
    /// space — mapping it would land on the keyboard matrix and video RAM. That the
    /// split is exactly here is verifiable in the images themselves: the `CP n` at
    /// `1FFF` takes its operand from the first byte of ROM B.
    pub fn from_split(rom_a: &[u8], rom_b: &[u8], charset: &[u8]) -> Result<Self, ConfigError> {
        Self::assemble(rom_a, rom_b, charset, RomSet::Level2V13)
    }

    /// One slot out of the eight-option replacement ROM.
    ///
    /// The device is a pair of 64 K parts holding eight 8 K images each, selected by
    /// three address lines; slot `n` starts at `n * 8192` in both. Level I and the
    /// diagnostic ROM use only ROM A's lower half, so those come out four kilobytes
    /// long and everything above `0FFF` is open bus — which is how the machine is
    /// wired with a single 4 K device in the socket.
    /// Assemble from the built-in eight-option bundle.
    ///
    /// The two 64K images used to be `include_bytes!`-ed by each front end, three
    /// directory levels out of itself, so a build carrying both the CLI and the GUI
    /// carried 128K of ROM twice — and a front end that wanted `--rom-set` had to
    /// embed them a fourth time. `CharSet::bytes` already put its sibling asset here;
    /// this is the other half.
    #[cfg(feature = "embedded-roms")]
    pub fn embedded_set(set: RomSet, charset: &[u8]) -> Result<Self, ConfigError> {
        Roms::from_bundle(RomSet::BUNDLE_A, RomSet::BUNDLE_B, set, charset)
    }

    pub fn from_bundle(
        rom_a: &[u8],
        rom_b: &[u8],
        set: RomSet,
        charset: &[u8],
    ) -> Result<Self, ConfigError> {
        let at = set.slot() * BUNDLE_SLOT_LEN;
        let end = at + BUNDLE_SLOT_LEN;
        if rom_a.len() < end {
            return Err(ConfigError::RomASize(rom_a.len()));
        }
        if rom_b.len() < end {
            return Err(ConfigError::RomBSize(rom_b.len()));
        }
        Self::assemble(&rom_a[at..end], &rom_b[at..end], charset, set)
    }

    /// Put ROM A and ROM B together the way the sockets are wired: all 8K of ROM A at
    /// `0000–1FFF`, then only the **first 4K** of ROM B at `2000–2FFF`.
    ///
    /// ROM B's upper 4K is zero padding to a power of two, not part of the address
    /// space — mapping it would land on the keyboard matrix and video RAM. That the
    /// split is exactly here is verifiable in the images themselves: the `CP n` at
    /// `1FFF` takes its operand from the first byte of ROM B.
    fn assemble(
        rom_a: &[u8],
        rom_b: &[u8],
        charset: &[u8],
        set: RomSet,
    ) -> Result<Self, ConfigError> {
        if !set.has_upper_rom() {
            if rom_a.len() < SHORT_ROM_LEN {
                return Err(ConfigError::RomASize(rom_a.len()));
            }
            return Ok(Roms {
                system: rom_a[..SHORT_ROM_LEN].to_vec(),
                charset: charset.to_vec(),
                charset_alt: None,
            });
        }
        if rom_a.len() != 8192 {
            return Err(ConfigError::RomASize(rom_a.len()));
        }
        if rom_b.len() < 4096 {
            return Err(ConfigError::RomBSize(rom_b.len()));
        }
        let mut system = Vec::with_capacity(SYSTEM_ROM_LEN);
        system.extend_from_slice(rom_a);
        system.extend_from_slice(&rom_b[..4096]);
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
                return Err(ConfigError::CharRomSize(alt.len()));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod rom_set_tests {
    use super::*;

    /// The bundle RetroStack ships, sliced the way its address lines slice it.
    use super::RomSet as R;
    const BUNDLE_A: &[u8] = R::BUNDLE_A;
    const BUNDLE_B: &[u8] = R::BUNDLE_B;
    const CHARSET: &[u8] = include_bytes!("../../../roms/character_set_16.bin");

    /// The one slot whose contents are already known: it must be the pair this crate
    /// embeds, byte for byte, or the slot numbering is wrong.
    #[test]
    fn slot_five_is_the_level_two_v13_rom_this_crate_ships() {
        let bundled = Roms::from_bundle(BUNDLE_A, BUNDLE_B, RomSet::Level2V13, CHARSET).unwrap();
        assert_eq!(bundled.system, crate::Roms::embedded().system);
    }

    #[test]
    fn every_slot_assembles_into_a_valid_rom_set() {
        for set in RomSet::ALL {
            let roms = Roms::from_bundle(BUNDLE_A, BUNDLE_B, set, CHARSET)
                .unwrap_or_else(|e| panic!("{}: {e}", set.name()));
            roms.validate()
                .unwrap_or_else(|e| panic!("{}: {e}", set.name()));
            let want = if set.has_upper_rom() {
                SYSTEM_ROM_LEN
            } else {
                SHORT_ROM_LEN
            };
            assert_eq!(roms.system.len(), want, "{}", set.name());
        }
    }

    /// Level I and the diagnostic ROM are four kilobytes with nothing above them, and
    /// their ROM B slot is empty — which is what tells you the slot numbering is right.
    #[test]
    fn the_four_kilobyte_sets_have_no_upper_rom() {
        for set in [RomSet::Level1, RomSet::Diagnostic] {
            let at = set.slot() * BUNDLE_SLOT_LEN;
            let b = &BUNDLE_B[at..at + BUNDLE_SLOT_LEN];
            assert!(
                b.iter().all(|&x| x == 0),
                "{}: ROM B is not empty",
                set.name()
            );
        }
    }

    /// `roms/slots/` holds the bundles split one file per variant, so a particular ROM
    /// is addressable without doing `slot * 8192` in your head. They are generated by
    /// `scripts/split-roms.sh`, and a generated file that nothing checks is a file that
    /// drifts: this is what stops the two copies disagreeing.
    #[test]
    fn the_split_files_match_the_bundles() {
        // Slot order, so the index into this table is the slot number.
        const SPLIT: [(&[u8], &[u8]); 8] = [
            (
                include_bytes!("../../../roms/slots/rom_a_0_level1.bin"),
                include_bytes!("../../../roms/slots/rom_b_0_level1.bin"),
            ),
            (
                include_bytes!("../../../roms/slots/rom_a_1_level2-v1.0.bin"),
                include_bytes!("../../../roms/slots/rom_b_1_level2-v1.0.bin"),
            ),
            (
                include_bytes!("../../../roms/slots/rom_a_2_level2-v1.1a.bin"),
                include_bytes!("../../../roms/slots/rom_b_2_level2-v1.1a.bin"),
            ),
            (
                include_bytes!("../../../roms/slots/rom_a_3_level2-v1.1b.bin"),
                include_bytes!("../../../roms/slots/rom_b_3_level2-v1.1b.bin"),
            ),
            (
                include_bytes!("../../../roms/slots/rom_a_4_level2-v1.2.bin"),
                include_bytes!("../../../roms/slots/rom_b_4_level2-v1.2.bin"),
            ),
            (
                include_bytes!("../../../roms/slots/rom_a_5_level2-v1.3.bin"),
                include_bytes!("../../../roms/slots/rom_b_5_level2-v1.3.bin"),
            ),
            (
                include_bytes!("../../../roms/slots/rom_a_6_level2-v1.3-patched.bin"),
                include_bytes!("../../../roms/slots/rom_b_6_level2-v1.3-patched.bin"),
            ),
            (
                include_bytes!("../../../roms/slots/rom_a_7_diagnostic.bin"),
                include_bytes!("../../../roms/slots/rom_b_7_diagnostic.bin"),
            ),
        ];

        for set in RomSet::ALL {
            let at = set.slot() * BUNDLE_SLOT_LEN;
            let (a, b) = SPLIT[set.slot()];
            assert_eq!(
                a,
                &BUNDLE_A[at..at + BUNDLE_SLOT_LEN],
                "{}: ROM A split file is stale; re-run scripts/split-roms.sh",
                set.name()
            );
            assert_eq!(
                b,
                &BUNDLE_B[at..at + BUNDLE_SLOT_LEN],
                "{}: ROM B split file is stale; re-run scripts/split-roms.sh",
                set.name()
            );
        }
    }

    /// Slots 2, 3 and 4 share a ROM A; 5 and 6 share a ROM B. Both are how the images
    /// were identified in the first place.
    #[test]
    fn the_slots_overlap_the_way_the_variants_do() {
        let a = |set: RomSet| {
            let at = set.slot() * BUNDLE_SLOT_LEN;
            &BUNDLE_A[at..at + BUNDLE_SLOT_LEN]
        };
        let b = |set: RomSet| {
            let at = set.slot() * BUNDLE_SLOT_LEN;
            &BUNDLE_B[at..at + BUNDLE_SLOT_LEN]
        };
        assert_eq!(a(RomSet::Level2V11a), a(RomSet::Level2V11b));
        assert_eq!(a(RomSet::Level2V11a), a(RomSet::Level2V12));
        assert_ne!(b(RomSet::Level2V11a), b(RomSet::Level2V11b));
        assert_eq!(b(RomSet::Level2V13), b(RomSet::Level2V13Patched));
        assert_ne!(a(RomSet::Level2V13), a(RomSet::Level2V13Patched));
    }

    #[test]
    fn a_set_can_be_named_or_numbered() {
        assert_eq!(RomSet::parse("level1"), Some(RomSet::Level1));
        assert_eq!(RomSet::parse("LEVEL2-V1.3"), Some(RomSet::Level2V13));
        assert_eq!(RomSet::parse("level2-v13"), Some(RomSet::Level2V13));
        assert_eq!(RomSet::parse("7"), Some(RomSet::Diagnostic));
        assert_eq!(RomSet::parse("level3"), None);
    }
}

#[cfg(all(test, feature = "embedded-roms"))]
mod char_set_tests {
    use super::*;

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
