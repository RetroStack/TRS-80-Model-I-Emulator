//! Every command the window carries out, in one table: what it is called, which menu and group
//! it sits in, the keys that reach it on each platform, whether it asks something before it acts,
//! and in a sentence what it does. The keys, the toolbar's tips, the Input tab's list and the
//! menus all read it, so a command has one name, one shortcut and one place.
//!
//! The rules the table keeps, each held by a test below:
//! - titles are in Title Case;
//! - "…" ends exactly the titles of commands that ask something before they act;
//! - no two commands that work in the same window share keys;
//! - no shortcut holds Ctrl and Alt together, which is AltGr on many keyboards;
//! - the keys that edit text belong to the Edit menu and nowhere else;
//! - every function key the window keeps is in the table;
//! - no shortcut reaches the machine.

// What a command may do, and running it, come in the next commit; the keys, the tips and the
// Input tab move onto the table after that, and the toolbar and the menus after them. `expect` rather than `allow`, so the build fails once all of it is
// used and this line is due to go.
#![expect(
    dead_code,
    reason = "the window's keys, tips and buttons move onto this table next"
)]

use crate::input::FUNCTION_KEYS;
use egui::{Key, KeyboardShortcut, ModifierNames, Modifiers};

/// Whether this is macOS, where a shortcut holds Cmd.
pub(crate) const MAC: bool = cfg!(target_os = "macos");

/// A command, as a menu item names it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Command {
    NewSource,
    Open,
    OpenSource,
    SaveSource,
    SaveSourceAs,
    CloseWindow,
    SaveState,
    LoadState,
    WriteDisksBack,
    SaveScreenshot,
    PauseResume,
    Reset,
    PowerCycle,
    QuarterSpeed,
    AuthenticSpeed,
    FourTimes,
    Unthrottled,
    Settings,
    Step,
    StepOver,
    ShowPc,
    Compile,
    CompileAndRun,
    Load,
    MediaLibrary,
    Debugger,
    FullScreen,
    Assembler,
    AssemblerChat,
}

/// The menu a command sits in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Menu {
    /// The application's own menu on macOS; on Windows and Linux its items go under File.
    App,
    File,
    Machine,
    Debug,
    Build,
    View,
    Window,
}

/// The window a command works in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Scope {
    Main,
    Assembler,
    Both,
}

impl Scope {
    /// Whether a command for this window works in `here`.
    pub(crate) fn includes(self, here: Scope) -> bool {
        self == Scope::Both || self == here
    }
}

/// One command's entry in the table.
pub(crate) struct Spec {
    /// Its title, or the one it reads while it is off where it reads two ways.
    pub(crate) title: &'static str,
    pub(crate) menu: Menu,
    /// Its group within the menu: a separator falls between one group and the next.
    pub(crate) group: u8,
    pub(crate) scope: Scope,
    /// Its keys on macOS and on Windows and Linux.
    mac: Option<KeyboardShortcut>,
    other: Option<KeyboardShortcut>,
    /// A second key that runs it too, the same on every platform: a function key it had before
    /// it had a menu, which a menu item cannot show beside its shortcut.
    alt: Option<KeyboardShortcut>,
    /// Whether it asks something before it acts: a file panel, a window, a question.
    pub(crate) asks: bool,
    /// What it does, in a phrase, for the Input tab's list and the tooltips.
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

const fn keys(modifiers: Modifiers, key: Key) -> Option<KeyboardShortcut> {
    Some(KeyboardShortcut::new(modifiers, key))
}

/// A function key, the same on every platform.
const fn f(key: Key) -> Option<KeyboardShortcut> {
    keys(Modifiers::NONE, key)
}

impl Command {
    /// Every command, a more specific shortcut before one it contains: egui matches a shortcut
    /// whether or not Shift is also held, so Cmd+T would take Shift+Cmd+T if it came first, and
    /// F12 would take Shift+F12. The ones with Cmd or Ctrl come first, in the order the Input
    /// tab lists them.
    pub(crate) const ALL: [Command; 29] = [
        Command::PauseResume,
        Command::StepOver,
        Command::Step,
        Command::SaveScreenshot,
        Command::Open,
        Command::NewSource,
        Command::OpenSource,
        Command::SaveSourceAs,
        Command::SaveSource,
        Command::Compile,
        Command::Load,
        Command::CompileAndRun,
        Command::CloseWindow,
        Command::FullScreen,
        Command::WriteDisksBack,
        Command::Settings,
        Command::QuarterSpeed,
        Command::AuthenticSpeed,
        Command::FourTimes,
        Command::Unthrottled,
        Command::Reset,
        Command::SaveState,
        Command::LoadState,
        Command::MediaLibrary,
        Command::Debugger,
        Command::AssemblerChat,
        Command::Assembler,
        Command::PowerCycle,
        Command::ShowPc,
    ];

    /// The command's entry in the table.
    pub(crate) fn spec(self) -> Spec {
        use Command::*;
        let spec = |title, menu, group, scope, mac, other, asks, does| Spec {
            title,
            menu,
            group,
            scope,
            mac,
            other,
            alt: None,
            asks,
            does,
        };
        let same = |title, menu, group, scope, k: Option<KeyboardShortcut>, asks, does| {
            spec(title, menu, group, scope, k, k, asks, does)
        };
        match self {
            NewSource => same(
                "New Source",
                Menu::File,
                0,
                Scope::Assembler,
                keys(CMD, Key::N),
                false,
                "in the assembler: a new, untitled source",
            ),
            Open => same(
                "Open…",
                Menu::File,
                0,
                Scope::Main,
                keys(CMD, Key::O),
                true,
                "open a disk, tape or program, or a source for the assembler",
            ),
            OpenSource => same(
                "Open Source…",
                Menu::File,
                0,
                Scope::Assembler,
                keys(CMD, Key::O),
                true,
                "in the assembler: open a source",
            ),
            SaveSource => same(
                "Save Source",
                Menu::File,
                0,
                Scope::Assembler,
                keys(CMD, Key::S),
                false,
                "in the assembler: save the source",
            ),
            SaveSourceAs => same(
                "Save Source As…",
                Menu::File,
                0,
                Scope::Assembler,
                keys(SHIFT_CMD, Key::S),
                true,
                "in the assembler: save the source as…",
            ),
            CloseWindow => same(
                "Close Window",
                Menu::File,
                0,
                Scope::Assembler,
                keys(CMD, Key::W),
                false,
                "in the assembler: close the window",
            ),
            SaveState => same(
                "Save State",
                Menu::File,
                1,
                Scope::Main,
                f(Key::F6),
                false,
                "save the machine into the slot named on the Program tab",
            ),
            LoadState => same(
                "Load State",
                Menu::File,
                1,
                Scope::Main,
                f(Key::F7),
                false,
                "put back the state saved in that slot",
            ),
            WriteDisksBack => spec(
                "Write Disks Back",
                Menu::File,
                1,
                Scope::Main,
                keys(OPT_CMD, Key::S),
                keys(CTRL_SHIFT, Key::D),
                false,
                "write disks with unsaved changes back to their files",
            ),
            SaveScreenshot => same(
                "Save Screenshot…",
                Menu::File,
                2,
                Scope::Main,
                keys(CMD, Key::E),
                true,
                "save a screenshot",
            ),
            PauseResume => same(
                "Pause",
                Menu::Machine,
                0,
                Scope::Both,
                keys(CMD, Key::P),
                false,
                "pause, or resume",
            ),
            Reset => same(
                "Reset",
                Menu::Machine,
                0,
                Scope::Main,
                f(Key::F5),
                false,
                "the RESET button, a warm start",
            ),
            PowerCycle => same(
                "Power Cycle",
                Menu::Machine,
                0,
                Scope::Main,
                None,
                false,
                "clear memory and start the ROM again",
            ),
            QuarterSpeed => same(
                "Quarter Speed",
                Menu::Machine,
                1,
                Scope::Main,
                f(Key::F1),
                false,
                "run at a quarter of the real speed",
            ),
            AuthenticSpeed => same(
                "Authentic Speed",
                Menu::Machine,
                1,
                Scope::Main,
                f(Key::F2),
                false,
                "run at the real 1.774 MHz",
            ),
            FourTimes => same(
                "Four Times",
                Menu::Machine,
                1,
                Scope::Main,
                f(Key::F3),
                false,
                "run four times as fast",
            ),
            Unthrottled => same(
                "Unthrottled",
                Menu::Machine,
                1,
                Scope::Main,
                f(Key::F4),
                false,
                "run as fast as this computer can",
            ),
            // Cmd+, as every Mac application's settings are, and F10 as it always was.
            Settings => Spec {
                alt: f(Key::F10),
                ..same(
                    "Settings…",
                    Menu::App,
                    0,
                    Scope::Main,
                    keys(CMD, Key::Comma),
                    true,
                    "open or close Settings",
                )
            },
            Step => same(
                "Step",
                Menu::Debug,
                0,
                Scope::Both,
                keys(CMD, Key::T),
                false,
                "step one instruction, pausing first",
            ),
            StepOver => same(
                "Step Over",
                Menu::Debug,
                0,
                Scope::Both,
                keys(SHIFT_CMD, Key::T),
                false,
                "step over: a call, a restart or a block move runs to the next instruction",
            ),
            ShowPc => same(
                "Show PC",
                Menu::Debug,
                0,
                Scope::Main,
                None,
                false,
                "show where the processor is",
            ),
            Compile => same(
                "Compile",
                Menu::Build,
                0,
                Scope::Assembler,
                keys(CMD, Key::B),
                false,
                "in the assembler: compile",
            ),
            CompileAndRun => same(
                "Compile and Run",
                Menu::Build,
                0,
                Scope::Assembler,
                keys(CMD, Key::R),
                false,
                "in the assembler: compile and run",
            ),
            Load => same(
                "Load",
                Menu::Build,
                0,
                Scope::Assembler,
                keys(CMD, Key::L),
                false,
                "in the assembler: load and stop at the entry",
            ),
            MediaLibrary => same(
                "Media",
                Menu::View,
                0,
                Scope::Main,
                f(Key::F8),
                false,
                "show or hide the media library",
            ),
            Debugger => same(
                "Debugger",
                Menu::View,
                0,
                Scope::Main,
                f(Key::F9),
                false,
                "show or hide the debugger",
            ),
            FullScreen => spec(
                "Enter Full Screen",
                Menu::View,
                1,
                Scope::Main,
                keys(CTRL_CMD, Key::F),
                keys(CTRL_SHIFT, Key::F),
                false,
                "enter or leave full screen",
            ),
            Assembler => same(
                "Assembler",
                Menu::Window,
                0,
                Scope::Main,
                f(Key::F12),
                false,
                "show or hide the assembler",
            ),
            AssemblerChat => same(
                "Assembler Chat",
                Menu::Window,
                0,
                Scope::Main,
                keys(Modifiers::SHIFT, Key::F12),
                false,
                "the assembler's Chat tab",
            ),
        }
    }

    /// The keys on this platform, or on macOS when `mac`.
    pub(crate) fn keys(self, mac: bool) -> Option<KeyboardShortcut> {
        let spec = self.spec();
        if mac {
            spec.mac
        } else {
            spec.other
        }
    }

    /// Every key that runs the command on this platform, or on macOS when `mac`: its shortcut,
    /// then its second key.
    pub(crate) fn all_keys(self, mac: bool) -> impl Iterator<Item = KeyboardShortcut> {
        self.keys(mac).into_iter().chain(self.spec().alt)
    }

    /// Whether the command's key is a function key: those the Input tab lists by hand, with
    /// what each means.
    fn on_function_key(self) -> bool {
        self.keys(MAC)
            .is_some_and(|k| FUNCTION_KEYS.contains(&k.logical_key))
    }

    /// The keys in words: "Cmd+P" on macOS, "Ctrl+P" elsewhere. Words, not the symbols macOS
    /// menus use, so they read the same in a tooltip and a screen reader.
    pub(crate) fn key_text(self, mac: bool) -> Option<String> {
        self.keys(mac).map(|k| k.format(&ModifierNames::NAMES, mac))
    }

    /// Both platforms' keys, for the Input tab: one list, the same on every machine.
    pub(crate) fn both_key_texts(self) -> Option<String> {
        let (mac, other) = (self.key_text(true)?, self.key_text(false)?);
        let spec = self.spec();
        // The same keys, which each platform names in its own words and order.
        Some(if spec.mac == spec.other {
            format!("{mac} / {other}")
        } else {
            format!("{mac} (macOS) / {other}")
        })
    }

    /// The commands the Input tab lists from the table: those with Cmd or Ctrl. The function
    /// keys it lists by hand, each with what it means.
    pub(crate) fn listed() -> impl Iterator<Item = Command> {
        Command::ALL
            .into_iter()
            .filter(|c| c.keys(MAC).is_some() && !c.on_function_key())
    }
}

/// `tip` with the shortcut for `command` in front, as the function keys' tips put theirs:
/// "Cmd+P — pause the machine".
pub(crate) fn tip(command: Command, tip: &str) -> String {
    match command.key_text(MAC) {
        Some(keys) if !command.on_function_key() => format!("{keys} — {tip}"),
        _ => tip.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Titles are in Title Case, as every menu on a Mac is: each word capitalised but the short
    /// joining words inside a title.
    #[test]
    fn titles_are_in_title_case() {
        const SMALL: [&str; 9] = ["a", "an", "and", "at", "for", "in", "of", "or", "to"];
        let titles = Command::ALL.iter().map(|c| c.spec().title);
        for title in titles {
            for (i, word) in title.trim_end_matches('…').split(' ').enumerate() {
                let first = word.chars().next().unwrap();
                let small = i > 0 && SMALL.contains(&word);
                assert!(
                    small || first.is_uppercase(),
                    "{word:?} in {title:?} is not capitalised"
                );
                assert!(
                    !(i > 0
                        && SMALL.contains(&word.to_lowercase().as_str())
                        && first.is_uppercase()),
                    "{word:?} in {title:?} should be lower case"
                );
            }
        }
    }

    /// "…" ends a title exactly when the command asks something before it acts.
    #[test]
    fn an_ellipsis_means_the_command_asks_first() {
        for c in Command::ALL {
            let spec = c.spec();
            assert_eq!(
                spec.title.ends_with('…'),
                spec.asks,
                "{c:?}: {:?} asks={}",
                spec.title,
                spec.asks
            );
            assert!(!spec.title.contains(".."), "{c:?}: dots, not an ellipsis");
        }
    }

    /// No two commands that work in the same window share keys, on either platform.
    #[test]
    fn no_shortcut_is_used_twice_in_a_window() {
        for mac in [true, false] {
            for (i, a) in Command::ALL.iter().enumerate() {
                for ka in a.all_keys(mac) {
                    for b in &Command::ALL[i + 1..] {
                        let shared = [Scope::Main, Scope::Assembler]
                            .into_iter()
                            .any(|w| a.spec().scope.includes(w) && b.spec().scope.includes(w));
                        if shared {
                            assert!(
                                !b.all_keys(mac).any(|kb| kb == ka),
                                "{a:?} and {b:?} on mac={mac}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// A shortcut that contains another comes before it, or the shorter one would take it:
    /// egui matches Cmd+S whether or not Shift is held, and F12 with Shift held.
    #[test]
    fn a_shortcut_comes_before_any_it_contains() {
        for mac in [true, false] {
            for (i, a) in Command::ALL.iter().enumerate() {
                for (ka, b) in a
                    .all_keys(mac)
                    .flat_map(|ka| Command::ALL[..i].iter().map(move |b| (ka, b)))
                {
                    for kb in b.all_keys(mac) {
                        let shared = [Scope::Main, Scope::Assembler]
                            .into_iter()
                            .any(|w| a.spec().scope.includes(w) && b.spec().scope.includes(w));
                        let contains = shared
                            && ka.logical_key == kb.logical_key
                            && ka.modifiers.shift
                            && !kb.modifiers.shift;
                        assert!(!contains, "{a:?} comes after {b:?}, which would take it");
                    }
                }
            }
        }
    }

    /// No shortcut holds Ctrl and Alt together: on many keyboards that is AltGr, which types @
    /// and the brackets.
    #[test]
    fn no_shortcut_holds_ctrl_and_alt() {
        for mac in [true, false] {
            for c in Command::ALL {
                for k in c.all_keys(mac) {
                    let ctrl = k.modifiers.ctrl || (!mac && k.modifiers.command);
                    assert!(!(ctrl && k.modifiers.alt), "{c:?} on mac={mac}");
                }
            }
        }
    }

    /// The keys that edit text, Cmd or Ctrl with Z, X, C, V and A, are the Edit menu's and no
    /// other command's: taken here, they would stop working in every text field.
    #[test]
    fn the_text_editing_keys_are_left_alone() {
        for mac in [true, false] {
            for c in Command::ALL {
                for k in c.all_keys(mac) {
                    let held = k.modifiers.command || k.modifiers.ctrl || k.modifiers.mac_cmd;
                    let editing = [Key::Z, Key::X, Key::C, Key::V, Key::A, Key::Y];
                    assert!(
                        !(held && editing.contains(&k.logical_key)),
                        "{c:?} takes a text-editing key on mac={mac}"
                    );
                }
            }
        }
    }

    /// Every function key the window keeps for itself is a command's, so each is in the menus
    /// and the tips, and no key does something no list names.
    #[test]
    fn every_function_key_is_a_commands() {
        for key in FUNCTION_KEYS {
            let found = Command::ALL.iter().any(|c| {
                c.all_keys(MAC)
                    .any(|k| k == KeyboardShortcut::new(Modifiers::NONE, key))
            });
            assert!(found, "{key:?} is kept by the window but no command's");
        }
    }

    /// No shortcut reaches the machine: each holds Cmd or Ctrl, which the machine is never
    /// given, or is a function key the window keeps.
    #[test]
    fn no_shortcut_reaches_the_machine() {
        for mac in [true, false] {
            for c in Command::ALL {
                for k in c.all_keys(mac) {
                    let held = k.modifiers.command || k.modifiers.ctrl || k.modifiers.mac_cmd;
                    assert!(
                        held || FUNCTION_KEYS.contains(&k.logical_key),
                        "{c:?} on mac={mac} would reach the machine"
                    );
                }
            }
        }
    }

    /// The keys read as each platform writes them, and a tip names its shortcut in front, as the
    /// function keys' tips already name theirs.
    #[test]
    fn shortcuts_read_as_each_platform_writes_them() {
        let pause = Command::PauseResume;
        assert_eq!(pause.key_text(true).unwrap(), "Cmd+P");
        assert_eq!(pause.key_text(false).unwrap(), "Ctrl+P");
        assert_eq!(pause.both_key_texts().unwrap(), "Cmd+P / Ctrl+P");
        assert_eq!(Command::StepOver.key_text(false).unwrap(), "Ctrl+Shift+T");
        let write = Command::WriteDisksBack;
        assert_eq!(write.key_text(false).unwrap(), "Ctrl+Shift+D");
        assert!(write.both_key_texts().unwrap().contains("(macOS)"));
        assert_eq!(Command::PowerCycle.key_text(false), None);
        assert!(
            tip(Command::Reset, "warm start").starts_with("warm"),
            "F5 is in its tip already"
        );
        let keys = Command::PauseResume.key_text(MAC).unwrap();
        assert_eq!(
            tip(Command::PauseResume, "pause"),
            format!("{keys} — pause")
        );
    }
}
