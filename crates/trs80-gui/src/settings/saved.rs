//! Turning what the window is doing into the settings file it writes.
//!
//! Pure, and separate from the window for the reason [`super::model`] is: there is no GL
//! context in a test, so anything worth checking has to live where a test can reach it.
//! The window gathers a [`Snapshot`] — a plain struct of what it can see — and this
//! module folds it into a [`Settings`], with the settings it started from underneath for
//! everything the window does not itself know.

use crate::keymap::KeyMode;
use std::path::PathBuf;
use trs80_core::MachineConfig;
use trs80_host::settings::{Folders, Loaded, Screen, Sound};
use trs80_host::{Settings, Speed};

use super::model::CharSource;

/// Everything the window can see about itself at the moment it is asked to save.
#[derive(Clone, PartialEq, Debug)]
pub struct Snapshot {
    /// The machine that is *running*, not the one being edited in the setup window.
    pub machine: MachineConfig,
    pub charset: CharSource,
    pub charset_b: CharSource,
    pub speed: Speed,
    pub audio: bool,
    pub green: bool,
    pub scanlines: bool,
    pub integer_scale: bool,
    pub key_mode: KeyMode,
    /// The folder fields as typed, which may be empty.
    pub disk_dir: String,
    pub media_dir: String,
    pub disks: [Option<PathBuf>; 4],
    pub tapes: [Option<PathBuf>; 2],
    pub write_back_on_exit: bool,
    pub save_on_exit: bool,
    /// The chat's provider, model and Ollama address. Its key is in the system's keychain.
    pub chat: trs80_host::settings::Chat,
    /// What the RS-232 card was last plugged in with, `none` for nothing, and `None` when
    /// nothing plugged it in this run.
    pub serial: Option<String>,
}

/// An empty folder field is not a folder.
///
/// Without this an untouched box writes `disk_dir = ""`, which reads back as a search
/// path containing one directory named nothing.
fn folder(typed: &str) -> Option<PathBuf> {
    match typed.trim() {
        "" => None,
        s => Some(PathBuf::from(s)),
    }
}

impl Snapshot {
    /// Fold into the file to be written, over the settings this run started from.
    ///
    /// `started` is not just a default: it carries the things the window has no way to
    /// know. The ROM images are held here as bytes with no memory of which file or which
    /// built-in set they came from, so `CharSource::AsStarted` can only mean "whatever
    /// the settings that started me said" — and leaving `started.roms` alone is what
    /// makes the round trip work at all.
    pub fn into_settings(self, started: &Settings) -> Settings {
        let mut out = started.clone();
        out.save_on_exit = self.save_on_exit;
        out.save_disks_on_exit = self.write_back_on_exit;
        out.speed = Some(self.speed.spec());
        out.machine = (&self.machine).into();
        out.sound = Sound { audio: self.audio };
        out.display = Screen {
            green: self.green,
            scanlines: self.scanlines,
            integer_scale: self.integer_scale,
            key_mode: Some(self.key_mode.name().to_string()),
        };
        out.folders = Folders {
            disk_dir: folder(&self.disk_dir),
            media_dir: folder(&self.media_dir),
        };
        out.loaded = Loaded::from_slots(self.disks, self.tapes);
        out.chat = self.chat;
        // Nothing plugged in this run leaves what the file had: a remembered endpoint on
        // another computer is not dialled at start, and saving must not forget it for that.
        match self.serial.as_deref() {
            None => {}
            Some("none") => out.serial.endpoint = None,
            Some(spec) => out.serial.endpoint = Some(spec.to_string()),
        }

        // Socket A: a file and a built-in set are the same question, so naming one clears
        // the other. `AsStarted` names neither and leaves both as they were.
        match &self.charset {
            CharSource::AsStarted => {}
            CharSource::Builtin(c) => {
                out.roms.charset = None;
                out.roms.charset_set = Some(c.number().to_string());
            }
            CharSource::File(p) => {
                out.roms.charset = Some(p.clone());
                out.roms.charset_set = None;
            }
            CharSource::Empty => {
                out.roms.charset = None;
                out.roms.charset_set = None;
            }
        }
        match &self.charset_b {
            CharSource::AsStarted => {}
            CharSource::Builtin(c) => {
                out.roms.charset_b = None;
                out.roms.charset_b_set = Some(c.number().to_string());
            }
            CharSource::File(p) => {
                out.roms.charset_b = Some(p.clone());
                out.roms.charset_b_set = None;
            }
            CharSource::Empty => {
                out.roms.charset_b = None;
                out.roms.charset_b_set = None;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trs80_core::roms::CharSet;

    fn snapshot() -> Snapshot {
        Snapshot {
            machine: MachineConfig::base_16k(),
            charset: CharSource::AsStarted,
            charset_b: CharSource::AsStarted,
            speed: Speed::AUTHENTIC,
            audio: false,
            green: false,
            scanlines: true,
            integer_scale: false,
            key_mode: KeyMode::Symbolic,
            disk_dir: String::new(),
            media_dir: String::new(),
            disks: Default::default(),
            tapes: Default::default(),
            write_back_on_exit: false,
            save_on_exit: true,
            chat: Default::default(),
            serial: None,
        }
    }

    /// The window writes what the card is plugged into, unplugging clears it, and a run
    /// that plugged nothing in keeps what the file remembered.
    #[test]
    fn the_serial_endpoint_is_saved_unless_nothing_was_plugged_in() {
        let mut started = Settings::default();
        started.serial.endpoint = Some("tcp:192.0.2.1:23".into());
        let kept = snapshot().into_settings(&started);
        assert_eq!(kept.serial.endpoint.as_deref(), Some("tcp:192.0.2.1:23"));
        let plugged = Snapshot {
            serial: Some("listen:2323".into()),
            ..snapshot()
        }
        .into_settings(&started);
        assert_eq!(plugged.serial.endpoint.as_deref(), Some("listen:2323"));
        let unplugged = Snapshot {
            serial: Some("none".into()),
            ..snapshot()
        }
        .into_settings(&started);
        assert_eq!(unplugged.serial.endpoint, None);
    }

    /// What gets saved is the machine that is running, not the one being edited.
    ///
    /// The setup window holds a pending build that only becomes real on Apply, and the
    /// window draws that distinction everywhere. Quitting is not Apply: a half-made change
    /// nobody committed must not be what comes back next launch.
    #[test]
    fn the_running_machine_is_what_is_saved() {
        let running = MachineConfig::ei_48k();
        let out = Snapshot {
            machine: running.clone(),
            ..snapshot()
        }
        .into_settings(&Settings::default());
        assert_eq!(MachineConfig::from(&out.machine), running);
    }

    /// A charset left as it started does not overwrite what the command line asked for.
    #[test]
    fn a_charset_left_as_started_keeps_what_the_command_line_asked_for() {
        let started = Settings {
            roms: trs80_host::settings::RomFiles {
                charset: Some(PathBuf::from("/fonts/mine.bin")),
                ..Default::default()
            },
            ..Default::default()
        };
        let out = snapshot().into_settings(&started);
        assert_eq!(out.roms.charset, Some(PathBuf::from("/fonts/mine.bin")));

        // Naming a built-in set is the other half of the same question, so it clears the
        // file rather than leaving both set and letting the reader pick.
        let out = Snapshot {
            charset: CharSource::Builtin(CharSet::Cg2),
            ..snapshot()
        }
        .into_settings(&started);
        assert_eq!(out.roms.charset, None);
        assert!(out.roms.charset_set.is_some());

        let out = Snapshot {
            charset: CharSource::File(PathBuf::from("/fonts/other.bin")),
            ..snapshot()
        }
        .into_settings(&started);
        assert_eq!(out.roms.charset, Some(PathBuf::from("/fonts/other.bin")));
        assert_eq!(out.roms.charset_set, None);
    }

    /// An untouched folder box is absent, not an empty path.
    #[test]
    fn an_empty_folder_field_is_not_saved_as_an_empty_path() {
        let out = snapshot().into_settings(&Settings::default());
        assert_eq!(out.folders.disk_dir, None);
        assert_eq!(out.folders.media_dir, None);

        let out = Snapshot {
            media_dir: "  /games  ".into(),
            ..snapshot()
        }
        .into_settings(&Settings::default());
        assert_eq!(out.folders.media_dir, Some(PathBuf::from("/games")));
    }

    /// Only the slots that hold something are written, by slot.
    #[test]
    fn the_mounted_slots_are_saved_where_they_were() {
        let out = Snapshot {
            disks: [None, None, Some(PathBuf::from("/d2.dsk")), None],
            tapes: [Some(PathBuf::from("/t.cas")), None],
            ..snapshot()
        }
        .into_settings(&Settings::default());
        assert_eq!(out.loaded.disk0, None);
        assert_eq!(out.loaded.disk2, Some(PathBuf::from("/d2.dsk")));
        assert_eq!(out.loaded.tape0, Some(PathBuf::from("/t.cas")));
        assert_eq!(out.loaded.tape1, None);
    }

    /// The speed is written in the spelling that reads back.
    #[test]
    fn the_speed_is_written_so_it_can_be_read_again() {
        let out = Snapshot {
            speed: Speed::Ratio(4.0),
            ..snapshot()
        }
        .into_settings(&Settings::default());
        assert_eq!(out.speed.as_deref(), Some("4x"));

        // The trap this avoids: `Speed::label` says "1x (authentic)", which `parse` rejects.
        let out = snapshot().into_settings(&Settings::default());
        assert_eq!(
            Speed::parse(out.speed.as_deref().unwrap()),
            Some(Speed::AUTHENTIC)
        );
    }
}
