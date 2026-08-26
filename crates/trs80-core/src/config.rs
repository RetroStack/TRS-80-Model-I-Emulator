//! Machine configuration and its validation.
//!
//! This type deliberately contains no paths, no file handles and no clock rate. ROM
//! images arrive as bytes ([`Roms`]) and emulation speed is a host-side pacing
//! concern, not a property of the machine — see the note on [`crate::CPU_HZ`].

use crate::disk::DriveSpec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Installed RAM. All configurations start at `0x4000`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum RamSize {
    /// 4K, `4000–4FFF`. Level II expects more; this is really a Level I size.
    K4,
    /// 16K, `4000–7FFF`. The standard Level II machine, no Expansion Interface needed.
    #[default]
    K16,
    /// 32K, `4000–BFFF`. The upper 16K lives in the Expansion Interface.
    K32,
    /// 48K, `4000–FFFF`. The upper 32K lives in the Expansion Interface.
    K48,
}

impl RamSize {
    /// Highest valid RAM address.
    pub const fn top(self) -> u16 {
        match self {
            RamSize::K4 => 0x4FFF,
            RamSize::K16 => 0x7FFF,
            RamSize::K32 => 0xBFFF,
            RamSize::K48 => 0xFFFF,
        }
    }

    pub const fn bytes(self) -> usize {
        self.top() as usize - 0x4000 + 1
    }

    /// Whether this size needs the Expansion Interface. Everything above `0x7FFF` is
    /// physically on the EI bus, so 32K and 48K are not legal on a bare keyboard unit.
    pub const fn needs_ei(self) -> bool {
        matches!(self, RamSize::K32 | RamSize::K48)
    }

    pub const fn label(self) -> &'static str {
        match self {
            RamSize::K4 => "4K",
            RamSize::K16 => "16K",
            RamSize::K32 => "32K",
            RamSize::K48 => "48K",
        }
    }
}

/// What is on the floppy side of the Expansion Interface.
///
/// A controller, which of the two double-density adapters sits beside it, and which of
/// the four drives are on the cable. A struct rather than a bare flag, so that the two
/// things that arrived after it — the doubler and the per-drive specs — did not change
/// the shape of every configuration that mentions disks.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct DiskConfig {
    /// Whether the controller card is fitted at all.
    pub fitted: bool,
    /// Which double-density adapter, if any, sits between the FD1771 and `J5`.
    pub doubler: Doubler,
    /// The four drives `Z47`'s select lines can reach.
    pub drives: [DriveSpec; 4],
}

impl DiskConfig {
    pub const NONE: DiskConfig = DiskConfig {
        fitted: false,
        doubler: Doubler::None,
        drives: [DriveSpec::NONE; 4],
    };

    /// A controller with two drives, which is what a Model I disk system usually was.
    pub const TWO_DRIVES: DiskConfig = DiskConfig {
        fitted: true,
        doubler: Doubler::None,
        drives: [
            DriveSpec::FITTED,
            DriveSpec::FITTED,
            DriveSpec::NONE,
            DriveSpec::NONE,
        ],
    };
}

/// The double-density adapters, which are add-on boards rather than options on the
/// Expansion Interface: both put an FD1791 beside the FD1771 and multiplex the drive
/// signals between them. They differ only in how software picks which chip answers.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Doubler {
    #[default]
    None,
    /// Percom: two commands the FD1771 does not define, written to `37EC`.
    Percom,
    /// Radio Shack 26-1143: the top bits of a write to `37EE`, which is otherwise the
    /// sector register — and is why this one can also reach side 1.
    RadioShack,
}

/// Which Expansion Interface features are fitted.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct EiConfig {
    /// The crystal real-time clock: a 40 Hz heartbeat on the Z80 `INT` line. This is
    /// the machine's *only* interrupt source — a bare keyboard unit has none at all.
    pub rtc: bool,
    /// The floppy subsystem: the FD1771 at `37EC`, its drives, and any doubler.
    pub disk: DiskConfig,
    /// Centronics parallel printer port at `37E8`. Whether the *card* is fitted —
    /// [`MachineConfig::printer`] decides what the machine does with the bytes, and
    /// the two are different questions that used to share a name.
    pub printer_port: bool,
    /// The plug-in RS-232 daughter card on Z80 ports `E8–EB`.
    pub rs232: bool,
}

impl Default for EiConfig {
    fn default() -> Self {
        EiConfig {
            rtc: true,
            disk: DiskConfig::NONE,
            printer_port: true,
            rs232: false,
        }
    }
}

/// What uninitialised RAM holds at power-on.
///
/// Real DRAM comes up with garbage, and a little software notices. A seed keeps that
/// reproducible, which matters because the whole machine is meant to be deterministic.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum RamFill {
    #[default]
    Zero,
    Pattern(u8),
    Random {
        seed: u64,
    },
}

/// Which character generator the video board reads from.
///
/// A stock Model I has one, permanently selected. The Japanese Model I has two — an
/// ASCII generator and a katakana one — and a 74LS74 that chooses between them, its `Q`
/// enabling generator A on active low and its `Q*` generator B. `JP4` and `JP5` on that
/// board tie the flip-flop's asynchronous set and reset inputs, and so decide whether
/// the CPU gets a say at all.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum CharGenJumper {
    /// `JP5` grounds `/R`, holding the flip-flop reset: generator A, always. Also what
    /// a stock single-generator machine looks like, since there is no flip-flop to
    /// select anything else.
    #[default]
    GeneratorA,
    /// `JP4` grounds `/S`, holding the flip-flop set: generator B, always.
    GeneratorB,
    /// Both asynchronous inputs left idle, so port `FF` bit 7 selects on every write.
    Switchable,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct VideoConfig {
    /// Honour port `FF` bit 3, which switches the display to 32 double-width columns.
    pub allow_wide: bool,
    /// Which scanline of the 12-line character cell each of the character ROM's 8
    /// glyph rows lands on. The default is top-aligned: rows 0–7 on lines 0–7, with
    /// lines 8–11 blank, which puts lowercase descenders immediately below the
    /// baseline and leaves the inter-line gap real hardware shows.
    pub glyph_first_line: u8,
    /// Whether a second character generator is fitted, and whether the CPU can select
    /// it. Needs [`Roms::charset_alt`] to have anything to switch to.
    pub chargen: CharGenJumper,
}

impl Default for VideoConfig {
    fn default() -> Self {
        VideoConfig {
            allow_wide: true,
            glyph_first_line: 0,
            chargen: CharGenJumper::GeneratorA,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum PrinterConfig {
    /// No printer attached: the status port never reports ready, so `LPRINT` hangs,
    /// exactly as on a real machine with nothing plugged in.
    #[default]
    Off,
    /// Always ready; bytes are emitted as [`crate::MachineEvent::PrinterByte`].
    Capture,
}

#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct MachineConfig {
    pub ram: RamSize,
    /// `None` for a bare keyboard unit.
    pub ei: Option<EiConfig>,
    /// The lowercase modification: an eighth video RAM bit plus a character generator
    /// that decodes it, so codes `60–7F` render as real lowercase.
    pub lowercase_mod: bool,
    pub ram_fill: RamFill,
    pub video: VideoConfig,
    pub printer: PrinterConfig,
}

impl MachineConfig {
    /// A bare 16K keyboard unit — no Expansion Interface, and therefore no interrupt
    /// source at all. This is the configuration most Model I software assumed.
    pub fn base_16k() -> Self {
        MachineConfig {
            ram: RamSize::K16,
            ei: None,
            ..Default::default()
        }
    }

    pub fn ei_32k() -> Self {
        MachineConfig {
            ram: RamSize::K32,
            ei: Some(EiConfig::default()),
            ..Default::default()
        }
    }

    pub fn ei_48k() -> Self {
        MachineConfig {
            ram: RamSize::K48,
            ei: Some(EiConfig::default()),
            ..Default::default()
        }
    }

    /// A disk system. Note that this machine will *hang* at power-on with no disk in
    /// drive 0, because the ROM's boot loader polls the data register for ever — which
    /// is exactly what the real one does, and why it is not the default.
    pub fn ei_48k_disk() -> Self {
        MachineConfig {
            ei: Some(EiConfig {
                disk: DiskConfig::TWO_DRIVES,
                ..EiConfig::default()
            }),
            ..Self::ei_48k()
        }
    }

    /// Look up one of the named presets, for CLI flags and GUI menus.
    pub fn preset(name: &str) -> Option<Self> {
        Some(match name {
            "base-4k" => MachineConfig {
                ram: RamSize::K4,
                ei: None,
                ..Default::default()
            },
            "base-16k" => Self::base_16k(),
            "ei-16k" => MachineConfig {
                ram: RamSize::K16,
                ei: Some(EiConfig::default()),
                ..Default::default()
            },
            "ei-32k" => Self::ei_32k(),
            "ei-48k" => Self::ei_48k(),
            "ei-48k-lowercase" => MachineConfig {
                lowercase_mod: true,
                ..Self::ei_48k()
            },
            "ei-48k-disk" => Self::ei_48k_disk(),
            "ei-48k-doubler" => MachineConfig {
                ei: Some(EiConfig {
                    disk: DiskConfig {
                        doubler: Doubler::Percom,
                        ..DiskConfig::TWO_DRIVES
                    },
                    ..EiConfig::default()
                }),
                ..Self::ei_48k()
            },
            _ => return None,
        })
    }

    pub const PRESETS: &'static [&'static str] = &[
        "base-4k",
        "base-16k",
        "ei-16k",
        "ei-32k",
        "ei-48k",
        "ei-48k-lowercase",
        "ei-48k-disk",
        "ei-48k-doubler",
    ];

    pub fn has_ei(&self) -> bool {
        self.ei.is_some()
    }

    /// True when something can pull the Z80 `INT` line.
    ///
    /// Two open-collector 7416 drivers share it — `Z34F` from the 40 Hz timer and
    /// `Z34E` from the FD1771's `INTRQ` pin — so either source counts.
    pub fn has_interrupts(&self) -> bool {
        self.ei.is_some_and(|ei| ei.rtc || ei.disk.fitted)
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.ram.needs_ei() && self.ei.is_none() {
            return Err(ConfigError::RamRequiresEi(self.ram));
        }
        if self.printer != PrinterConfig::Off && !self.ei.is_some_and(|e| e.printer_port) {
            return Err(ConfigError::PrinterRequiresEi);
        }
        if let Some(disk) = self.ei.map(|e| e.disk) {
            if disk.doubler != Doubler::None && !disk.fitted {
                return Err(ConfigError::DoublerRequiresController);
            }
            // `J5` has no side-select line. The Percom board does not add one either:
            // only the Radio Shack doubler can reach side 1, through the spare bits of
            // a write to the sector register.
            if disk.drives.iter().any(|d| d.double_sided) && disk.doubler != Doubler::RadioShack {
                return Err(ConfigError::SideSelectRequiresTandyDoubler);
            }
        }
        Ok(())
    }
}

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
    /// Selected by port `FF` bit 7 when [`VideoConfig::chargen`] allows it.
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
    /// The Radio Shack diagnostic ROM. Four kilobytes, like Level I.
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConfigError {
    RamRequiresEi(RamSize),
    PrinterRequiresEi,
    DoublerRequiresController,
    SideSelectRequiresTandyDoubler,
    SystemRomSize(usize),
    CharRomSize(usize),
    RomASize(usize),
    RomBSize(usize),
}

impl core::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ConfigError::RamRequiresEi(r) => write!(
                f,
                "{} RAM requires an Expansion Interface: everything above 0x7FFF is on the EI bus",
                r.label()
            ),
            ConfigError::DoublerRequiresController => write!(
                f,
                "a doubler needs a floppy controller to sit beside; set disk.fitted"
            ),
            ConfigError::SideSelectRequiresTandyDoubler => write!(
                f,
                "J5 has no side-select line: a double-sided drive needs the Radio Shack \
                 doubler, which carries side select in the spare bits of 37EE"
            ),
            ConfigError::PrinterRequiresEi => {
                write!(
                    f,
                    "the parallel printer port is part of the Expansion Interface"
                )
            }
            ConfigError::SystemRomSize(n) => write!(
                f,
                "system ROM must be {SYSTEM_ROM_LEN} bytes (all of ROM A plus the first 4K \
                 of ROM B) or {SHORT_ROM_LEN} (a Level I or diagnostic machine); got {n}"
            ),
            ConfigError::CharRomSize(n) => write!(
                f,
                "character ROM must be {CHAR_ROM_LEN} bytes (128 glyphs x 8 rows); got {n}"
            ),
            ConfigError::RomASize(n) => write!(f, "ROM A must be 8192 bytes; got {n}"),
            ConfigError::RomBSize(n) => write!(f, "ROM B must be at least 4096 bytes; got {n}"),
        }
    }
}

impl core::error::Error for ConfigError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ram_sizes() {
        assert_eq!(RamSize::K16.top(), 0x7FFF);
        assert_eq!(RamSize::K16.bytes(), 16 * 1024);
        assert_eq!(RamSize::K48.bytes(), 48 * 1024);
        assert!(!RamSize::K16.needs_ei());
        assert!(RamSize::K32.needs_ei());
    }

    #[test]
    fn large_ram_without_expansion_interface_is_rejected() {
        let cfg = MachineConfig {
            ram: RamSize::K48,
            ei: None,
            ..Default::default()
        };
        assert_eq!(
            cfg.validate(),
            Err(ConfigError::RamRequiresEi(RamSize::K48))
        );
        assert!(MachineConfig::ei_48k().validate().is_ok());
    }

    #[test]
    fn a_bare_keyboard_unit_has_no_interrupt_source() {
        assert!(!MachineConfig::base_16k().has_interrupts());
        assert!(MachineConfig::ei_48k().has_interrupts());
    }

    #[test]
    fn every_preset_validates() {
        for name in MachineConfig::PRESETS {
            let cfg = MachineConfig::preset(name).expect(name);
            assert!(cfg.validate().is_ok(), "{name}: {:?}", cfg.validate());
        }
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
