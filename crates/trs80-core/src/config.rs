//! Machine configuration and its validation.
//!
//! This type deliberately contains no paths, no file handles and no clock rate. ROM
//! images arrive as bytes ([`Roms`](crate::roms::Roms), which lives next door in
//! [`crate::roms`]) and emulation speed is a host-side pacing concern, not a property
//! of the machine — see the note on [`crate::CPU_HZ`].

use crate::disk::DriveSpec;
use crate::roms::{CHAR_ROM_LEN, ROM_A_LEN, ROM_B_USED, SHORT_ROM_LEN, SYSTEM_ROM_LEN};
use alloc::format;
use alloc::string::String;
use serde::{Deserialize, Serialize};

/// Installed RAM. All configurations start at `0x4000`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum RamSize {
    /// 4K, `4000–4FFF`. Level II expects more; this is really a Level I size.
    #[serde(alias = "4K", alias = "4k")]
    K4,
    /// 16K, `4000–7FFF`. The standard Level II machine, no Expansion Interface needed.
    #[default]
    #[serde(alias = "16K", alias = "16k")]
    K16,
    /// 32K, `4000–BFFF`. The upper 16K lives in the Expansion Interface.
    #[serde(alias = "32K", alias = "32k")]
    K32,
    /// 48K, `4000–FFFF`. The upper 32K lives in the Expansion Interface.
    #[serde(alias = "48K", alias = "48k")]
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

    /// Every size, in order, so a front end can offer them without writing its own
    /// list. The GUI hard-coded the four variants and the CLI hard-coded four spellings.
    pub const ALL: [RamSize; 4] = [RamSize::K4, RamSize::K16, RamSize::K32, RamSize::K48];

    /// The spelling `--ram` takes, which is what `label` prints.
    pub fn parse(s: &str) -> Option<RamSize> {
        let want = s.trim();
        RamSize::ALL
            .into_iter()
            .find(|r| r.name().eq_ignore_ascii_case(want))
    }

    pub const fn name(self) -> &'static str {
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
    #[serde(alias = "none")]
    None,
    /// Percom: two commands the FD1771 does not define, written to `37EC`.
    #[serde(alias = "percom")]
    Percom,
    /// Radio Shack 26-1143: the top bits of a write to `37EE`, which is otherwise the
    /// sector register — and is why this one can also reach side 1.
    #[serde(
        alias = "radioshack",
        alias = "radio-shack",
        alias = "tandy",
        alias = "26-1143"
    )]
    RadioShack,
}

impl Doubler {
    pub const ALL: [Doubler; 3] = [Doubler::None, Doubler::Percom, Doubler::RadioShack];

    /// The name `--doubler` takes and a menu shows.
    ///
    /// Owned here for the reason `CharSet::name` is: the CLI and the GUI each wrote their
    /// own list and the two had drifted — one combo box read "Radio Shack" collapsed and
    /// "Radio Shack (26-1143)" twelve lines later in its own menu, while the CLI's error
    /// advertised `tandy`, a spelling that appeared nowhere else.
    pub const fn name(self) -> &'static str {
        match self {
            Doubler::None => "none",
            Doubler::Percom => "percom",
            Doubler::RadioShack => "radioshack",
        }
    }

    /// What the part is called on the box, for a menu with room for it.
    pub const fn describe(self) -> &'static str {
        match self {
            Doubler::None => "none",
            Doubler::Percom => "Percom Doubler",
            Doubler::RadioShack => "Radio Shack 26-1143",
        }
    }

    pub fn parse(s: &str) -> Option<Doubler> {
        match s.trim().to_ascii_lowercase().as_str() {
            "none" => Some(Doubler::None),
            "percom" => Some(Doubler::Percom),
            // `tandy` and the part number are long-standing spellings and stay accepted;
            // `name` is what gets printed.
            "tandy" | "radioshack" | "radio-shack" | "26-1143" => Some(Doubler::RadioShack),
            _ => None,
        }
    }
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
    #[serde(alias = "a", alias = "generator-a")]
    GeneratorA,
    /// `JP4` grounds `/S`, holding the flip-flop set: generator B, always.
    #[serde(alias = "b", alias = "generator-b")]
    GeneratorB,
    /// Both asynchronous inputs left idle, so port `FF` bit 7 selects on every write.
    #[serde(alias = "switchable", alias = "port-ff", alias = "portff")]
    Switchable,
}

/// The scanlines of a 12-line cell the 8 glyph rows can start on and still fit. The setup
/// windows offer these, and a machine read from a file is held to them.
pub const GLYPH_FIRST_LINES: core::ops::RangeInclusive<u8> = 0..=4;

/// The track counts the setup windows offer a drive: what TRSDOS formats, most Model I drives,
/// 8-inch and 96 tpi. A machine read from a file is held to the span from the first to the last.
pub const DRIVE_TRACKS: [u8; 4] = [35, 40, 77, 80];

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
    /// it. Needs [`Roms::charset_alt`](crate::roms::Roms::charset_alt) to have anything
    /// to switch to.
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

impl CharGenJumper {
    pub const ALL: [CharGenJumper; 3] = [
        CharGenJumper::GeneratorA,
        CharGenJumper::GeneratorB,
        CharGenJumper::Switchable,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            CharGenJumper::GeneratorA => "a",
            CharGenJumper::GeneratorB => "b",
            CharGenJumper::Switchable => "switchable",
        }
    }

    /// What each position does, for a menu and a change list. [`name`](Self::name) is the
    /// settings file's and the flag's spelling, and means little on its own.
    pub const fn describe(self) -> &'static str {
        match self {
            CharGenJumper::GeneratorA => "generator A only (JP5)",
            CharGenJumper::GeneratorB => "generator B only (JP4)",
            CharGenJumper::Switchable => "port FF bit 7 selects",
        }
    }

    pub fn parse(s: &str) -> Option<CharGenJumper> {
        match s.trim().to_ascii_lowercase().as_str() {
            "a" | "generator-a" => Some(CharGenJumper::GeneratorA),
            "b" | "generator-b" => Some(CharGenJumper::GeneratorB),
            "switchable" | "port-ff" | "portff" => Some(CharGenJumper::Switchable),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum PrinterConfig {
    /// No printer attached: the status port never reports ready, so `LPRINT` hangs,
    /// exactly as on a real machine with nothing plugged in.
    #[default]
    #[serde(alias = "off")]
    Off,
    /// Always ready; bytes are emitted as [`crate::MachineEvent::PrinterByte`].
    #[serde(alias = "capture")]
    Capture,
}

/// What the lowercase modification is, as every front end says it: the window's tip and lamp,
/// `trs80 presets` and both phones' Setup. The core called it an eighth video RAM bit and the
/// window a seventh, counting from different ends; the bit's name says it once.
pub const LOWERCASE_MOD_IS: &str = "video RAM bit D6, which the stock board leaves out, and a \
     character generator that decodes it";

/// What lives on the Expansion Interface, as every front end says it. The window said RAM above
/// 16K, a size, and the phones everything above 32K, an address, which read as two answers.
pub const EI_CARRIES: &str = "RAM above 16K (addresses 8000 and up), the clock, the printer \
     port, the floppy controller and the RS-232 card";

#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct MachineConfig {
    pub ram: RamSize,
    /// `None` for a bare keyboard unit.
    pub ei: Option<EiConfig>,
    /// The lowercase modification: [`LOWERCASE_MOD_IS`], so codes `60–7F` render as real
    /// lowercase.
    pub lowercase_mod: bool,
    pub ram_fill: RamFill,
    pub video: VideoConfig,
    pub printer: PrinterConfig,
}

impl MachineConfig {
    /// Whether drive `n` is on this machine: a floppy controller fitted, and that drive on its
    /// cable. A disk put in any other drive reaches nothing.
    pub fn has_drive(&self, n: usize) -> bool {
        self.ei
            .is_some_and(|e| e.disk.fitted && e.disk.drives.get(n).is_some_and(|d| d.present))
    }

    /// Whether cassette deck `n` is on this machine: deck 0 always, and deck 1 through the
    /// Expansion Interface, which is what selects between the two.
    pub fn has_deck(&self, n: usize) -> bool {
        n == 0 || (n == 1 && self.ei.is_some())
    }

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
    ///
    /// A preset is a *machine*: how much RAM, whether the Expansion Interface is there,
    /// what is plugged into it. Modifications that fit any of them are flags, not
    /// presets — which is why `ei-48k-lowercase` is not here. It said exactly what
    /// `lowercase_mod` says, on one arbitrary machine out of seven.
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

    /// This machine made into the preset `name`: the preset's RAM and what is on its bus, with
    /// everything that fits any machine kept as it is here, such as the lowercase
    /// modification, how RAM powers up, the video and the printer. A preset is a machine, not
    /// those; `ei-48k-lowercase` was retired on that reasoning. The setup window, `--preset`
    /// over a saved machine and the phones' preset list all pick a machine this way.
    pub fn with_preset(&self, name: &str) -> Option<MachineConfig> {
        let preset = MachineConfig::preset(name)?;
        Some(MachineConfig {
            ram: preset.ram,
            ei: preset.ei,
            ..self.clone()
        })
    }

    pub const PRESETS: &'static [&'static str] = &[
        "base-4k",
        "base-16k",
        "ei-16k",
        "ei-32k",
        "ei-48k",
        "ei-48k-disk",
        "ei-48k-doubler",
    ];

    /// This machine in one line: what a picker or a listing shows beside its name.
    ///
    /// Derived from the config rather than written per preset, because the two would
    /// drift the moment a preset changed — and because a machine someone has edited by
    /// hand matches no preset at all and still has to describe itself.
    ///
    /// The controller and the doubler are in here because without them `ei-48k`,
    /// `ei-48k-disk` and `ei-48k-doubler` all rendered as "48K RAM, Expansion
    /// Interface" in the very list `--preset`'s help sends people to.
    pub fn describe(&self) -> String {
        let disk = self.disk();
        let drives = self.drives_present();
        format!(
            "{} RAM{}{}{}",
            self.ram.name(),
            if self.has_ei() {
                ", Expansion Interface"
            } else {
                ", no Expansion Interface (and so no interrupts)"
            },
            match drives {
                0 => String::new(),
                1 => ", floppy controller and 1 drive".into(),
                n => format!(", floppy controller and {n} drives"),
            },
            match disk.doubler {
                Doubler::None => String::new(),
                d => format!(", {}", d.describe()),
            }
        )
    }

    pub fn has_ei(&self) -> bool {
        self.ei.is_some()
    }

    /// The floppy controller and the drives on its cable: none without an Expansion Interface,
    /// which is where the controller lives. It was `ei.map(|e| e.disk).unwrap_or(NONE)` at
    /// every site that needed it.
    pub fn disk(&self) -> DiskConfig {
        self.ei.map(|e| e.disk).unwrap_or(DiskConfig::NONE)
    }

    /// How many drives are on the cable. From the configuration, never a view: a view's empty
    /// drive and a drive that is not there read alike.
    pub fn drives_present(&self) -> usize {
        self.disk().drives.iter().filter(|d| d.present).count()
    }

    /// Bring what the setup windows limit back inside those limits: the glyph's first line
    /// into [`GLYPH_FIRST_LINES`], each drive's tracks into the span of [`DRIVE_TRACKS`]. A
    /// sentence for each value moved, for whoever read the machine to pass on. Nothing is
    /// refused, and a value the windows do not offer but that works, 42 tracks say, stays.
    ///
    /// For a machine read from a settings file or saved JSON, which can hold anything a `u8`
    /// can: a glyph line of 200 drew no glyph rows at all, and a drive could have no tracks.
    pub fn clamp_to_ranges(&mut self) -> alloc::vec::Vec<String> {
        let mut notes = alloc::vec::Vec::new();
        let last = *GLYPH_FIRST_LINES.end();
        let line = &mut self.video.glyph_first_line;
        if *line > last {
            notes.push(format!(
                "glyph_first_line {line} would leave the glyph off its cell; using {last}"
            ));
            *line = last;
        }
        let (fewest, most) = (DRIVE_TRACKS[0], DRIVE_TRACKS[DRIVE_TRACKS.len() - 1]);
        if let Some(ei) = self.ei.as_mut() {
            for (n, d) in ei.disk.drives.iter_mut().enumerate() {
                let to = d.tracks.clamp(fewest, most);
                if to != d.tracks {
                    notes.push(format!(
                        "drive {n} has {} tracks, which no drive has; using {to}",
                        d.tracks
                    ));
                    d.tracks = to;
                }
            }
        }
        notes
    }

    #[cfg(test)]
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
        if self.printer != PrinterConfig::Off {
            match self.ei {
                None => return Err(ConfigError::PrinterRequiresEi),
                Some(ei) if !ei.printer_port => return Err(ConfigError::PrinterRequiresPort),
                Some(_) => {}
            }
        }
        if let Some(disk) = self.ei.map(|e| e.disk) {
            if disk.doubler != Doubler::None && !disk.fitted {
                return Err(ConfigError::DoublerRequiresController);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConfigError {
    RamRequiresEi(RamSize),
    /// A printer on a machine with no Expansion Interface.
    PrinterRequiresEi,
    /// A printer on an interface whose printer port is not fitted.
    PrinterRequiresPort,
    DoublerRequiresController,
    SystemRomSize(usize),
    CharRomSize(usize),
    /// The second character generator, for the lowercase modification's other set.
    AltCharRomSize(usize),
    RomASize(usize),
    RomBSize(usize),
}

impl core::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ConfigError::RamRequiresEi(r) => write!(
                f,
                "{} RAM requires an Expansion Interface: everything above 0x7FFF is on the EI bus",
                r.name()
            ),
            ConfigError::DoublerRequiresController => write!(
                f,
                "a doubler needs a floppy controller to sit beside; fit the floppy controller"
            ),
            ConfigError::PrinterRequiresEi => write!(
                f,
                "a printer needs the Expansion Interface: its parallel port is on the interface"
            ),
            ConfigError::PrinterRequiresPort => write!(
                f,
                "a printer needs the Expansion Interface's printer port fitted"
            ),
            ConfigError::SystemRomSize(n) => write!(
                f,
                "system ROM must be {SYSTEM_ROM_LEN} bytes (all of ROM A plus the first 4K \
                 of ROM B) or {SHORT_ROM_LEN} (a Level I or diagnostic machine); got {n}"
            ),
            ConfigError::CharRomSize(n) => write!(
                f,
                "character ROM must be {CHAR_ROM_LEN} bytes (128 glyphs x 8 rows); got {n}"
            ),
            ConfigError::AltCharRomSize(n) => write!(
                f,
                "the second character ROM must be {CHAR_ROM_LEN} bytes (128 glyphs x 8 rows); \
                 got {n}"
            ),
            ConfigError::RomASize(n) => write!(
                f,
                "ROM A must be {ROM_A_LEN} bytes, or {SHORT_ROM_LEN} for a machine with no \
                 ROM B; got {n}"
            ),
            ConfigError::RomBSize(n) => {
                write!(f, "ROM B must be at least {ROM_B_USED} bytes; got {n}")
            }
        }
    }
}

impl core::error::Error for ConfigError {}

#[cfg(test)]
mod tests {
    use super::*;

    /// The disk side of a machine is the configuration's to say: no controller and no drives
    /// without an interface. It was re-derived from `ei` at every site that needed it.
    #[test]
    fn a_machine_says_its_disk_side_and_its_drives() {
        assert_eq!(MachineConfig::base_16k().disk(), DiskConfig::NONE);
        assert_eq!(MachineConfig::base_16k().drives_present(), 0);
        let fitted = MachineConfig::ei_48k_disk();
        assert_eq!(fitted.disk(), fitted.ei.unwrap().disk);
        let on_cable = fitted.disk().drives.iter().filter(|d| d.present).count();
        assert_eq!(fitted.drives_present(), on_cable);
        assert!(on_cable > 0);
        for ram in RamSize::ALL {
            assert_eq!(RamSize::parse(ram.name()), Some(ram), "{}", ram.name());
        }
        for set in crate::CharSet::ALL {
            assert_eq!(
                crate::CharSet::parse(set.name()),
                Some(set),
                "{}",
                set.name()
            );
        }
    }

    /// A machine read from a settings file or saved JSON is held to what the setup windows
    /// offer, and says what it moved. A glyph line past 4 drew no glyph rows at all, and a
    /// drive could have no tracks.
    #[test]
    fn a_value_past_the_setup_windows_limits_is_brought_back_and_named() {
        let mut cfg = MachineConfig::ei_48k_disk();
        cfg.video.glyph_first_line = 200;
        let ei = cfg.ei.as_mut().unwrap();
        ei.disk.drives[0].tracks = 0;
        ei.disk.drives[2].tracks = 255;
        ei.disk.drives[1].tracks = 42;
        let notes = cfg.clamp_to_ranges();
        assert_eq!(cfg.video.glyph_first_line, *GLYPH_FIRST_LINES.end());
        let drives = cfg.ei.unwrap().disk.drives;
        assert_eq!(
            drives.map(|d| d.tracks)[..3],
            [35, 42, 80],
            "42 works, so it stays"
        );
        assert_eq!(notes.len(), 3, "{notes:?}");
        assert!(notes[0].contains("glyph_first_line 200"), "{notes:?}");
        assert!(
            notes[1].contains("drive 0") && notes[1].contains("35"),
            "{notes:?}"
        );
        assert!(
            notes[2].contains("drive 2") && notes[2].contains("80"),
            "{notes:?}"
        );
    }

    /// Every value the windows offer passes untouched, the limits included.
    #[test]
    fn the_limits_themselves_pass_untouched() {
        for line in GLYPH_FIRST_LINES {
            for tracks in DRIVE_TRACKS {
                let mut cfg = MachineConfig::ei_48k_disk();
                cfg.video.glyph_first_line = line;
                cfg.ei.as_mut().unwrap().disk.drives[0].tracks = tracks;
                let before = cfg.clone();
                assert!(cfg.clamp_to_ranges().is_empty());
                assert_eq!(cfg, before);
            }
        }
    }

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

    /// Each refusal says what triggered it, in words a person can act on. ROM A's said only
    /// 8192 though 4096 is taken; a bad second character ROM was called the first; an interface
    /// without its printer port was blamed on a missing interface; and the doubler's ended
    /// "set disk.fitted", a Rust field path both phones and the Setup footer showed verbatim.
    #[test]
    fn each_refusal_says_what_triggered_it() {
        use crate::roms::Roms;
        use alloc::string::ToString;
        let short = Roms::from_split(&[0; 100], &[0; 4096], &[0; 1024]).unwrap_err();
        assert!(short.to_string().contains("4096"), "{short}");
        assert!(short.to_string().contains("got 100"), "{short}");

        let alt = Roms::from_image(&[0; SYSTEM_ROM_LEN], &[0; CHAR_ROM_LEN])
            .unwrap()
            .with_alt_charset(&[0; 10]);
        assert_eq!(alt.validate(), Err(ConfigError::AltCharRomSize(10)));
        assert!(alt.validate().unwrap_err().to_string().contains("second"));

        let mut portless = MachineConfig::ei_48k();
        portless.ei.as_mut().unwrap().printer_port = false;
        portless.printer = PrinterConfig::Capture;
        let said = portless.validate().unwrap_err();
        assert_eq!(said, ConfigError::PrinterRequiresPort);
        assert!(said.to_string().contains("printer port"), "{said}");

        let mut bare = MachineConfig::base_16k();
        bare.printer = PrinterConfig::Capture;
        assert_eq!(bare.validate(), Err(ConfigError::PrinterRequiresEi));

        let mut doubled = MachineConfig::ei_48k();
        doubled.ei.as_mut().unwrap().disk.fitted = false;
        doubled.ei.as_mut().unwrap().disk.doubler = Doubler::Percom;
        let said = doubled.validate().unwrap_err().to_string();
        assert!(said.contains("fit the floppy controller"), "{said}");
        assert!(!said.contains("disk.fitted"), "{said}");
    }

    #[test]
    fn a_bare_keyboard_unit_has_no_interrupt_source() {
        assert!(!MachineConfig::base_16k().has_interrupts());
        assert!(MachineConfig::ei_48k().has_interrupts());
    }

    /// Every name `preset` answers to is one `PRESETS` lists: the other direction from
    /// `every_preset_validates`. A preset added to the match alone could be asked for by name and
    /// never offered; read from the source, since a match cannot be listed.
    #[test]
    fn preset_answers_only_to_the_listed_names() {
        let source = include_str!("config.rs");
        let from = source.find("pub fn preset(name: &str)").expect("preset");
        let to = from
            + source[from..]
                .find("_ => return None")
                .expect("its fallback");
        let mut named = alloc::vec::Vec::new();
        for line in source[from..to].lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix('"') {
                if let Some(end) = rest.find("\" =>") {
                    named.push(&rest[..end]);
                }
            }
        }
        assert_eq!(
            named,
            MachineConfig::PRESETS,
            "the match and the list differ"
        );
    }

    #[test]
    fn every_preset_validates() {
        for name in MachineConfig::PRESETS {
            let cfg = MachineConfig::preset(name).expect(name);
            assert!(cfg.validate().is_ok(), "{name}: {:?}", cfg.validate());
        }
    }

    /// Every machine says what it is, and no two say the same thing.
    ///
    /// The description is derived rather than written per name so it cannot drift from
    /// the config, and so that a machine edited by hand — which matches no preset —
    /// still describes itself. Distinctness is the property that matters: `ei-48k`,
    /// `ei-48k-disk` and `ei-48k-doubler` differ only below the RAM line, and all three
    /// once rendered identically in the listing `--preset`'s own help points at.
    #[test]
    fn every_machine_describes_itself_distinctly() {
        let mut seen: alloc::vec::Vec<String> = alloc::vec::Vec::new();
        for name in MachineConfig::PRESETS {
            let text = MachineConfig::preset(name).expect(name).describe();
            assert!(!text.is_empty(), "{name} describes itself as nothing");
            assert!(
                !seen.contains(&text),
                "{name} says the same as another machine: {text}"
            );
            seen.push(text);
        }
    }

    /// A machine nobody named still has a description.
    #[test]
    fn a_hand_built_machine_describes_itself_too() {
        let odd = MachineConfig {
            ram: RamSize::K4,
            ei: Some(EiConfig {
                disk: DiskConfig {
                    fitted: true,
                    doubler: Doubler::RadioShack,
                    drives: [
                        DriveSpec::FITTED,
                        DriveSpec::NONE,
                        DriveSpec::FITTED,
                        DriveSpec::NONE,
                    ],
                },
                ..EiConfig::default()
            }),
            ..Default::default()
        };
        let text = odd.describe();
        assert!(text.contains("4K"), "{text}");
        assert!(text.contains("2 drives"), "{text}");
        assert!(text.contains("26-1143"), "{text}");
    }

    /// The lowercase modification is a switch, not a machine.
    ///
    /// `ei-48k-lowercase` was a preset that differed from `ei-48k` by one boolean the
    /// CLI already exposes as `--lowercase`, and only on that one machine — you could
    /// not have a 16K keyboard unit with the mod, though plenty of them had it. Setting
    /// the field directly still gives what the preset gave.
    #[test]
    fn the_lowercase_preset_is_retired_in_favour_of_the_flag() {
        assert!(MachineConfig::preset("ei-48k-lowercase").is_none());
        assert!(!MachineConfig::PRESETS.contains(&"ei-48k-lowercase"));

        let by_flag = MachineConfig {
            lowercase_mod: true,
            ..MachineConfig::preset("ei-48k").unwrap()
        };
        assert!(by_flag.validate().is_ok());
        assert!(by_flag.lowercase_mod);
        assert!(MachineConfig::PRESETS
            .iter()
            .all(|n| !MachineConfig::preset(n).unwrap().lowercase_mod));
    }

    /// A machine with a controller can be interrupted even with the clock switched off.
    #[test]
    fn a_disk_machine_has_interrupts_without_the_clock() {
        let mut cfg = MachineConfig::ei_48k_disk();
        cfg.ei.as_mut().unwrap().rtc = false;
        assert!(cfg.has_interrupts());
        assert!(cfg.validate().is_ok());
    }
}
