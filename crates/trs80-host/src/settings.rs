//! The settings file: what the window remembers between launches.
//!
//! One file, `trs80.toml`, in the directory the emulator was started from — the same
//! place `./disks` and `./media` are looked for, and for the same reason: a checkout or a
//! games folder is a thing you `cd` into, and its settings belong with it rather than in a
//! per-user directory shared by every machine you emulate.
//!
//! # What is not in here
//!
//! No `file_root`. That key bounds what the agent's file tool can reach ([`crate`]'s
//! sibling `trs80-agent`, `root.rs`), and a settings file discovered in a working
//! directory nobody vetted must not be able to move a sandbox boundary. The safest
//! version of that key is the one that does not exist, so adding it back is a decision
//! someone has to make on purpose — `a_config_cannot_name_a_file_root` is the reminder.
//!
//! # Why the machine is stored whole
//!
//! [`Settings::machine`] holds every field of `trs80-core`'s [`MachineConfig`], not a
//! summary of `--preset` and `--ram`. It is a [`Machine`], a mirror field for field, only
//! because TOML cannot hold that type's `Option`. The setup window can build machines no flag combination
//! expresses — a drive with 77 tracks, `RamFill::Pattern`, a printer card fitted but not
//! capturing — and handing back a *different* machine from the one that was saved is the
//! worst thing a "remember my setup" feature can do. The price is Rust's variant spellings
//! in the file (`ram = "K48"`); renaming them would disturb the agent's JSON surface,
//! which serialises these same types. A hand-edited file may use the flags' spellings
//! (`ram = "48K"`) as well.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use trs80_core::MachineConfig;
use trs80_core::{EiConfig, PrinterConfig, RamFill, RamSize, VideoConfig};

/// The name looked for in the working directory.
pub const SETTINGS_FILE: &str = "trs80.toml";

/// The shape this build writes. Bumped when a key changes meaning, never for an addition
/// — `#[serde(default)]` already handles a file written by an older build.
pub const SETTINGS_VERSION: u32 = 1;

/// The banner written above every saved file.
const BANNER: &str = "\
# Written by the TRS-80 emulator when \"Save Settings Now\" is pressed on the Settings
# window's General tab, or when the window closes with \"Save These Settings\" switched on
# under \"When the Window Closes\".
#
# A command-line flag always beats anything in here. Delete this file to go back to the
# defaults, or start with --no-config to ignore it once.
#
# Rewritten whole each time it is saved, so comments and ordering added by hand are lost.
";

/// Each message already carries its cause, so none is offered again as `source()`: anyhow
/// would print it a second time under "Caused by:".
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("reading {path}: {err}")]
    Read { path: PathBuf, err: std::io::Error },
    #[error("writing {path}: {err}")]
    Write { path: PathBuf, err: std::io::Error },
    /// Not "not valid TOML": a key this build does not know is refused too, and that file is
    /// good TOML, most likely from a newer version, which the message then says.
    #[error("{path} could not be read as emulator settings: {err}{}", newer_hint(.err))]
    Parse { path: PathBuf, err: toml::de::Error },
    #[error("{path} was written by a newer version of this emulator (version {found}, this build knows {SETTINGS_VERSION})")]
    Version { path: PathBuf, found: u32 },
    /// Something the settings hold cannot be written as TOML: a path that is not UTF-8.
    #[error("writing {path}: {err}")]
    Serialize {
        path: PathBuf,
        err: toml::ser::Error,
    },
}

/// What to add when a settings file was refused for a key this build does not know: the
/// version stamp is not raised for every new key, so a newer build's file is refused here.
fn newer_hint(err: &toml::de::Error) -> &'static str {
    if err.message().contains("unknown field") {
        "; it may be from a newer version of the emulator: remove that line, or start with \
         --no-config"
    } else {
        ""
    }
}

/// Everything the emulator remembers between launches.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub version: u32,
    /// Rewrite this file when the window closes.
    pub save_on_exit: bool,
    /// The setup window's "write disks back when the window closes" tick.
    pub save_disks_on_exit: bool,
    /// What `--speed` takes: `1x`, `max`, `pause`, or a multiple.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
    pub machine: Machine,
    pub roms: RomFiles,
    pub folders: Folders,
    pub display: Screen,
    pub sound: Sound,
    pub loaded: Loaded,
    pub chat: Chat,
    pub serial: Serial,
}

/// The machine, in a shape TOML can hold.
///
/// A mirror of [`MachineConfig`] field for field. It exists for one reason: that type's
/// `ei` is an `Option`, TOML has no null, and its serialiser refuses to encode one — so
/// `MachineConfig` cannot be written to a TOML file at all.
///
/// Putting `skip_serializing_if` on core's field instead is the obvious fix and is the
/// wrong one. `MachineConfig` rides inside the postcard snapshot, postcard is positional,
/// and skipping a field shifts every byte after it — an old snapshot then restores as
/// garbage while still claiming its version. `the_snapshot_wire_format_has_not_changed`
/// catches it, which is how this was found rather than shipped.
///
/// Both conversions destructure exhaustively, so a field added to `MachineConfig` stops
/// this file compiling rather than quietly vanishing from everyone's saved settings.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Machine {
    pub ram: RamSize,
    pub lowercase_mod: bool,
    pub ram_fill: RamFill,
    pub printer: PrinterConfig,
    pub video: VideoConfig,
    /// Absent for a bare keyboard unit. Last, so the tables follow the plain values.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ei: Option<EiConfig>,
}

impl From<&MachineConfig> for Machine {
    fn from(c: &MachineConfig) -> Machine {
        let MachineConfig {
            ram,
            ei,
            lowercase_mod,
            ram_fill,
            video,
            printer,
        } = c.clone();
        Machine {
            ram,
            lowercase_mod,
            ram_fill,
            printer,
            video,
            ei,
        }
    }
}

impl From<&Machine> for MachineConfig {
    fn from(m: &Machine) -> MachineConfig {
        let Machine {
            ram,
            lowercase_mod,
            ram_fill,
            printer,
            video,
            ei,
        } = m.clone();
        MachineConfig {
            ram,
            ei,
            lowercase_mod,
            ram_fill,
            video,
            printer,
        }
    }
}

/// ROM and character-generator choices, as the flags spell them.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RomFiles {
    /// The `--rom A B` pair.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system: Option<[PathBuf; 2]>,
    /// The `--rom-image` combined image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_image: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charset: Option<PathBuf>,
    /// A built-in generator by RetroStack's number, as `--charset-set` takes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charset_set: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charset_b: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charset_b_set: Option<String>,
}

/// What the system ROM in `pair` (ROM A and ROM B) or `image` is: the name of one this
/// program knows, by its SHA-256; that it is not one it knows; or why it could not be read.
/// With neither, the built-in ROM.
pub fn system_rom_name(pair: Option<[&Path; 2]>, image: Option<&Path>) -> String {
    let read =
        |p: &Path| std::fs::read(p).map_err(|e| format!("{} could not be read: {e}", p.display()));
    let system = match (pair, image) {
        (Some([a, b]), _) => read(a).and_then(|a| {
            let b = read(b)?;
            trs80_core::Roms::from_split(&a, &b, &[])
                .map(|r| r.system)
                .map_err(|e| e.to_string())
        }),
        (None, Some(p)) => read(p),
        (None, None) => return String::from("Level II BASIC v1.3"),
    };
    match system {
        Ok(s) => trs80_core::Roms::identify(&s)
            .unwrap_or("not a system ROM this program knows")
            .to_string(),
        Err(e) => e,
    }
}

/// Where to look for disks and media.
///
/// Only the window's own picker reads `media_dir` from here. The agent's library is built
/// separately and deliberately never sees it.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Folders {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk_dir: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_dir: Option<PathBuf>,
}

/// How the window looks, and how it reads the keyboard.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Screen {
    pub green: bool,
    pub scanlines: bool,
    pub integer_scale: bool,
    /// `symbolic` or `positional`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_mode: Option<String>,
}

impl Default for Screen {
    fn default() -> Self {
        // Scanlines on, matching the window's own default: a bare `trs80` with no settings
        // file must look exactly like a bare `trs80` did before this file existed.
        Screen {
            green: false,
            scanlines: true,
            integer_scale: false,
            key_mode: None,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sound {
    /// The cassette port to the speakers, as `--audio`.
    pub audio: bool,
}

/// The chat's provider and model, and where Ollama is.
///
/// Never a key. Keys are kept in the system's own store, under [`crate::keychain::SERVICE`], and
/// a settings file that sits in a folder anybody can read is no place for one.
/// `a_config_cannot_hold_a_key` holds that line.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Chat {
    /// The provider's id: `anthropic`, `openai`, `gemini`, `meta`, `openrouter` or `ollama`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Ollama's address, when it is not on this machine's usual port.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ollama_address: Option<String>,
}

/// What the RS-232 card was plugged into.
///
/// Applied at start when the machine has the card and no `--serial` was typed. A `tcp:`
/// endpoint on another computer is kept here but not dialled from the file: a settings file
/// can be one nobody vetted, and it is not for a file found in a folder to make this
/// program reach out to a host on its own. See `trs80_host::serial::stays_local`.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Serial {
    /// As `--serial` takes it: `loopback`, `tcp:HOST:PORT` or `listen:PORT`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
}

/// What was in the machine when the settings were saved.
///
/// Every one of these is a path that may not be there next time — a disk on a drive that
/// is no longer plugged in, a tape that moved. A caller restoring them must drop what it
/// cannot read rather than refuse to start; see `Loaded::present`.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Loaded {
    // Named one per slot rather than an array: a TOML array cannot hold a hole, so a
    // disk in drive 2 with drives 0 and 1 empty has no array spelling at all.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk0: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk1: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk2: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk3: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tape0: Option<PathBuf>,
    /// Deck 1, which only a machine with an Expansion Interface can select.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tape1: Option<PathBuf>,
}

impl Loaded {
    /// The same set with anything unreadable removed, and what was dropped.
    ///
    /// A flag naming a missing file is a mistake worth stopping for — the user typed it.
    /// A path in here was written down by the emulator itself, possibly weeks ago, so
    /// refusing to open the window over it would strand someone with no clue why: the
    /// file they never created names a disk they have since moved.
    pub fn present(&self) -> (Loaded, Vec<PathBuf>) {
        let mut dropped = Vec::new();
        let mut keep = |p: &Option<PathBuf>| -> Option<PathBuf> {
            let p = p.as_ref()?;
            match p.is_file() {
                true => Some(p.clone()),
                false => {
                    dropped.push(p.clone());
                    None
                }
            }
        };
        let out = Loaded {
            disk0: keep(&self.disk0),
            disk1: keep(&self.disk1),
            disk2: keep(&self.disk2),
            disk3: keep(&self.disk3),
            tape0: keep(&self.tape0),
            tape1: keep(&self.tape1),
        };
        (out, dropped)
    }

    /// The four drives in order, for a caller that wants to index them.
    pub fn disks(&self) -> [Option<PathBuf>; 4] {
        [
            self.disk0.clone(),
            self.disk1.clone(),
            self.disk2.clone(),
            self.disk3.clone(),
        ]
    }

    /// The two decks in order.
    pub fn tapes(&self) -> [Option<PathBuf>; 2] {
        [self.tape0.clone(), self.tape1.clone()]
    }

    /// Build from indexed slots, which is the shape the window gathers them in.
    pub fn from_slots(disks: [Option<PathBuf>; 4], tapes: [Option<PathBuf>; 2]) -> Loaded {
        let [disk0, disk1, disk2, disk3] = disks;
        let [tape0, tape1] = tapes;
        Loaded {
            disk0,
            disk1,
            disk2,
            disk3,
            tape0,
            tape1,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            version: SETTINGS_VERSION,
            save_on_exit: false,
            save_disks_on_exit: false,
            speed: None,
            machine: Machine::default(),
            roms: RomFiles::default(),
            folders: Folders::default(),
            display: Screen::default(),
            sound: Sound::default(),
            loaded: Loaded::default(),
            chat: Chat::default(),
            serial: Serial::default(),
        }
    }
}

impl Settings {
    /// Read this exact file.
    ///
    /// The real constructor, taking a path rather than finding one — so a test can describe
    /// a settings file without changing the process's working directory, which is global
    /// and which Rust's threaded test binaries share. `DosLibrary::from_dirs` exists for
    /// the same reason.
    pub fn read(path: &Path) -> Result<Settings, SettingsError> {
        let text = std::fs::read_to_string(path).map_err(|err| SettingsError::Read {
            path: path.to_path_buf(),
            err,
        })?;
        Settings::parse(path, &text)
    }

    /// The parse half, so the version check is testable without touching a disk.
    pub fn parse(path: &Path, text: &str) -> Result<Settings, SettingsError> {
        // The version before the rest: a file from a newer build may spell a key in a way
        // this one would reject, and "written by a newer version" is the more useful thing
        // to say than a complaint about an unknown field.
        #[derive(Deserialize)]
        struct JustTheVersion {
            #[serde(default)]
            version: u32,
        }
        let probe: JustTheVersion = toml::from_str(text).map_err(|err| SettingsError::Parse {
            path: path.to_path_buf(),
            err,
        })?;
        if probe.version > SETTINGS_VERSION {
            return Err(SettingsError::Version {
                path: path.to_path_buf(),
                found: probe.version,
            });
        }
        toml::from_str(text).map_err(|err| SettingsError::Parse {
            path: path.to_path_buf(),
            err,
        })
    }

    /// Write it, banner and all.
    ///
    /// Through [`files::replace`](crate::files::replace), like the disk write-back: quitting
    /// is exactly when a machine gets shut down under you, and a half-written settings file
    /// that fails to parse would take the next launch's defaults with it.
    ///
    /// And not through a plain write to a temp file of its own, as it was. The file lives in
    /// the folder the program was started in, which may be a downloaded games folder, and a
    /// link planted at `trs80.toml.trs80-tmp` was followed: closing the window wrote the
    /// settings over whatever it pointed at.
    pub fn write(&self, path: &Path) -> Result<(), SettingsError> {
        // Not quite always: TOML is UTF-8 and a path need not be. That panicked, and on the way
        // out of the window the panic skipped writing the disks back too.
        let body = toml::to_string_pretty(self).map_err(|err| SettingsError::Serialize {
            path: path.to_path_buf(),
            err,
        })?;
        let text = format!("{BANNER}\n{body}");
        crate::files::replace(path, text.as_bytes()).map_err(|err| SettingsError::Write {
            path: path.to_path_buf(),
            err,
        })
    }

    /// `./trs80.toml`, if it is there.
    ///
    /// One file in one place, never a walk up the tree: `./disks` and `./media` are not
    /// inherited from a parent directory either, and a settings file that turned up from
    /// three levels above would be very hard to account for.
    ///
    /// The path comes back absolute, so whatever reads it can write it again later without
    /// depending on the working directory having stayed put.
    pub fn discover() -> Result<Option<(PathBuf, Settings)>, SettingsError> {
        let here = PathBuf::from(SETTINGS_FILE);
        if !here.is_file() {
            return Ok(None);
        }
        let path = std::fs::canonicalize(&here).unwrap_or(here);
        let cfg = Settings::read(&path)?;
        Ok(Some((path, cfg)))
    }

    /// Where a settings file goes when there is not one yet: `./trs80.toml`, absolute.
    ///
    /// Separate from [`Self::discover`] because "nothing saved yet" still needs somewhere
    /// to write the first time — without it a fresh directory offers no way to save, and
    /// the feature cannot bootstrap itself.
    pub fn default_path() -> PathBuf {
        match std::env::current_dir() {
            Ok(d) => d.join(SETTINGS_FILE),
            Err(_) => PathBuf::from(SETTINGS_FILE),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trs80_core::Doubler;

    /// A path that cannot be written as TOML is an error, not a panic.
    ///
    /// TOML is UTF-8, and a path need not be (on Linux, any bytes; on Windows, a lone
    /// surrogate). `write` panicked on one, and on the way out of the window that panic also
    /// skipped writing the disks back.
    #[cfg(unix)]
    /// A ROM file is named for what it holds, or said not to be one this program knows, or
    /// why it could not be read.
    #[test]
    fn a_system_rom_file_is_named_for_what_it_holds() {
        let dir = std::env::temp_dir().join(format!("trs80-rom-name-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let v12 = dir.join("v12.bin");
        let image = include_bytes!("../../../roms/system/level2-v1.2.bin");
        std::fs::write(&v12, image).unwrap();
        assert_eq!(system_rom_name(None, Some(&v12)), "Level II BASIC v1.2");
        let mut changed = image.to_vec();
        changed[0] ^= 1;
        let odd = dir.join("odd.bin");
        std::fs::write(&odd, changed).unwrap();
        assert_eq!(
            system_rom_name(None, Some(&odd)),
            "not a system ROM this program knows"
        );
        let gone = dir.join("gone.bin");
        assert!(system_rom_name(None, Some(&gone)).contains("could not be read"));
        assert_eq!(system_rom_name(None, None), "Level II BASIC v1.3");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A hand-edited `[machine]` table can spell the RAM size, the doubler, the jumper and the
    /// printer as the flags and the window do. Only the code's own names were read, so
    /// `ram = "48K"` made the whole file a parse error, and every setting in it was ignored.
    #[test]
    fn the_machine_table_takes_the_flags_spellings() {
        let mut cfg = MachineConfig::ei_48k();
        cfg.ei.as_mut().unwrap().disk.doubler = trs80_core::Doubler::RadioShack;
        cfg.video.chargen = trs80_core::CharGenJumper::Switchable;
        cfg.printer = trs80_core::PrinterConfig::Capture;
        let s = Settings {
            machine: Machine::from(&cfg),
            ..Settings::default()
        };
        let text = toml::to_string_pretty(&s).unwrap();
        let hand = text
            .replace("\"K48\"", "\"48K\"")
            .replace("\"RadioShack\"", "\"radioshack\"")
            .replace("\"Switchable\"", "\"switchable\"")
            .replace("\"Capture\"", "\"capture\"");
        assert_eq!(hand.matches('"').count(), text.matches('"').count());
        assert_ne!(hand, text, "nothing was respelled");
        let back = Settings::parse(Path::new("t.toml"), &hand).unwrap();
        assert_eq!(back.machine, s.machine);
    }

    #[test]
    fn a_path_toml_cannot_hold_is_an_error_not_a_panic() {
        use std::os::unix::ffi::OsStrExt;
        let mut s = Settings::default();
        s.loaded.disk0 = Some(PathBuf::from(std::ffi::OsStr::from_bytes(b"\xFF.dsk")));
        let path = scratch("not-utf8");
        let e = s.write(&path).unwrap_err();
        assert!(matches!(e, SettingsError::Serialize { .. }), "{e}");
        // A key this build does not know is most likely from a newer one, and it says so: it
        // said "not valid TOML", for a file that was perfectly good TOML.
        let newer = Settings::parse(Path::new("trs80.toml"), "version = 1\nwindow_zoom = 2\n")
            .unwrap_err()
            .to_string();
        assert!(newer.contains("newer version"), "{newer}");
        assert!(!newer.contains("not valid TOML"), "{newer}");
        // The message carries the cause, so it is not offered again as the source: anyhow
        // would print it a second time under "Caused by:".
        assert!(std::error::Error::source(&e).is_none(), "{e}");
        assert!(!path.exists(), "nothing half-written is left");
    }

    fn scratch(name: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("trs80-config-{}-{name}.toml", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    /// The serial endpoint is a key of its own, written and read back, and absent when
    /// there is none.
    #[test]
    fn the_serial_endpoint_round_trips() {
        let path = scratch("serial");
        let mut s = Settings::default();
        s.write(&path).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("endpoint"));
        s.serial.endpoint = Some("listen:2323".into());
        s.write(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("[serial]\nendpoint = \"listen:2323\""),
            "{text}"
        );
        assert_eq!(Settings::read(&path).unwrap(), s);
        let _ = std::fs::remove_file(&path);
    }

    /// A link planted where the temp file goes is not written through.
    ///
    /// The settings file lives in whatever folder the program was started in, and that can
    /// be a downloaded games folder. One that shipped `trs80.toml.trs80-tmp` as a link had
    /// its target overwritten with these settings the moment the window closed.
    #[cfg(unix)]
    #[test]
    fn writing_the_settings_does_not_follow_a_planted_link() {
        let path = scratch("planted");
        let elsewhere = path.with_extension("elsewhere");
        std::fs::write(&elsewhere, b"not yours").unwrap();
        let tmp = path.with_extension("toml.trs80-tmp");
        let _ = std::fs::remove_file(&tmp);
        std::os::unix::fs::symlink(&elsewhere, &tmp).unwrap();

        Settings::default().write(&path).unwrap();
        assert_eq!(std::fs::read(&elsewhere).unwrap(), b"not yours");
        assert!(
            Settings::read(&path).is_ok(),
            "and the settings were written"
        );
        for p in [&path, &elsewhere, &tmp] {
            let _ = std::fs::remove_file(p);
        }
    }

    /// A machine nobody could ask for with flags, written and read back unchanged.
    ///
    /// The awkward cases are the point: `Option<EiConfig>` becoming a nested table,
    /// `RamFill::Pattern` becoming a table where its siblings are strings, and values
    /// declared after tables — which old toml-rs refused outright and which
    /// `MachineConfig`'s field order (`ram`, then `ei`, then `lowercase_mod`) walks
    /// straight into.
    #[test]
    fn a_written_config_reads_back_identically() {
        let mut core = MachineConfig::ei_48k();
        core.lowercase_mod = true;
        core.ram_fill = RamFill::Pattern(0xE5);
        if let Some(ei) = core.ei.as_mut() {
            ei.disk.fitted = true;
            ei.disk.doubler = Doubler::Percom;
        }
        let machine = Machine::from(&core);
        let cfg = Settings {
            save_on_exit: true,
            speed: Some("4x".into()),
            machine,
            folders: Folders {
                media_dir: Some(PathBuf::from("/games")),
                ..Default::default()
            },
            display: Screen {
                green: true,
                key_mode: Some("positional".into()),
                ..Default::default()
            },
            loaded: Loaded {
                disk0: Some(PathBuf::from("/a.dsk")),
                tape0: Some(PathBuf::from("/b.cas")),
                ..Default::default()
            },
            chat: Chat {
                provider: Some("ollama".into()),
                model: Some("qwen3:4b".into()),
                ollama_address: Some("http://192.168.1.20:11434".into()),
            },
            ..Default::default()
        };

        let path = scratch("roundtrip");
        cfg.write(&path).unwrap();
        let back = Settings::read(&path).unwrap();
        assert_eq!(cfg, back);
        let _ = std::fs::remove_file(&path);
    }

    /// An empty file is the defaults, and one key does not wipe the rest.
    ///
    /// This is what lets a file written by an older build load into a newer one.
    #[test]
    fn a_file_with_one_key_keeps_the_defaults_for_the_rest() {
        let empty = Settings::parse(Path::new("t.toml"), "").unwrap();
        assert_eq!(empty, Settings::default());

        let one = Settings::parse(Path::new("t.toml"), "save_on_exit = true\n").unwrap();
        assert!(one.save_on_exit);
        assert!(
            one.display.scanlines,
            "an unmentioned key keeps its default, not bool's"
        );
        assert_eq!(one.machine, Machine::default());
    }

    /// A file from a newer build is refused by name rather than half-read.
    #[test]
    fn a_config_from_a_newer_version_is_refused() {
        let text = format!("version = {}\n", SETTINGS_VERSION + 1);
        let err = Settings::parse(Path::new("t.toml"), &text).unwrap_err();
        assert!(
            matches!(err, SettingsError::Version { .. }),
            "got {err} instead"
        );
        assert!(err.to_string().contains("newer version"), "{err}");
    }

    /// Writing a short config over a long one leaves nothing of the long one.
    #[test]
    fn write_replaces_rather_than_truncates() {
        let path = scratch("replace");
        let long = Settings {
            machine: Machine::from(&MachineConfig::ei_48k()),
            folders: Folders {
                media_dir: Some(PathBuf::from("/a/very/long/path/that/goes/on")),
                ..Default::default()
            },
            ..Default::default()
        };
        long.write(&path).unwrap();

        Settings::default().write(&path).unwrap();
        let back = Settings::read(&path).unwrap();
        assert_eq!(back, Settings::default());
        let _ = std::fs::remove_file(&path);
    }

    /// A settings file cannot name the agent's sandbox root.
    ///
    /// `deny_unknown_fields` makes this a parse error rather than a silent ignore, so the
    /// key cannot be half-supported by accident. If someone adds `file_root` on purpose
    /// they will delete this test, which is the point: it should take a decision.
    #[test]
    fn a_config_cannot_name_a_file_root() {
        let err = Settings::parse(Path::new("t.toml"), "file_root = \"/\"\n").unwrap_err();
        assert!(matches!(err, SettingsError::Parse { .. }), "got {err}");
    }

    /// The chat's table holds its provider and model, and no key under any name: a key written
    /// here by hand is refused, not read and sent.
    #[test]
    fn a_config_cannot_hold_a_key() {
        let ok = "[chat]\nprovider = \"openai\"\nmodel = \"gpt-5\"\n";
        let read = Settings::parse(Path::new("t.toml"), ok).unwrap();
        assert_eq!(read.chat.provider.as_deref(), Some("openai"));
        for key in ["key", "api_key"] {
            let text = format!("[chat]\nprovider = \"openai\"\n{key} = \"sk-x\"\n");
            let err = Settings::parse(Path::new("t.toml"), &text).unwrap_err();
            assert!(
                matches!(err, SettingsError::Parse { .. }),
                "{key}: got {err}"
            );
        }
    }

    /// What is missing is dropped and reported, not fatal.
    #[test]
    fn a_remembered_file_that_moved_is_dropped_rather_than_fatal() {
        let there = scratch("present");
        std::fs::write(&there, b"x").unwrap();
        let gone = PathBuf::from("/nowhere/at/all/missing.dsk");

        let loaded = Loaded {
            disk0: Some(there.clone()),
            disk1: Some(gone.clone()),
            tape0: Some(gone.clone()),
            ..Default::default()
        };
        let (kept, dropped) = loaded.present();
        assert_eq!(kept.disk0, Some(there.clone()));
        assert_eq!(kept.disk1, None);
        assert_eq!(kept.tape0, None);
        assert_eq!(dropped, vec![gone.clone(), gone]);
        let _ = std::fs::remove_file(&there);
    }

    /// There is somewhere to save to before anything has been saved.
    #[test]
    fn a_directory_with_no_settings_still_has_somewhere_to_write() {
        let path = Settings::default_path();
        assert!(path.is_absolute(), "{} should be absolute", path.display());
        assert_eq!(path.file_name().unwrap(), SETTINGS_FILE);
    }

    /// Every speed survives being written down, which `label()` would not manage.
    #[test]
    fn every_speed_round_trips_through_its_spec() {
        for s in [
            crate::Speed::Paused,
            crate::Speed::Unthrottled,
            crate::Speed::AUTHENTIC,
            crate::Speed::Ratio(0.25),
            crate::Speed::Ratio(20.0),
        ] {
            assert_eq!(crate::Speed::parse(&s.spec()), Some(s), "{}", s.spec());
        }
    }
}
