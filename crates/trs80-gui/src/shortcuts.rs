//! The window's keyboard shortcuts: one table of key, action and what it does, which the
//! dispatch, the tooltips and the Input tab all read.
//!
//! Only the function keys had a route. The toolbar, the lamps and the tabs never take the
//! keyboard focus, by design, and Esc is BREAK, so pausing, a screenshot, writing disks back,
//! leaving full screen and the debugger's Step and Over could not be reached from the keyboard.
//!
//! Each shortcut holds Cmd on macOS and Ctrl elsewhere, which the machine never receives: a key
//! pressed with either is the window's, and `keyboard_posts` holds it back.

use crate::debugger::DebugAction;
use crate::toolbar::Action;
use eframe::egui::{Key, KeyboardShortcut, ModifierNames, Modifiers};

/// What a shortcut does: a toolbar button's action or a debugger button's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Command {
    Bar(Action),
    Debug(DebugAction),
}

/// One shortcut, as macOS and as Windows and Linux write it.
pub(crate) struct Shortcut {
    pub(crate) command: Command,
    mac: KeyboardShortcut,
    other: KeyboardShortcut,
    /// What it does, for the Input tab's key list.
    pub(crate) does: &'static str,
}

/// Cmd on macOS, Ctrl elsewhere.
const CMD: Modifiers = Modifiers::COMMAND;
const SHIFT_CMD: Modifiers = Modifiers {
    shift: true,
    ..Modifiers::COMMAND
};
/// Control and Command together, which is macOS's full-screen key.
const CTRL_CMD: Modifiers = Modifiers {
    ctrl: true,
    ..Modifiers::MAC_CMD
};
const OPT_CMD: Modifiers = Modifiers {
    alt: true,
    ..Modifiers::MAC_CMD
};
const CTRL_SHIFT: Modifiers = Modifiers {
    shift: true,
    ..Modifiers::CTRL
};

const fn both(command: Command, modifiers: Modifiers, key: Key, does: &'static str) -> Shortcut {
    Shortcut {
        command,
        mac: KeyboardShortcut::new(modifiers, key),
        other: KeyboardShortcut::new(modifiers, key),
        does,
    }
}

/// Every shortcut, a more specific one before one it contains. egui matches a shortcut whether
/// or not Shift is also held, so Cmd+T would take Shift+Cmd+T if it came first.
pub(crate) const SHORTCUTS: [Shortcut; 6] = [
    both(
        Command::Bar(Action::PauseResume),
        CMD,
        Key::P,
        "pause, or resume",
    ),
    both(
        Command::Debug(DebugAction::Over),
        SHIFT_CMD,
        Key::T,
        "step over: a call, a restart or a block move runs to the next instruction",
    ),
    both(
        Command::Debug(DebugAction::Step),
        CMD,
        Key::T,
        "step one instruction, pausing first",
    ),
    both(
        Command::Bar(Action::Screenshot),
        CMD,
        Key::E,
        "save a screenshot",
    ),
    Shortcut {
        command: Command::Bar(Action::Fullscreen),
        mac: KeyboardShortcut::new(CTRL_CMD, Key::F),
        other: KeyboardShortcut::new(CTRL_SHIFT, Key::F),
        does: "enter or leave full screen",
    },
    Shortcut {
        command: Command::Bar(Action::WriteDisks),
        mac: KeyboardShortcut::new(OPT_CMD, Key::S),
        other: KeyboardShortcut::new(CTRL_SHIFT, Key::D),
        does: "write modified disks back to their files",
    },
];

impl Shortcut {
    /// The keys on this platform, or on macOS when `mac`.
    pub(crate) fn keys(&self, mac: bool) -> KeyboardShortcut {
        if mac {
            self.mac
        } else {
            self.other
        }
    }

    /// The keys in words: "Cmd+P" on macOS, "Ctrl+P" elsewhere. Words, not the symbols macOS
    /// menus use, so they read the same in a tooltip and a screen reader.
    pub(crate) fn text(&self, mac: bool) -> String {
        self.keys(mac).format(&ModifierNames::NAMES, mac)
    }

    /// Both platforms' keys, for the Input tab: one list, the same on every machine.
    pub(crate) fn both_texts(&self) -> String {
        let (mac, other) = (self.text(true), self.text(false));
        // The same keys, which each platform names in its own words and order.
        if self.mac == self.other {
            format!("{mac} / {other}")
        } else {
            format!("{mac} (macOS) / {other}")
        }
    }
}

/// The shortcut for `command`, if it has one.
pub(crate) fn of(command: Command) -> Option<&'static Shortcut> {
    SHORTCUTS.iter().find(|s| s.command == command)
}

/// `tip` with the shortcut for `command` in front, as the function keys' tips put theirs:
/// "Cmd+P - pause the machine".
pub(crate) fn tip(command: Command, tip: &str, mac: bool) -> String {
    match of(command) {
        Some(s) => format!("{} - {tip}", s.text(mac)),
        None => tip.to_owned(),
    }
}

/// Whether this is macOS, where a shortcut holds Cmd.
pub(crate) const MAC: bool = cfg!(target_os = "macos");

#[cfg(test)]
mod tests {
    use super::*;

    /// Every shortcut holds Cmd or Ctrl, so none reaches the machine, and no two are alike.
    #[test]
    fn every_shortcut_is_the_windows_and_none_repeats() {
        for mac in [true, false] {
            for (i, a) in SHORTCUTS.iter().enumerate() {
                let k = a.keys(mac);
                assert!(
                    k.modifiers.command || k.modifiers.ctrl || k.modifiers.mac_cmd,
                    "{:?} on mac={mac} would reach the machine",
                    a.command
                );
                for b in &SHORTCUTS[i + 1..] {
                    assert_ne!(k, b.keys(mac), "{:?} and {:?}", a.command, b.command);
                }
            }
        }
    }

    /// The keys read as each platform writes them.
    #[test]
    fn shortcuts_read_as_each_platform_writes_them() {
        let pause = of(Command::Bar(Action::PauseResume)).unwrap();
        assert_eq!(pause.text(true), "Cmd+P");
        assert_eq!(pause.text(false), "Ctrl+P");
        assert_eq!(pause.both_texts(), "Cmd+P / Ctrl+P");
        let over = of(Command::Debug(DebugAction::Over)).unwrap();
        assert_eq!(over.text(false), "Ctrl+Shift+T");
        let write = of(Command::Bar(Action::WriteDisks)).unwrap();
        assert_eq!(write.text(false), "Ctrl+Shift+D");
        assert!(
            write.both_texts().contains("(macOS)"),
            "{}",
            write.both_texts()
        );
        assert_eq!(
            tip(Command::Bar(Action::Screenshot), "save the screen", false),
            "Ctrl+E - save the screen"
        );
        assert_eq!(tip(Command::Bar(Action::Power), "power", false), "power");
    }
}
