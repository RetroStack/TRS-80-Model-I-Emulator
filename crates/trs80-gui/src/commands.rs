//! Every command the window carries out, in one table: what it is called, which menu and group
//! it sits in, the keys that reach it on each platform, whether it asks something before it acts,
//! and in a sentence what it does. The keys, the toolbar's tips, the Input tab's list and the
//! menus all read it, so a command has one name, one shortcut and one place.
//!
//! What a command may do now ([`Command::enabled`]), whether it is ticked ([`Command::checked`])
//! and what it is called while it reads both ways ([`Command::title`]) come from [`Facts`]: a few
//! things the window already knows each frame, read from the published `MachineView` and the
//! window's own state, never from a trip to the machine thread.
//!
//! The rules the table keeps, each held by a test below:
//! - titles are in Title Case;
//! - "…" ends exactly the titles of commands that ask something before they act;
//! - no two commands that work in the same window share keys;
//! - no shortcut holds Ctrl and Alt together, which is AltGr on many keyboards;
//! - the keys that edit text belong to the Edit menu and nowhere else;
//! - every function key the window keeps is in the table;
//! - no shortcut reaches the machine.

use crate::debugger::DebugAction;
use crate::editor::EditorCommand;
use crate::input::FUNCTION_KEYS;
use crate::toolbar::{Action, Bar};
use crate::window_state::Pane;
use crate::{speed_said, App};
use egui::{Key, KeyboardShortcut, ModifierNames, Modifiers};
use trs80_host::{MachineView, Speed};

/// Whether this is macOS, where a shortcut holds Cmd.
pub(crate) const MAC: bool = cfg!(target_os = "macos");

/// A command, as a menu item names it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Command {
    NewSource,
    Open,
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
    StoragePane,
    ProgramPane,
    Debugger,
    FullScreen,
    ToggleSidebar,
    Assembler,
    AssemblerChat,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
    About,
    KeyboardReference,
    CopyDiagnostics,
    ReportProblem,
    Licences,
}

/// The menu a command sits in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Menu {
    /// The application's own menu on macOS; on Windows and Linux its items go under File.
    App,
    File,
    Edit,
    Machine,
    Debug,
    Build,
    View,
    Window,
    Help,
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
    pub(crate) const ALL: [Command; 42] = [
        Command::PauseResume,
        Command::StepOver,
        Command::Step,
        Command::SaveScreenshot,
        Command::Open,
        Command::NewSource,
        Command::SaveSourceAs,
        Command::SaveSource,
        Command::Compile,
        Command::Load,
        Command::CompileAndRun,
        Command::CloseWindow,
        Command::FullScreen,
        Command::ToggleSidebar,
        Command::WriteDisksBack,
        Command::Settings,
        Command::Undo,
        Command::Redo,
        Command::Cut,
        Command::Copy,
        Command::Paste,
        Command::SelectAll,
        Command::KeyboardReference,
        Command::QuarterSpeed,
        Command::AuthenticSpeed,
        Command::FourTimes,
        Command::Unthrottled,
        Command::Reset,
        Command::SaveState,
        Command::LoadState,
        Command::MediaLibrary,
        Command::StoragePane,
        Command::ProgramPane,
        Command::Debugger,
        Command::AssemblerChat,
        Command::Assembler,
        Command::PowerCycle,
        Command::ShowPc,
        Command::About,
        Command::CopyDiagnostics,
        Command::ReportProblem,
        Command::Licences,
    ];

    /// The command's entry in the table.
    pub(crate) fn spec(self) -> Spec {
        use Command::*;
        let spec = |title, menu, group, scope, mac, other, does| Spec {
            title,
            menu,
            group,
            scope,
            mac,
            other,
            alt: None,
            does,
        };
        let same = |title, menu, group, scope, k: Option<KeyboardShortcut>, does| {
            spec(title, menu, group, scope, k, k, does)
        };
        match self {
            NewSource => same(
                "New Source",
                Menu::File,
                0,
                Scope::Assembler,
                keys(CMD, Key::N),
                "in the assembler: a new, untitled source",
            ),
            // One Open… in every window, which sends the file where it belongs.
            Open => same(
                "Open…",
                Menu::File,
                0,
                Scope::Both,
                keys(CMD, Key::O),
                "open a disk, tape or program, or a source for the assembler",
            ),
            SaveSource => same(
                "Save Source",
                Menu::File,
                0,
                Scope::Assembler,
                keys(CMD, Key::S),
                "in the assembler: save the source",
            ),
            SaveSourceAs => same(
                "Save Source As…",
                Menu::File,
                0,
                Scope::Assembler,
                keys(SHIFT_CMD, Key::S),
                "in the assembler: save the source as…",
            ),
            CloseWindow => same(
                "Close Window",
                Menu::File,
                0,
                Scope::Assembler,
                keys(CMD, Key::W),
                "close the assembler or Settings, whichever is in front",
            ),
            SaveState => same(
                "Save State",
                Menu::File,
                1,
                Scope::Main,
                f(Key::F6),
                "save the machine into the slot named on the Program pane",
            ),
            LoadState => same(
                "Load State",
                Menu::File,
                1,
                Scope::Main,
                f(Key::F7),
                "put back the state saved in that slot",
            ),
            WriteDisksBack => spec(
                "Write Disks Back",
                Menu::File,
                1,
                Scope::Main,
                keys(OPT_CMD, Key::S),
                keys(CTRL_SHIFT, Key::D),
                "write disks with unsaved changes back to their files",
            ),
            SaveScreenshot => same(
                "Save Screenshot…",
                Menu::File,
                2,
                Scope::Main,
                keys(CMD, Key::E),
                "save a screenshot",
            ),
            PauseResume => same(
                "Pause",
                Menu::Machine,
                0,
                Scope::Both,
                keys(CMD, Key::P),
                "pause, or resume",
            ),
            Reset => same(
                "Reset",
                Menu::Machine,
                0,
                Scope::Main,
                f(Key::F5),
                "the RESET button, a warm start",
            ),
            PowerCycle => same(
                "Power Cycle",
                Menu::Machine,
                0,
                Scope::Main,
                None,
                "clear memory and start the ROM again",
            ),
            QuarterSpeed => same(
                "Quarter Speed",
                Menu::Machine,
                1,
                Scope::Main,
                f(Key::F1),
                "run at a quarter of the real speed",
            ),
            AuthenticSpeed => same(
                "Authentic Speed",
                Menu::Machine,
                1,
                Scope::Main,
                f(Key::F2),
                "run at the real 1.774 MHz",
            ),
            FourTimes => same(
                "Four Times",
                Menu::Machine,
                1,
                Scope::Main,
                f(Key::F3),
                "run four times as fast",
            ),
            Unthrottled => same(
                "Unthrottled",
                Menu::Machine,
                1,
                Scope::Main,
                f(Key::F4),
                "run as fast as this computer can",
            ),
            // Cmd+, as every Mac application's settings are, and F10 as it always was.
            Settings => Spec {
                alt: f(Key::F10),
                ..same(
                    "Settings…",
                    Menu::App,
                    1,
                    Scope::Main,
                    keys(CMD, Key::Comma),
                    "open or close Settings",
                )
            },
            Step => same(
                "Step",
                Menu::Debug,
                0,
                Scope::Both,
                keys(CMD, Key::T),
                "step one instruction, pausing first",
            ),
            StepOver => same(
                "Step Over",
                Menu::Debug,
                0,
                Scope::Both,
                keys(SHIFT_CMD, Key::T),
                "step over: a call, a restart or a block move runs to the next instruction",
            ),
            ShowPc => same(
                "Show PC",
                Menu::Debug,
                0,
                Scope::Main,
                None,
                "show where the processor is",
            ),
            Compile => same(
                "Compile",
                Menu::Build,
                0,
                Scope::Assembler,
                keys(CMD, Key::B),
                "in the assembler: compile",
            ),
            CompileAndRun => same(
                "Compile and Run",
                Menu::Build,
                0,
                Scope::Assembler,
                keys(CMD, Key::R),
                "in the assembler: compile and run",
            ),
            Load => same(
                "Load",
                Menu::Build,
                0,
                Scope::Assembler,
                keys(CMD, Key::L),
                "in the assembler: load and stop at the entry",
            ),
            // ⌘1 as the first pane, and F8 as it always was.
            MediaLibrary => Spec {
                alt: f(Key::F8),
                ..same(
                    "Media",
                    Menu::View,
                    0,
                    Scope::Main,
                    keys(CMD, Key::Num1),
                    "show the Media pane, or hide the sidebar if it is showing",
                )
            },
            // The sidebar's panes, numbered in the switcher's order.
            StoragePane => same(
                "Storage",
                Menu::View,
                0,
                Scope::Main,
                keys(CMD, Key::Num2),
                "show the Storage pane, or hide the sidebar if it is showing",
            ),
            ProgramPane => same(
                "Program",
                Menu::View,
                0,
                Scope::Main,
                keys(CMD, Key::Num3),
                "show the Program pane, or hide the sidebar if it is showing",
            ),
            // ⌘4 as the last pane, and F9 as it always was.
            Debugger => Spec {
                alt: f(Key::F9),
                ..same(
                    "Debugger",
                    Menu::View,
                    0,
                    Scope::Main,
                    keys(CMD, Key::Num4),
                    "show the Debugger pane, or hide the sidebar if it is showing",
                )
            },
            // The keys every text field already answers to. The window leaves them to egui; the
            // macOS menu bar takes them, and hands each edit to the field that has the keyboard.
            Undo => same(
                "Undo",
                Menu::Edit,
                0,
                Scope::Both,
                keys(CMD, Key::Z),
                "undo, in the field that has the keyboard",
            ),
            Redo => same(
                "Redo",
                Menu::Edit,
                0,
                Scope::Both,
                keys(SHIFT_CMD, Key::Z),
                "redo, in the field that has the keyboard",
            ),
            Cut => same(
                "Cut",
                Menu::Edit,
                1,
                Scope::Both,
                keys(CMD, Key::X),
                "cut the selection",
            ),
            Copy => same(
                "Copy",
                Menu::Edit,
                1,
                Scope::Both,
                keys(CMD, Key::C),
                "copy the selection, or the screen's text",
            ),
            Paste => same(
                "Paste",
                Menu::Edit,
                1,
                Scope::Both,
                keys(CMD, Key::V),
                "paste into the field that has the keyboard, or type it into the machine",
            ),
            SelectAll => same(
                "Select All",
                Menu::Edit,
                1,
                Scope::Both,
                keys(CMD, Key::A),
                "select everything in the field",
            ),
            // The application menu's on macOS, which is the system's own panel there; Help's
            // elsewhere.
            About => same(
                "About TRS-80",
                Menu::App,
                0,
                Scope::Both,
                None,
                "which build this is, whose, and where to report a problem",
            ),
            KeyboardReference => same(
                "Keyboard Reference",
                Menu::Help,
                0,
                Scope::Both,
                keys(CMD, Key::Slash),
                "the keys and what they do, on Settings' Input tab",
            ),
            CopyDiagnostics => same(
                "Copy Diagnostics",
                Menu::Help,
                1,
                Scope::Both,
                None,
                "the build, this computer, the machine and its state, to paste into a report",
            ),
            ReportProblem => same(
                "Report a Problem",
                Menu::Help,
                1,
                Scope::Both,
                None,
                "the project's issues page, in the browser",
            ),
            Licences => same(
                "Licences",
                Menu::Help,
                2,
                Scope::Both,
                None,
                "the project's licence, and what it carries that is not its own",
            ),
            FullScreen => spec(
                "Enter Full Screen",
                Menu::View,
                1,
                Scope::Main,
                keys(CTRL_CMD, Key::F),
                keys(CTRL_SHIFT, Key::F),
                "enter or leave full screen",
            ),
            // ⌃⌘S as the system's own Show Sidebar; Ctrl+Shift+I elsewhere, which is free.
            ToggleSidebar => spec(
                "Show Sidebar",
                Menu::View,
                0,
                Scope::Main,
                keys(CTRL_CMD, Key::S),
                keys(CTRL_SHIFT, Key::I),
                "show or hide the inspector beside the screen",
            ),
            Assembler => same(
                "Assembler",
                Menu::Window,
                0,
                Scope::Main,
                f(Key::F12),
                "show or hide the assembler",
            ),
            AssemblerChat => same(
                "Assembler Chat",
                Menu::Window,
                0,
                Scope::Main,
                keys(Modifiers::SHIFT, Key::F12),
                "the assembler's Chat tab",
            ),
        }
    }

    /// Whether the command asks something before it acts: a file panel, a window, a question.
    /// Its title ends in "…" exactly then, which a test holds it to.
    #[cfg(test)]
    fn asks(self) -> bool {
        matches!(
            self,
            Command::Open | Command::SaveSourceAs | Command::SaveScreenshot | Command::Settings
        )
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
    /// A key that types a character is named by it, "Cmd+," rather than egui's "Cmd+Comma"; one
    /// whose symbol is not plain ASCII, such as an arrow, keeps its name, which every font has.
    pub(crate) fn key_text(self, mac: bool) -> Option<String> {
        self.keys(mac).map(|k| {
            let names = ModifierNames::NAMES;
            let symbol = k.logical_key.symbol_or_name();
            let key = match symbol.is_ascii() {
                true => symbol,
                false => k.logical_key.name(),
            };
            let held = names.format(&k.modifiers, mac);
            match held.is_empty() {
                true => key.to_owned(),
                false => format!("{held}{}{key}", names.concat),
            }
        })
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

    /// The commands the Input tab's key reference lists: every one with a key, function keys
    /// included, in the table's order.
    pub(crate) fn reference() -> impl Iterator<Item = Command> {
        Command::ALL.into_iter().filter(|c| c.keys(MAC).is_some())
    }

    /// Its keys as the Input tab's reference gives them: both systems', said once where they are
    /// the same ("F5"), and its second key after a dot ("Cmd+1 / Ctrl+1 · F8").
    pub(crate) fn reference_keys(self) -> Option<String> {
        let (mac, other) = (self.key_text(true)?, self.key_text(false)?);
        let mut keys = match mac == other {
            true => mac,
            false => self.both_key_texts()?,
        };
        if let Some(alt) = self.spec().alt {
            keys.push_str(" · ");
            keys.push_str(alt.logical_key.name());
        }
        Some(keys)
    }

    /// What the command is called now: Pause or Resume, Enter or Exit Full Screen, and Copy
    /// Screen Text while the machine has the keyboard.
    pub(crate) fn title(self, facts: &Facts) -> &'static str {
        match self {
            Command::PauseResume if facts.bar.paused => "Resume",
            Command::FullScreen if facts.bar.fullscreen => "Exit Full Screen",
            Command::Copy if !facts.typing => "Copy Screen Text",
            Command::ToggleSidebar if facts.bar.sidebar_open => "Hide Sidebar",
            other => other.spec().title,
        }
    }

    /// Whether the command can act now, and if not, why not, in the words its button's tip
    /// gives.
    pub(crate) fn enabled(self, facts: &Facts) -> Result<(), &'static str> {
        let bar = &facts.bar;
        let ready = &facts.source;
        let need = |ok: bool, why: &'static str| if ok { Ok(()) } else { Err(why) };
        match self {
            Command::SaveState => need(bar.slot_named, crate::text::NAME_A_SLOT),
            Command::LoadState if !bar.slot_named => Err(crate::text::NAME_A_SLOT),
            Command::LoadState => need(
                bar.slot_exists,
                "nothing saved in that slot yet: Save State first",
            ),
            Command::WriteDisksBack => need(
                bar.disks_dirty,
                "nothing to write: every mounted disk matches its file",
            ),
            Command::NewSource => need(ready.new, "this is a new source already"),
            // The assembler's own commands act on its window, so only while it is in front.
            Command::SaveSource
            | Command::SaveSourceAs
            | Command::Compile
            | Command::CompileAndRun
            | Command::Load
                if facts.front != Front::Assembler =>
            {
                Err("the assembler is not in front")
            }
            Command::SaveSource => need(ready.save, "no changes to save"),
            Command::SaveSourceAs => need(ready.build, "nothing to save yet"),
            Command::Compile | Command::CompileAndRun | Command::Load => {
                need(ready.build, "nothing to assemble yet")
            }
            Command::CloseWindow => need(
                facts.front != Front::Main,
                "the main window closes with Quit",
            ),
            Command::Undo | Command::Redo | Command::Cut | Command::SelectAll => {
                need(facts.typing, "no text field has the keyboard")
            }
            _ => Ok(()),
        }
    }

    /// Whether the command is ticked, for one that can be: the speed it is running at, and the
    /// windows that are open.
    pub(crate) fn checked(self, facts: &Facts) -> Option<bool> {
        let at = |speed: Speed| Some(facts.speed == speed);
        match self {
            Command::QuarterSpeed => at(Speed::Ratio(0.25)),
            Command::AuthenticSpeed => at(Speed::AUTHENTIC),
            Command::FourTimes => at(Speed::Ratio(4.0)),
            Command::Unthrottled => at(Speed::Unthrottled),
            Command::MediaLibrary => Some(facts.pane == Some(Pane::Media)),
            Command::Debugger => Some(facts.pane == Some(Pane::Debugger)),
            Command::StoragePane => Some(facts.pane == Some(Pane::Storage)),
            Command::ProgramPane => Some(facts.pane == Some(Pane::Program)),
            Command::Assembler => Some(facts.bar.editor_open),
            _ => None,
        }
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

/// What the commands read to decide whether they can act and what they are called: the
/// toolbar's facts, the speed, and what the assembler has to work on.
#[derive(Clone, Copy, Default)]
pub(crate) struct Facts {
    pub(crate) bar: Bar,
    pub(crate) speed: Speed,
    pub(crate) source: crate::editor::Ready,
    /// Whether a text field has the keyboard in the window in front.
    pub(crate) typing: bool,
    /// The window in front, which the menus act for.
    pub(crate) front: Front,
    /// The sidebar's pane in view, or none while it is hidden.
    pub(crate) pane: Option<Pane>,
}

/// The window in front: the menus serve every window, and some commands act for this one.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Front {
    #[default]
    Main,
    Assembler,
    Settings,
}

impl Front {
    /// Which window is in front: the assembler or Settings in a window of its own, or else the
    /// main window, which also holds them where there is no second window.
    pub(crate) fn of(ctx: &egui::Context) -> Front {
        [Front::Assembler, Front::Settings]
            .into_iter()
            .find(|f| ctx.input_for(f.viewport(), |i| i.viewport().focused) == Some(true))
            .unwrap_or(Front::Main)
    }

    /// Its egui viewport.
    pub(crate) fn viewport(self) -> egui::ViewportId {
        match self {
            Front::Main => egui::ViewportId::ROOT,
            Front::Assembler => crate::editor::viewport_id(),
            Front::Settings => crate::settings::window::viewport_id(),
        }
    }
}

impl From<Action> for Command {
    fn from(action: Action) -> Command {
        match action {
            Action::PauseResume => Command::PauseResume,
            Action::Reset => Command::Reset,
            Action::Power => Command::PowerCycle,
            Action::SaveSlot => Command::SaveState,
            Action::LoadSlot => Command::LoadState,
            Action::WriteDisks => Command::WriteDisksBack,
            Action::Screenshot => Command::SaveScreenshot,
            Action::Settings => Command::Settings,
            Action::Editor => Command::Assembler,
            Action::Fullscreen => Command::FullScreen,
            Action::Sidebar => Command::ToggleSidebar,
        }
    }
}

impl From<DebugAction> for Command {
    /// Resume and Pause are the two halves of one command.
    fn from(action: DebugAction) -> Command {
        match action {
            DebugAction::Step => Command::Step,
            DebugAction::Over => Command::StepOver,
            DebugAction::Resume | DebugAction::Pause => Command::PauseResume,
            DebugAction::AtPc => Command::ShowPc,
        }
    }
}

impl From<EditorCommand> for Command {
    fn from(command: EditorCommand) -> Command {
        match command {
            EditorCommand::New => Command::NewSource,
            EditorCommand::Open => Command::Open,
            EditorCommand::Save => Command::SaveSource,
            EditorCommand::SaveAs => Command::SaveSourceAs,
            EditorCommand::Compile => Command::Compile,
            EditorCommand::Load => Command::Load,
            EditorCommand::Run => Command::CompileAndRun,
            EditorCommand::Close => Command::CloseWindow,
        }
    }
}

impl App {
    /// What the commands read now: the toolbar's facts, the speed and the assembler's.
    pub(crate) fn facts(&self, view: &MachineView, ctx: &egui::Context) -> Facts {
        Facts {
            bar: self.bar(view, ctx),
            speed: view.speed,
            source: self.editor_ready(),
            typing: self.typing(ctx),
            front: Front::of(ctx),
            pane: self.pane_in_view(),
        }
    }

    /// Carry out `command`, from a key, a button or a menu. A key whose command cannot act says
    /// why, as F6, F7 and the write-back key always did; a button for one is greyed and never
    /// gets here.
    pub(crate) fn run(&mut self, command: Command, view: &MachineView, ctx: &egui::Context) {
        let slot = self.program.slot_name.trim().to_owned();
        match command {
            Command::NewSource => self.editor_command(EditorCommand::New),
            Command::Open if Front::of(ctx) == Front::Assembler => {
                self.editor_command(EditorCommand::Open)
            }
            Command::Open => self.open_any(),
            Command::SaveSource => self.editor_command(EditorCommand::Save),
            Command::SaveSourceAs => self.editor_command(EditorCommand::SaveAs),
            Command::CloseWindow => self.close_window(Front::of(ctx)),
            Command::Compile => self.editor_command(EditorCommand::Compile),
            Command::CompileAndRun => self.editor_command(EditorCommand::Run),
            Command::Load => self.editor_command(EditorCommand::Load),
            Command::SaveState | Command::LoadState if slot.is_empty() => {
                self.fail(crate::text::NAME_A_SLOT)
            }
            Command::SaveState => self.save_slot(&slot),
            Command::LoadState => self.load_slot_undoably(&slot),
            // The button is off with nothing to write. The key says so, rather than saying
            // "disks written back" about none.
            Command::WriteDisksBack if !view.disk.drives.iter().flatten().any(|d| d.dirty) => {
                self.say("no disk has changes to write back")
            }
            Command::WriteDisksBack => self.flush_disks_now(),
            Command::SaveScreenshot => self.save_screenshot(),
            Command::PauseResume => match view.paused {
                true => self.session.resume(),
                false => self.session.pause(),
            },
            // Said, as F5 always was: the two buttons changed the machine without a word.
            Command::Reset => {
                self.session.reset(false);
                self.say("RESET button (warm start)");
            }
            Command::PowerCycle => {
                self.keep_undo("power cycle");
                self.session.reset(true);
                self.say("power cycled: memory cleared");
            }
            Command::QuarterSpeed => {
                self.speed_to(Speed::Ratio(0.25), speed_said(Speed::Ratio(0.25)))
            }
            Command::AuthenticSpeed => {
                self.speed_to(Speed::AUTHENTIC, speed_said(Speed::AUTHENTIC))
            }
            Command::FourTimes => self.speed_to(Speed::Ratio(4.0), speed_said(Speed::Ratio(4.0))),
            Command::Unthrottled => {
                self.speed_to(Speed::Unthrottled, speed_said(Speed::Unthrottled))
            }
            Command::Settings => match self.show_settings {
                true => {
                    self.close_settings();
                }
                false => self.open_settings(),
            },
            Command::Step => DebugAction::Step.act(&self.session),
            Command::StepOver => DebugAction::Over.act(&self.session),
            // The debugger's listing, moved to where the processor is.
            Command::ShowPc => {
                self.debugger.disasm_at = view.pc;
                self.debugger.disasm_text = format!("{:04X}", view.pc);
            }
            Command::MediaLibrary => self.toggle_pane(ctx, Pane::Media),
            Command::Debugger => self.toggle_pane(ctx, Pane::Debugger),
            Command::FullScreen => {
                let full = crate::is_fullscreen(ctx);
                // Settings closes first: macOS gives a full-screen window a Space of its own,
                // and Settings was left on the other one, out of reach. The Display tab's
                // button did this; the menu, the key and the toolbar do it now.
                // Not while it asks about a key typed in its Chat tab: that is answered first.
                if !full && self.show_settings && !self.close_settings() {
                    return;
                }
                crate::set_fullscreen(ctx, !full);
            }
            Command::Assembler => self.show_editor = !self.show_editor,
            // Straight to the chat, which was the assembler's sixth tab and found only by
            // looking.
            Command::AssemblerChat => {
                self.show_editor = true;
                self.editor.pane = crate::editor::Pane::Chat;
                self.editor.panel_open = true;
            }
            Command::Undo
            | Command::Redo
            | Command::Cut
            | Command::Copy
            | Command::Paste
            | Command::SelectAll => self.edit(command, ctx),
            Command::ToggleSidebar => self.set_sidebar(ctx, !self.window.sidebar),
            Command::StoragePane => self.toggle_pane(ctx, Pane::Storage),
            Command::ProgramPane => self.toggle_pane(ctx, Pane::Program),
            Command::About => self.show_about = true,
            Command::KeyboardReference => {
                self.tab = crate::settings::window::Tab::Input;
                self.show_settings = true;
            }
            Command::CopyDiagnostics => self.copy_diagnostics(ctx),
            Command::ReportProblem => ctx.open_url(egui::OpenUrl::new_tab(crate::about::REPORT_AT)),
            Command::Licences => self.show_licences = true,
        }
    }

    /// Close the window in front: the assembler, or Settings. The main window closes with Quit.
    pub(crate) fn close_window(&mut self, front: Front) {
        match front {
            Front::Assembler => self.editor_command(EditorCommand::Close),
            Front::Settings => {
                self.close_settings();
            }
            Front::Main => {}
        }
    }

    /// Run the commands whose keys were pressed in `here`, consuming the keys so nothing after
    /// this sees them.
    pub(crate) fn run_keys(&mut self, ctx: &egui::Context, view: &MachineView, here: Scope) {
        for command in Command::ALL {
            // The edits' keys are every text field's, and egui's to turn into edits.
            if !command.spec().scope.includes(here) || command.spec().menu == Menu::Edit {
                continue;
            }
            for keys in command.all_keys(MAC) {
                // The macOS menu bar takes its keys before the window sees them; one also run
                // here would run twice.
                #[cfg(target_os = "macos")]
                if self.menubar.as_ref().is_some_and(|bar| bar.holds(keys)) {
                    continue;
                }
                if ctx.input_mut(|i| i.consume_shortcut(&keys)) {
                    self.run(command, view, ctx);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every command is in `ALL` once, so a key, a menu item or a test walking the table misses
    /// none.
    #[test]
    fn every_command_is_listed_once() {
        for (i, a) in Command::ALL.iter().enumerate() {
            assert!(!Command::ALL[i + 1..].contains(a), "{a:?} twice");
        }
        let from_buttons: Vec<Command> = [
            Action::PauseResume,
            Action::Reset,
            Action::Power,
            Action::SaveSlot,
            Action::LoadSlot,
            Action::WriteDisks,
            Action::Screenshot,
            Action::Settings,
            Action::Editor,
            Action::Fullscreen,
            Action::Sidebar,
        ]
        .into_iter()
        .map(Command::from)
        .chain(DebugAction::ALL.into_iter().map(Command::from))
        .collect();
        for c in from_buttons {
            assert!(
                Command::ALL.contains(&c),
                "{c:?} is a button's but not listed"
            );
        }
    }

    /// Titles are in Title Case, as every menu on a Mac is: each word capitalised but the short
    /// joining words inside a title.
    #[test]
    fn titles_are_in_title_case() {
        const SMALL: [&str; 9] = ["a", "an", "and", "at", "for", "in", "of", "or", "to"];
        let titles = Command::ALL.iter().flat_map(|c| {
            let paused = Facts {
                bar: Bar {
                    paused: true,
                    fullscreen: true,
                    ..Bar::default()
                },
                ..Facts::default()
            };
            [c.title(&Facts::default()), c.title(&paused)]
        });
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
                c.asks(),
                "{c:?}: {:?} asks={}",
                spec.title,
                c.asks()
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
                        // The edits are never run from keys, so their order does not matter.
                        let edits = a.spec().menu == Menu::Edit || b.spec().menu == Menu::Edit;
                        let contains = shared
                            && !edits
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
                    let edit = c.spec().menu == Menu::Edit;
                    assert!(
                        edit || !(held && editing.contains(&k.logical_key)),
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
        assert_eq!(Command::Settings.key_text(true).unwrap(), "Cmd+,");
        assert_eq!(Command::Settings.key_text(false).unwrap(), "Ctrl+,");
        assert_eq!(Command::AssemblerChat.key_text(false).unwrap(), "Shift+F12");
        assert!(
            tip(Command::Reset, "warm start").starts_with("warm"),
            "F5 is in its tip already"
        );
        let keys = Command::PauseResume.key_text(MAC).unwrap();
        assert_eq!(
            tip(Command::PauseResume, "pause"),
            format!("{keys} — pause")
        );
        assert_eq!(
            tip(Command::from(DebugAction::Resume), "run on"),
            format!("{keys} — run on")
        );
    }

    /// The commands that read two ways say which way they will act, and the ticks follow the
    /// speed and the open windows.
    #[test]
    fn titles_and_ticks_follow_the_facts() {
        let mut facts = Facts::default();
        assert_eq!(Command::PauseResume.title(&facts), "Pause");
        assert_eq!(Command::FullScreen.title(&facts), "Enter Full Screen");
        facts.bar.paused = true;
        facts.bar.fullscreen = true;
        facts.speed = Speed::Unthrottled;
        assert_eq!(Command::PauseResume.title(&facts), "Resume");
        assert_eq!(Command::FullScreen.title(&facts), "Exit Full Screen");
        assert_eq!(Command::ToggleSidebar.title(&facts), "Show Sidebar");
        facts.bar.sidebar_open = true;
        assert_eq!(Command::ToggleSidebar.title(&facts), "Hide Sidebar");
        assert_eq!(Command::StoragePane.checked(&facts), Some(false));
        facts.pane = Some(Pane::Storage);
        assert_eq!(Command::StoragePane.checked(&facts), Some(true));
        assert_eq!(Command::ProgramPane.checked(&facts), Some(false));
        assert_eq!(Command::Unthrottled.checked(&facts), Some(true));
        assert_eq!(Command::AuthenticSpeed.checked(&facts), Some(false));
        assert_eq!(Command::Debugger.checked(&facts), Some(false));
        facts.pane = Some(Pane::Debugger);
        assert_eq!(Command::Debugger.checked(&facts), Some(true));
        assert_eq!(Command::Reset.checked(&facts), None);
    }

    /// A command that cannot act says why in its button's words.
    #[test]
    fn a_command_that_cannot_act_says_why() {
        let facts = Facts::default();
        assert_eq!(
            Command::SaveState.enabled(&facts),
            Err(crate::text::NAME_A_SLOT)
        );
        assert!(Command::WriteDisksBack
            .enabled(&facts)
            .unwrap_err()
            .contains("nothing to write"));
        let assembler = Facts {
            front: Front::Assembler,
            ..facts
        };
        assert_eq!(
            Command::Compile.enabled(&assembler),
            Err("nothing to assemble yet")
        );
        assert_eq!(Command::Reset.enabled(&facts), Ok(()));
        let mut ready = facts;
        ready.bar.slot_named = true;
        assert!(Command::LoadState
            .enabled(&ready)
            .unwrap_err()
            .contains("nothing saved"));
        ready.bar.slot_exists = true;
        assert_eq!(Command::LoadState.enabled(&ready), Ok(()));
    }

    /// Save Source, Save Source As… and the Build menu act on the assembler's window, so they
    /// wait for it to be in front, and then ask what they always asked. Close Window closes the
    /// assembler or Settings, and is greyed for the main window, which closes with Quit.
    #[test]
    fn the_assembler_commands_wait_for_it_in_front() {
        let mut facts = Facts {
            source: crate::editor::Ready {
                new: true,
                save: true,
                build: true,
            },
            ..Facts::default()
        };
        let assembler = [
            Command::SaveSource,
            Command::SaveSourceAs,
            Command::Compile,
            Command::CompileAndRun,
            Command::Load,
        ];
        for c in assembler {
            assert_eq!(
                c.enabled(&facts),
                Err("the assembler is not in front"),
                "{c:?}"
            );
        }
        assert!(Command::CloseWindow.enabled(&facts).is_err());
        assert_eq!(
            Command::NewSource.enabled(&facts),
            Ok(()),
            "New Source works anywhere"
        );
        facts.front = Front::Assembler;
        for c in assembler {
            assert_eq!(c.enabled(&facts), Ok(()), "{c:?}");
        }
        assert_eq!(Command::CloseWindow.enabled(&facts), Ok(()));
        facts.source.save = false;
        assert_eq!(
            Command::SaveSource.enabled(&facts),
            Err("no changes to save")
        );
        facts.front = Front::Settings;
        assert_eq!(Command::CloseWindow.enabled(&facts), Ok(()));
    }

    /// Close Window closes whichever of the assembler and Settings is in front, and leaves the
    /// other open; in front of the main window it does nothing.
    #[test]
    fn close_window_closes_the_window_in_front() {
        let mut app = crate::testkit::app(
            trs80_core::MachineConfig::base_16k(),
            trs80_host::Speed::Paused,
        );
        app.show_editor = true;
        app.show_settings = true;
        app.close_window(Front::Main);
        assert!(app.show_editor && app.show_settings);
        app.close_window(Front::Settings);
        assert!(app.show_editor && !app.show_settings);
        app.close_window(Front::Assembler);
        assert!(!app.show_editor);
        app.session.shutdown();
    }

    /// There is one Open…, the assembler's button included, and its key works in both windows.
    #[test]
    fn there_is_one_open_for_every_window() {
        assert_eq!(Command::from(EditorCommand::Open), Command::Open);
        let open = Command::Open.spec().scope;
        assert!(open.includes(Scope::Main) && open.includes(Scope::Assembler));
        let o = Command::ALL
            .iter()
            .filter(|c| c.keys(true) == Command::Open.keys(true))
            .count();
        assert_eq!(o, 1, "only Open… holds Cmd+O");
    }
}
