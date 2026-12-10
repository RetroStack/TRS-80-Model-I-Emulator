//! The window's keyboard shortcuts: one table of key, action and what it does, which the
//! dispatch, the tooltips and the Input tab all read.
//!
//! Only the function keys had a route. The toolbar, the lamps and the tabs never take the
//! keyboard focus, by design, and Esc is BREAK, so pausing, a screenshot, writing disks back,
//! leaving full screen and the debugger's Step and Over could not be reached from the keyboard.
//!
//! Each shortcut holds Cmd on macOS and Ctrl elsewhere, which the machine never receives: a key
//! pressed with either is the window's, and `keyboard_posts` holds it back.
//!
//! The assembler is a window of its own, with its own shortcuts: Save, Open, Compile and the
//! rest had no keys at all. Each window reads only the shortcuts that work in it.

use crate::debugger::DebugAction;
use crate::toolbar::Action;
use eframe::egui::{Key, KeyboardShortcut, ModifierNames, Modifiers};

/// What a shortcut does: a toolbar button's action, a debugger button's or the assembler's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Command {
    Bar(Action),
    Debug(DebugAction),
    Editor(EditorCommand),
    /// Open any file the machine reads, each going where it belongs.
    Open,
}

/// The assembler bar's buttons, and closing its window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum EditorCommand {
    New,
    Open,
    Save,
    SaveAs,
    Compile,
    Load,
    Run,
    Close,
}

/// The window a shortcut works in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Window {
    Main,
    Assembler,
    Both,
}

impl Window {
    /// Whether a shortcut for this window works in `here`.
    pub(crate) fn includes(self, here: Window) -> bool {
        self == Window::Both || self == here
    }
}

/// One shortcut, as macOS and as Windows and Linux write it.
pub(crate) struct Shortcut {
    pub(crate) command: Command,
    pub(crate) window: Window,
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

const fn both(
    command: Command,
    window: Window,
    modifiers: Modifiers,
    key: Key,
    does: &'static str,
) -> Shortcut {
    Shortcut {
        command,
        window,
        mac: KeyboardShortcut::new(modifiers, key),
        other: KeyboardShortcut::new(modifiers, key),
        does,
    }
}

/// The assembler's, by name, for the table below.
const fn editor(c: EditorCommand, modifiers: Modifiers, key: Key, does: &'static str) -> Shortcut {
    both(Command::Editor(c), Window::Assembler, modifiers, key, does)
}

/// Every shortcut, a more specific one before one it contains. egui matches a shortcut whether
/// or not Shift is also held, so Cmd+T would take Shift+Cmd+T if it came first.
pub(crate) const SHORTCUTS: [Shortcut; 15] = [
    both(
        Command::Bar(Action::PauseResume),
        Window::Both,
        CMD,
        Key::P,
        "pause, or resume",
    ),
    both(
        Command::Debug(DebugAction::Over),
        Window::Both,
        SHIFT_CMD,
        Key::T,
        "step over: a call, a restart or a block move runs to the next instruction",
    ),
    both(
        Command::Debug(DebugAction::Step),
        Window::Both,
        CMD,
        Key::T,
        "step one instruction, pausing first",
    ),
    both(
        Command::Bar(Action::Screenshot),
        Window::Main,
        CMD,
        Key::E,
        "save a screenshot",
    ),
    both(
        Command::Open,
        Window::Main,
        CMD,
        Key::O,
        "open a disk, tape or program, or a source for the assembler",
    ),
    editor(
        EditorCommand::New,
        CMD,
        Key::N,
        "in the assembler: a new, untitled source",
    ),
    editor(
        EditorCommand::Open,
        CMD,
        Key::O,
        "in the assembler: open a source",
    ),
    editor(
        EditorCommand::SaveAs,
        SHIFT_CMD,
        Key::S,
        "in the assembler: save the source as…",
    ),
    editor(
        EditorCommand::Save,
        CMD,
        Key::S,
        "in the assembler: save the source",
    ),
    editor(
        EditorCommand::Compile,
        CMD,
        Key::B,
        "in the assembler: compile",
    ),
    editor(
        EditorCommand::Load,
        CMD,
        Key::L,
        "in the assembler: load and stop at the entry",
    ),
    editor(
        EditorCommand::Run,
        CMD,
        Key::R,
        "in the assembler: compile and run",
    ),
    editor(
        EditorCommand::Close,
        CMD,
        Key::W,
        "in the assembler: close the window",
    ),
    Shortcut {
        command: Command::Bar(Action::Fullscreen),
        window: Window::Main,
        mac: KeyboardShortcut::new(CTRL_CMD, Key::F),
        other: KeyboardShortcut::new(CTRL_SHIFT, Key::F),
        does: "enter or leave full screen",
    },
    Shortcut {
        command: Command::Bar(Action::WriteDisks),
        window: Window::Main,
        mac: KeyboardShortcut::new(OPT_CMD, Key::S),
        other: KeyboardShortcut::new(CTRL_SHIFT, Key::D),
        does: "write disks with unsaved changes back to their files",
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

/// The shortcut for `command`, if it has one. Resume and Pause are the two halves of one key.
pub(crate) fn of(command: Command) -> Option<&'static Shortcut> {
    let command = match command {
        Command::Debug(DebugAction::Resume | DebugAction::Pause) => {
            Command::Bar(Action::PauseResume)
        }
        other => other,
    };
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

    /// Every shortcut holds Cmd or Ctrl, so none reaches the machine, and no two that work in
    /// the same window are alike.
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
                    let shared = [Window::Main, Window::Assembler]
                        .into_iter()
                        .any(|w| a.window.includes(w) && b.window.includes(w));
                    if shared {
                        assert_ne!(k, b.keys(mac), "{:?} and {:?}", a.command, b.command);
                    }
                }
            }
        }
    }

    /// A shortcut that contains another comes before it, or the shorter one would take it:
    /// egui matches Cmd+S whether or not Shift is held.
    #[test]
    fn a_shortcut_comes_before_any_it_contains() {
        for mac in [true, false] {
            for (i, a) in SHORTCUTS.iter().enumerate() {
                for b in &SHORTCUTS[..i] {
                    let (ka, kb) = (a.keys(mac), b.keys(mac));
                    let shared = [Window::Main, Window::Assembler]
                        .into_iter()
                        .any(|w| a.window.includes(w) && b.window.includes(w));
                    let contains = shared
                        && ka.logical_key == kb.logical_key
                        && ka.modifiers.shift
                        && !kb.modifiers.shift;
                    assert!(
                        !contains,
                        "{:?} comes after {:?}, which would take it",
                        a.command, b.command
                    );
                }
            }
        }
    }

    /// Resume and Pause, in either debugger, name the one key that does both.
    #[test]
    fn resume_and_pause_name_the_pause_key() {
        assert_eq!(
            tip(Command::Debug(DebugAction::Resume), "run on", false),
            "Ctrl+P - run on"
        );
        assert_eq!(
            tip(Command::Editor(EditorCommand::Run), "run it", true),
            "Cmd+R - run it"
        );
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
