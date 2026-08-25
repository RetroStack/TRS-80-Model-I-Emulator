//! Machine configuration and its validation.
//!
//! This type deliberately contains no paths, no file handles and no clock rate. ROM
//! images arrive as bytes ([`Roms`]) and emulation speed is a host-side pacing
//! concern, not a property of the machine — see the note on [`crate::CPU_HZ`].

use alloc::vec::Vec;
use crate::disk::DriveSpec;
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

/// The floppy controller seam.
///
/// The address space decodes and the drive-select latch works; there is no FD1771
/// behind it. This exists as a struct rather than a bare flag so that adding one does
/// not change the shape of every configuration that mentions disks — which is what
/// "the seams are cut" has to mean if it is to mean anything.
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
pub const CHAR_ROM_LEN: usize = 1024;

impl Roms {
    /// Assemble the system ROM the way the hardware is wired: all 8K of ROM A at
    /// `0000–1FFF`, then only the **first 4K** of ROM B at `2000–2FFF`.
    ///
    /// ROM B's upper 4K is zero padding to a power of two, not part of the address
    /// space — mapping it would land on the keyboard matrix and video RAM. That the
    /// split is exactly here is verifiable in the images themselves: the `CP n` at
    /// `1FFF` takes its operand from the first byte of ROM B.
    pub fn from_split(rom_a: &[u8], rom_b: &[u8], charset: &[u8]) -> Result<Self, ConfigError> {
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
        if self.system.len() != SYSTEM_ROM_LEN {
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
                write!(f, "the parallel printer port is part of the Expansion Interface")
            }
            ConfigError::SystemRomSize(n) => write!(
                f,
                "system ROM must be {SYSTEM_ROM_LEN} bytes (all of ROM A plus the first 4K of ROM B); got {n}"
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

#[cfg(feature = "std")]
impl std::error::Error for ConfigError {}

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
