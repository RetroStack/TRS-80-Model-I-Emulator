//! The numbers the apps pass across the bridges, and what each one does, in one place.
//!
//! Both bindings, JNI for Android and C for iOS, dispatched on the same numbers in tables of their
//! own: a file operation, a readout, a chat action, the machine an app hands over, and the order
//! of the status the app reads every frame. Each table had to agree with the other, with Kotlin's
//! and Swift's enums and with `trs80.h`, and they had begun to drift. The bindings now convert
//! types and call these. The apps' contract tests read the numbers from this file.

use crate::emu::{Emu, KeyTrouble};
use trs80_core::MachineConfig;

// ---- file operations, for `trs80_file` and `nativeFile` -----------------------------------

pub const OP_INSERT_DISK: i32 = 0;
pub const OP_EJECT_DISK: i32 = 1;
pub const OP_FLUSH_DISKS: i32 = 2;
pub const OP_INSERT_TAPE: i32 = 3;
pub const OP_EJECT_TAPE: i32 = 4;
pub const OP_RECORD: i32 = 5;
pub const OP_STOP_RECORDING: i32 = 6;
pub const OP_SAVE_TAPE: i32 = 7;
pub const OP_SAVE_STATE: i32 = 8;
pub const OP_LOAD_STATE: i32 = 9;
pub const OP_REWIND_TAPE: i32 = 10;
pub const OP_PROTECT_DISK: i32 = 11;
pub const OP_UNPROTECT_DISK: i32 = 12;
pub const OP_NEW_BLANK_DISK: i32 = 13;
/// Put the machine back as it was before the last Power or load, within [`UNDO_SECONDS`].
pub const OP_UNDO: i32 = 14;
/// Throw the printout away, as tearing off the paper does.
pub const OP_CLEAR_PRINTOUT: i32 = 15;

/// How long, in seconds, Undo is offered after Power or a load. The apps offer it for this long.
pub const UNDO_SECONDS: i32 = 10;

// ---- readouts, for `trs80_text` and `nativeText` -------------------------------------------

pub const TEXT_DETAILS: i32 = 0;
pub const TEXT_CONFIG: i32 = 1;
pub const TEXT_SCREEN: i32 = 2;
// 3 was the registers as one line of text. Nothing read it: the register pills read `groups` in
// the debug readout. Retired, and kept so the number is never given to something else.
pub const TEXT_DISASM: i32 = 4;
pub const TEXT_PRESETS: i32 = 5;
pub const TEXT_KEYBOARD: i32 = 6;
/// Every key a game-pad control can be given. Static, like the keyboard: it describes the
/// machine, not a running one.
pub const TEXT_PAD_KEYS: i32 = 7;
/// The two syntax palettes. Static: it describes the language, not a machine.
pub const TEXT_SYNTAX: i32 = 8;
/// What the editor draws while debugging, as [`crate::emu::Emu::debug_json`] lists it.
pub const TEXT_DEBUG: i32 = 9;
/// Every provider the chat can talk to, with what each is sent. Static: it describes the build.
pub const TEXT_CHAT_PROVIDERS: i32 = 10;
/// What the Chat tab and its settings show, as [`crate::emu::Emu::chat_state`] lists it.
pub const TEXT_CHAT: i32 = 11;
/// What Setup inserts when the Expansion Interface or the floppy controller is switched on: a
/// bare interface, and the drives of a two-drive system. Static: it describes the build.
pub const TEXT_FITTINGS: i32 = 12;
/// What each kind of file is and what its button says, by extension, from the host's own
/// classifier. Static: it describes the build.
pub const TEXT_MEDIA: i32 = 13;
/// Where the editor starts: the assembler's default origin and the template. Static: it
/// describes the build.
pub const TEXT_EDITOR: i32 = 14;
/// How the machine loads the tape in the deck named by the first argument: CLOAD or SYSTEM and
/// its name, from the tape itself. Empty for an empty deck.
pub const TEXT_TAPE_HINT: i32 = 15;
/// What Setup offers that is not on or off, each as what to show and what to send back. Static.
pub const TEXT_SETUP_CHOICES: i32 = 16;
/// Which engine this is: its version, commit, snapshot format, target and where to report. Static.
pub const TEXT_ABOUT: i32 = 17;
/// What "Copy diagnostics" carries after the app's own lines. Needs a machine.
pub const TEXT_DIAGNOSTICS: i32 = 18;
/// What a hardware keyboard's keys press on this machine: the named keys, and each printable
/// character as a key and whether it is shifted, by the desktop's rules. Needs a machine: a
/// lowercase letter is shifted only with the lowercase modification fitted.
pub const TEXT_KEYS: i32 = 19;
/// The end of what the printer printed, as text. Needs a machine.
pub const TEXT_PRINTOUT: i32 = 20;
/// The colours the lamps and the highlights are drawn in, by role, for light and dark. Static.
pub const TEXT_THEME: i32 = 21;
/// The chat's settings as the Chat page draws them: `Emu::chat_settings` lists the fields. Needs
/// a machine.
pub const TEXT_CHAT_SETTINGS: i32 = 22;
/// The project's licence and `NOTICE.md`, for the About page's Licences. Static.
pub const TEXT_LICENCES: i32 = 23;

// ---- the chat ------------------------------------------------------------------------------

/// What `trs80_chat_do` and `nativeChatDo` do.
pub const CHAT_EDITED: i32 = 0;
pub const CHAT_STOP: i32 = 1;
pub const CHAT_CLEAR: i32 = 2;
pub const CHAT_SKILLS_CHECK: i32 = 3;
pub const CHAT_SKILLS_DOWNLOAD: i32 = 4;

/// Why a request got no answer, in `chat_done`'s status when no body came.
pub const CHAT_NO_ANSWER: i32 = 0;
pub const CHAT_NO_KEY: i32 = 1;
pub const CHAT_TYPED_KEY_GONE: i32 = 2;
pub const CHAT_KEY_UNREADABLE: i32 = 3;

// ---- a game controller ---------------------------------------------------------------------

/// Each control of a game controller, as `trs80_pad_control` and `nativePadControl` take it. The
/// sticks' directions, from `PAD_CONTROL_LEFT_STICK_UP` on, come from `trs80_pad_axes` and are
/// numbered here only so a binding can name them.
pub const PAD_CONTROL_DPAD_UP: i32 = 0;
pub const PAD_CONTROL_DPAD_DOWN: i32 = 1;
pub const PAD_CONTROL_DPAD_LEFT: i32 = 2;
pub const PAD_CONTROL_DPAD_RIGHT: i32 = 3;
pub const PAD_CONTROL_A: i32 = 4;
pub const PAD_CONTROL_B: i32 = 5;
pub const PAD_CONTROL_X: i32 = 6;
pub const PAD_CONTROL_Y: i32 = 7;
pub const PAD_CONTROL_LEFT_SHOULDER: i32 = 8;
pub const PAD_CONTROL_RIGHT_SHOULDER: i32 = 9;
pub const PAD_CONTROL_LEFT_TRIGGER: i32 = 10;
pub const PAD_CONTROL_RIGHT_TRIGGER: i32 = 11;
pub const PAD_CONTROL_LEFT_STICK_PRESS: i32 = 12;
pub const PAD_CONTROL_RIGHT_STICK_PRESS: i32 = 13;
pub const PAD_CONTROL_MENU: i32 = 14;
pub const PAD_CONTROL_OPTIONS: i32 = 15;
pub const PAD_CONTROL_LEFT_STICK_UP: i32 = 16;
pub const PAD_CONTROL_LEFT_STICK_DOWN: i32 = 17;
pub const PAD_CONTROL_LEFT_STICK_LEFT: i32 = 18;
pub const PAD_CONTROL_LEFT_STICK_RIGHT: i32 = 19;
pub const PAD_CONTROL_RIGHT_STICK_UP: i32 = 20;
pub const PAD_CONTROL_RIGHT_STICK_DOWN: i32 = 21;
pub const PAD_CONTROL_RIGHT_STICK_LEFT: i32 = 22;
pub const PAD_CONTROL_RIGHT_STICK_RIGHT: i32 = 23;
/// How many controls there are, and how many axes `trs80_pad_axes` takes.
pub const PAD_CONTROLS: i32 = 24;
pub const PAD_AXES: i32 = 8;

/// What `trs80_pad_profile` and `nativePadProfile` do with a profile.
pub const PAD_PROFILE_NEW: i32 = 0;
pub const PAD_PROFILE_SWITCH: i32 = 1;
pub const PAD_PROFILE_RENAME: i32 = 2;
pub const PAD_PROFILE_DELETE: i32 = 3;

/// A profile action as an app passes it: its number, which profile, and a name for New and Rename.
pub fn pad_profile(emu: &mut Emu, op: i32, index: i32, name: &str) -> Result<String, String> {
    let index = usize::try_from(index).map_err(|_| format!("no profile numbered {index}"))?;
    emu.pad_profile(op, index, name)
}

/// A control's number as an app passes it: one that is no control does nothing.
pub fn pad_control(emu: &mut Emu, control: i32, down: bool) {
    if let Ok(c) = usize::try_from(control) {
        emu.pad_control(c, down);
    }
}

/// The axes as an app passes them: any it left out are at rest.
pub fn pad_axes(emu: &mut Emu, given: &[f32]) {
    let mut axes = [0f32; crate::pad::AXES];
    for (to, from) in axes.iter_mut().zip(given) {
        *to = if from.is_finite() {
            from.clamp(-1.0, 1.0)
        } else {
            0.0
        };
    }
    emu.pad_axes(axes);
}

/// A machine as an app hands one over: empty for the default, a whole machine as JSON (a machine
/// is always an object, and no preset's name starts with a brace), or a preset's name. A machine
/// the app `saved`, handed back at launch, is read as [`Emu::stored_config`] reads it, and may come
/// with a note for the person; one from Apply is read strictly.
pub fn config_of_spec(spec: &str, saved: bool) -> Result<(MachineConfig, Option<String>), String> {
    match spec.trim() {
        "" => Ok((MachineConfig::base_16k(), None)),
        s if s.starts_with('{') && saved => Emu::stored_config(s),
        s if s.starts_with('{') => Emu::config_of_json(s).map(|c| (c, None)),
        name => Emu::preset(name).map(|c| (c, None)),
    }
}

/// A readout that describes the build rather than a machine, answered with no machine at all:
/// the settings sheet lists the machines without asking the running one. `None` for the rest.
pub fn static_readout(what: i32) -> Option<String> {
    Some(match what {
        TEXT_PRESETS => Emu::presets_json(),
        TEXT_KEYBOARD => Emu::keyboard_json(),
        TEXT_PAD_KEYS => crate::pad::assignable_json(),
        TEXT_SYNTAX => crate::syntax::palette_json(),
        TEXT_CHAT_PROVIDERS => Emu::chat_providers_json(),
        TEXT_FITTINGS => Emu::fittings_json(),
        TEXT_MEDIA => Emu::media_json(),
        TEXT_EDITOR => Emu::editor_json(),
        TEXT_SETUP_CHOICES => crate::setup::choices_json(),
        TEXT_ABOUT => Emu::about_json(),
        TEXT_THEME => crate::theme::json(),
        TEXT_LICENCES => Emu::licences_json(),
        _ => return None,
    })
}

/// The cursor as both apps read it: `row << 8 | column`, or -1 when there is none to lift.
pub fn cursor_packed(cursor: Option<(u8, u8)>) -> i32 {
    cursor.map_or(-1, |(col, row)| i32::from(row) << 8 | i32::from(col))
}

/// A key's matrix position as an app passes one, which the machine takes as a byte. One past
/// the matrix is refused: Android cut it down, so 256 pressed `@`, and iOS clamped it to 255.
pub fn key_code(code: i32) -> Result<u8, String> {
    u8::try_from(code).map_err(|_| format!("no key at matrix position {code}"))
}

/// How a request that got no answer is said: as no answer coming, with the words it came with,
/// or as a key that could not be had. `missed` is one of the `CHAT_` reasons above; a number this
/// build does not know is no answer.
pub fn missed(missed: i32, why: String) -> Result<String, KeyTrouble> {
    match missed {
        CHAT_NO_KEY => Err(KeyTrouble::NotKept),
        CHAT_TYPED_KEY_GONE => Err(KeyTrouble::TypedGone),
        CHAT_KEY_UNREADABLE => Err(KeyTrouble::Unreadable(why)),
        _ => Ok(why),
    }
}

impl Emu {
    /// Every operation that takes a slot and a name and answers nothing, by its `OP_` number.
    ///
    /// Answers the sentence to show, in the desktop's words and with the bare file name. Each
    /// app wrote its own, and they had drifted: "disks written back" after every flush, with no
    /// disk in at all, and "drive 0 emptied" when its changes had just been written back,
    /// because the count and the write-back were thrown away here.
    pub fn file_op(&mut self, op: i32, index: i32, name: &str) -> Result<String, String> {
        let slot = index.max(0) as usize;
        // A library file is named as the desktop names one, without `media/` or `saves/`.
        let shown = std::path::Path::new(name)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| name.to_string());
        Ok(match op {
            OP_INSERT_DISK => {
                self.insert_disk(slot, name)?;
                format!("drive {slot}: {shown}")
            }
            OP_EJECT_DISK => match self.eject_disk(slot)? {
                true => format!("drive {slot} ejected, changes written back"),
                false => format!("drive {slot} ejected"),
            },
            OP_FLUSH_DISKS => match self.flush_disks()? {
                0 => "nothing to write back".to_string(),
                1 => "1 disk written back".to_string(),
                n => format!("{n} disks written back"),
            },
            OP_INSERT_TAPE => {
                self.insert_tape(slot, name)?;
                // How to load it, from the tape: CLOAD for BASIC, SYSTEM and its name for
                // machine code.
                match self.tape_hint(slot) {
                    hint if hint.is_empty() => format!("deck {slot}: {shown}"),
                    hint => format!("deck {slot}: {shown} — {hint}"),
                }
            }
            OP_EJECT_TAPE => {
                self.eject_tape(slot);
                format!("deck {slot} ejected")
            }
            OP_RECORD => {
                self.record(slot);
                format!("recording deck {slot}")
            }
            OP_STOP_RECORDING => {
                self.stop_recording();
                "recording stopped".to_string()
            }
            OP_SAVE_TAPE => {
                let n = self.save_tape(name)?;
                format!("wrote {n} bytes to {}", crate::emu::take_name(&shown))
            }
            OP_SAVE_STATE => {
                self.save_state(name)?;
                format!("saved {shown}")
            }
            OP_LOAD_STATE => {
                self.load_state(name)?;
                format!("restored {shown}")
            }
            OP_REWIND_TAPE => {
                self.rewind_tape(slot);
                format!("deck {slot} rewound")
            }
            OP_PROTECT_DISK => {
                self.protect_disk(slot, true)?;
                format!("drive {slot} write-protected")
            }
            OP_UNPROTECT_DISK => {
                self.protect_disk(slot, false)?;
                format!("drive {slot} can be written to")
            }
            OP_UNDO => self.undo()?,
            OP_CLEAR_PRINTOUT => {
                self.clear_printout();
                "printout cleared".to_string()
            }
            OP_NEW_BLANK_DISK => {
                self.new_blank_disk(slot, name)?;
                format!("drive {slot}: a blank disk, {shown}")
            }
            other => return Err(format!("no file operation numbered {other}")),
        })
    }

    /// Every readout that comes back as text, by its `TEXT_` number, the static ones included.
    /// `addr` and `count` are the disassembly's, and `addr` the tape hint's deck.
    pub fn readout(&mut self, what: i32, addr: i32, count: i32) -> Result<String, String> {
        if let Some(text) = static_readout(what) {
            return Ok(text);
        }
        Ok(match what {
            TEXT_DETAILS => self.details(),
            TEXT_CONFIG => self.config_json(),
            TEXT_SCREEN => self.screen_text(),
            TEXT_DISASM => self.disassemble(addr as u16, count.max(1) as usize),
            TEXT_DEBUG => self.debug_json(),
            TEXT_CHAT => self.chat_state(),
            TEXT_CHAT_SETTINGS => self.chat_settings(),
            TEXT_TAPE_HINT => self.tape_hint(addr.max(0) as usize),
            TEXT_DIAGNOSTICS => self.diagnostics(),
            TEXT_KEYS => self.host_keys_json(),
            TEXT_PRINTOUT => self.printout(),
            other => return Err(format!("no readout numbered {other}")),
        })
    }

    /// One of the chat's actions, by its `CHAT_` number.
    pub fn chat_do(&mut self, what: i32) -> Result<(), String> {
        match what {
            CHAT_EDITED => self.chat_edited(),
            CHAT_STOP => self.chat_stop(),
            CHAT_CLEAR => self.chat_clear(),
            CHAT_SKILLS_CHECK => self.chat_skills_check(),
            CHAT_SKILLS_DOWNLOAD => self.chat_skills_download(),
            other => return Err(format!("no chat action numbered {other}")),
        }
        Ok(())
    }

    /// The numbers the app reads every frame, in the order both apps unpack them: cycles, PC,
    /// SP, halted, paused, wide, the screen's version and audio frames dropped; then emulated
    /// milliseconds, measured MHz and the speed asked for (0.0 meaning Max).
    pub fn status_packed(&self) -> ([u64; 8], [f64; 3]) {
        let s = self.status();
        (
            [
                s.cycles,
                s.pc as u64,
                s.sp as u64,
                s.halted as u64,
                s.paused as u64,
                s.wide as u64,
                s.vram_version,
                self.audio_dropped(),
            ],
            [s.millis, s.measured_mhz, s.speed],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::Look;

    fn emu(name: &str) -> Emu {
        let root = crate::testutil::scratch("abi", name);
        Emu::new(MachineConfig::base_16k(), root, Look::default()).expect("a machine starts")
    }

    /// The numbers the apps send are the pad's own count and order.
    #[test]
    fn the_controls_are_numbered_as_the_pad_counts_them() {
        assert_eq!(PAD_CONTROLS as usize, crate::pad::CONTROL_COUNT);
        assert_eq!(PAD_AXES as usize, crate::pad::AXES);
        assert_eq!(
            PAD_CONTROL_LEFT_STICK_UP as usize,
            crate::pad::FIRST_STICK_CONTROL
        );
        assert_eq!(PAD_CONTROL_RIGHT_STICK_RIGHT, PAD_CONTROLS - 1);
    }

    /// The cursor packs row over column, and no cursor is -1, which no position can be.
    #[test]
    fn the_cursor_packs_row_over_column() {
        assert_eq!(cursor_packed(Some((3, 15))), 15 << 8 | 3);
        assert_eq!(cursor_packed(Some((0, 0))), 0);
        assert_eq!(cursor_packed(Some((63, 15))), 0x0F3F);
        assert_eq!(cursor_packed(None), -1);
    }

    /// Each form of a machine an app hands over.
    #[test]
    fn a_machine_is_named_given_whole_or_left_to_the_default() {
        let (cfg, note) = config_of_spec("", false).unwrap();
        assert_eq!((cfg, note), (MachineConfig::base_16k(), None));
        let (cfg, _) = config_of_spec(" ei-48k ", false).unwrap();
        assert_eq!(cfg, MachineConfig::preset("ei-48k").unwrap());
        let whole = serde_json::to_string(&MachineConfig::ei_32k()).unwrap();
        assert_eq!(
            config_of_spec(&whole, false).unwrap().0,
            MachineConfig::ei_32k()
        );
        assert!(config_of_spec("nobody", false).is_err());

        // A saved machine missing a field starts; Apply refuses it.
        let mut short = serde_json::to_value(MachineConfig::ei_32k()).unwrap();
        short.as_object_mut().unwrap().remove("video");
        let short = short.to_string();
        assert!(config_of_spec(&short, false).is_err());
        let (cfg, note) = config_of_spec(&short, true).unwrap();
        assert_eq!(cfg.ram, MachineConfig::ei_32k().ram);
        assert!(note.is_some_and(|n| n.contains("video")));
    }

    /// Every readout answers, the static ones with no machine, and an unknown number is refused.
    #[test]
    fn every_readout_answers() {
        for what in [
            TEXT_PRESETS,
            TEXT_KEYBOARD,
            TEXT_PAD_KEYS,
            TEXT_SYNTAX,
            TEXT_CHAT_PROVIDERS,
            TEXT_FITTINGS,
            TEXT_MEDIA,
            TEXT_EDITOR,
            TEXT_ABOUT,
            TEXT_THEME,
            TEXT_LICENCES,
        ] {
            assert!(
                static_readout(what).is_some_and(|t| !t.is_empty()),
                "{what}"
            );
        }
        let mut e = emu("readouts");
        for what in [
            TEXT_DETAILS,
            TEXT_CONFIG,
            TEXT_SCREEN,
            TEXT_DISASM,
            TEXT_DEBUG,
            TEXT_CHAT,
            TEXT_CHAT_SETTINGS,
            TEXT_TAPE_HINT,
            TEXT_DIAGNOSTICS,
            TEXT_KEYS,
        ] {
            assert!(static_readout(what).is_none(), "{what} needs a machine");
            assert!(e.readout(what, 0, 4).is_ok(), "{what}");
        }
        assert!(e.readout(99, 0, 0).unwrap_err().contains("99"));
        e.shutdown();
    }

    /// Every file operation and chat action is answered, and an unknown number is refused.
    #[test]
    fn every_operation_and_action_is_known() {
        let mut e = emu("ops");
        assert!(e.file_op(OP_FLUSH_DISKS, 0, "").is_ok());
        assert!(e.file_op(OP_EJECT_TAPE, 0, "").is_ok());
        assert!(e.file_op(OP_STOP_RECORDING, 0, "").is_ok());
        assert!(e.file_op(OP_SAVE_STATE, 0, "a.snap").is_ok());
        assert!(e.file_op(OP_LOAD_STATE, 0, "a.snap").is_ok());
        assert!(e.file_op(OP_INSERT_DISK, 0, "missing.dsk").is_err());
        assert!(e.file_op(99, 0, "").unwrap_err().contains("99"));
        for what in [CHAT_EDITED, CHAT_STOP, CHAT_CLEAR] {
            assert!(e.chat_do(what).is_ok(), "{what}");
        }
        assert!(e.chat_do(99).unwrap_err().contains("99"));
        e.shutdown();
    }

    /// A key code past the matrix is refused, on both phones alike: Android cut 256 down to 0,
    /// which pressed `@`, and iOS clamped it to 255.
    #[test]
    fn a_key_code_past_the_matrix_is_refused() {
        assert_eq!(key_code(55), Ok(55));
        assert!(key_code(256).unwrap_err().contains("256"));
        assert!(key_code(-1).is_err());
    }

    /// The reasons a request got no answer, each said its own way.
    #[test]
    fn a_missed_answer_is_said_by_its_reason() {
        assert_eq!(
            missed(CHAT_NO_ANSWER, "offline".into()),
            Ok("offline".into())
        );
        assert_eq!(missed(CHAT_NO_KEY, String::new()), Err(KeyTrouble::NotKept));
        assert_eq!(
            missed(CHAT_TYPED_KEY_GONE, String::new()),
            Err(KeyTrouble::TypedGone)
        );
        assert_eq!(
            missed(CHAT_KEY_UNREADABLE, "denied".into()),
            Err(KeyTrouble::Unreadable("denied".into()))
        );
        assert_eq!(
            missed(42, "odd".into()),
            Ok("odd".into()),
            "unknown is no answer"
        );
    }
}
