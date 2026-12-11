//! The macOS menu bar: the menus [`crate::menus`] builds from the command table, put in the
//! system's own bar with muda.
//!
//! It replaces the bar winit puts up, which held only an About with a blank icon and a Quit that
//! ended the process without a word to the window. Here:
//! - The process is named TRS-80, which the bar shows in bold where a bundle would give its name.
//! - The application menu holds About TRS-80, Settings…, the system's Services, Hide, Hide Others
//!   and Show All, and Quit TRS-80. Quit is the window's own item: it asks the window to close, so
//!   unsaved source and the disks are dealt with as closing the window does.
//! - The Window menu holds Minimize, Zoom and Bring All to Front around the Assembler's items, and
//!   is the menu macOS lists the open windows in.
//! - AppKit adds nothing of its own. View's Enter Full Screen is AppKit's own item, with its
//!   `toggleFullScreen:` action: AppKit adds one to the View menu when none is there, and the
//!   table's own beside it was a second on the same keys. AppKit names it Enter or Exit Full
//!   Screen and sends it to the window in front, as every Mac application's does. Window tabbing
//!   is off, so there is no Show Tab Bar either.
//!
//! **Keeping it in step.** Each frame every item's title, whether it can act and its tick are set
//! from the [`Facts`], but only where they differ from what the item already shows. muda ticks a
//! check item by itself when it is clicked, so this also undoes a click on an item that is
//! already ticked.
//!
//! **Keys.** An item with a shortcut takes its key before the window sees it: AppKit gives a
//! menu's keys to the menu. So the window's own keys skip every key the bar holds
//! ([`App::run_keys`]), and nothing runs twice. Two commands for different windows share ⌘O; the
//! first in the menus, Open…, holds it, and a choice acts for the window in front.
//!
//! What was chosen is queued and run on the next frame, which the choice asks for.

use crate::commands::{Command, Facts, Menu, Scope};
use crate::menus::{self, Entry, MenuModel};
use crate::App;
use egui::{Key, KeyboardShortcut};
use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{
    AboutMetadata, CheckMenuItem, IsMenuItem, MenuEvent, MenuId, MenuItem, PredefinedMenuItem,
    Submenu,
};
use std::sync::{Arc, Mutex};
use trs80_host::MachineView;

/// The process named TRS-80, for the bar's bold title. Without a bundle it is the binary's name.
pub(crate) fn name_process() {
    let name = objc2_foundation::NSString::from_str("TRS-80");
    objc2_foundation::NSProcessInfo::processInfo().setProcessName(&name);
}

/// Keep AppKit from adding the window-tab items, Show Tab Bar and Show All Tabs, beside the
/// menus' own.
fn quiet_appkit() {
    if let Some(mtm) = objc2::MainThreadMarker::new() {
        objc2_app_kit::NSWindow::setAllowsAutomaticWindowTabbing(false, mtm);
    }
}

/// What muda calls a key, for the keys the command table uses.
fn code(key: Key) -> Option<Code> {
    Some(match key {
        Key::A => Code::KeyA,
        Key::B => Code::KeyB,
        Key::C => Code::KeyC,
        Key::D => Code::KeyD,
        Key::E => Code::KeyE,
        Key::F => Code::KeyF,
        Key::G => Code::KeyG,
        Key::H => Code::KeyH,
        Key::I => Code::KeyI,
        Key::J => Code::KeyJ,
        Key::K => Code::KeyK,
        Key::L => Code::KeyL,
        Key::M => Code::KeyM,
        Key::N => Code::KeyN,
        Key::O => Code::KeyO,
        Key::P => Code::KeyP,
        Key::Q => Code::KeyQ,
        Key::R => Code::KeyR,
        Key::S => Code::KeyS,
        Key::T => Code::KeyT,
        Key::U => Code::KeyU,
        Key::V => Code::KeyV,
        Key::W => Code::KeyW,
        Key::X => Code::KeyX,
        Key::Y => Code::KeyY,
        Key::Z => Code::KeyZ,
        Key::Comma => Code::Comma,
        Key::F1 => Code::F1,
        Key::F2 => Code::F2,
        Key::F3 => Code::F3,
        Key::F4 => Code::F4,
        Key::F5 => Code::F5,
        Key::F6 => Code::F6,
        Key::F7 => Code::F7,
        Key::F8 => Code::F8,
        Key::F9 => Code::F9,
        Key::F10 => Code::F10,
        Key::F12 => Code::F12,
        _ => return None,
    })
}

/// A command's keys as muda writes a shortcut.
fn accelerator(keys: KeyboardShortcut) -> Option<Accelerator> {
    let m = keys.modifiers;
    let mut held = Modifiers::empty();
    held.set(Modifiers::SUPER, m.mac_cmd || m.command);
    held.set(Modifiers::CONTROL, m.ctrl);
    held.set(Modifiers::ALT, m.alt);
    held.set(Modifiers::SHIFT, m.shift);
    let held = (!held.is_empty()).then_some(held);
    Some(Accelerator::new(held, code(keys.logical_key)?))
}

/// Which item holds which key: in menu order, the first item with a key takes it, and a later
/// one with the same key shows none. The window skips every key here.
fn menu_keys(menus: &[MenuModel]) -> Vec<(Command, KeyboardShortcut)> {
    fn walk(entries: &[Entry], held: &mut Vec<(Command, KeyboardShortcut)>) {
        for entry in entries {
            match entry {
                Entry::Item(item) => {
                    if let Some(keys) = item.command.keys(true) {
                        if !held.iter().any(|&(_, k)| k == keys) {
                            held.push((item.command, keys));
                        }
                    }
                }
                Entry::Submenu(_, items) => walk(items, held),
                Entry::Separator => {}
            }
        }
    }
    let mut held = Vec::new();
    for menu in menus {
        walk(&menu.entries, &mut held);
    }
    held
}

/// What a choice does for the window in front: the menus serve every window, and a command for
/// another window that shares its keys with the front window's gives way to it. Open… with the
/// Assembler in front is the Assembler's Open Source…, as ⌘O was there before there were menus.
fn for_front(command: Command, front: Scope) -> Command {
    if command.spec().scope.includes(front) {
        return command;
    }
    let keys = command.keys(true);
    Command::ALL
        .into_iter()
        .find(|c| keys.is_some() && c.keys(true) == keys && c.spec().scope.includes(front))
        .unwrap_or(command)
}

/// One item the bar keeps in step: plain, or one that can be ticked.
enum Handle {
    Plain(MenuItem),
    Check(CheckMenuItem),
}

/// What was chosen from the bar.
enum Chosen {
    Run(Command),
    Quit,
}

/// The bar's items, which keys it holds, and what was chosen since the last frame.
pub(crate) struct MenuBar {
    /// The application menu, titled again on the first frame: eframe titles it with the
    /// window's title once the creator has run, before that frame's update.
    app: Option<Submenu>,
    titled: std::cell::Cell<bool>,
    items: Vec<(Command, Handle)>,
    ids: Vec<(MenuId, Command)>,
    quit: MenuId,
    keys: Vec<KeyboardShortcut>,
    chosen: Arc<Mutex<Vec<MenuId>>>,
}

impl MenuBar {
    /// The bar put up in place of winit's, which is in place by the time the window's creator
    /// runs. `ctx` is asked to repaint when an item is chosen, so a window that is not drawing
    /// still answers.
    pub(crate) fn install(ctx: &egui::Context) -> Option<MenuBar> {
        name_process();
        quiet_appkit();
        let model = menus::model(&Facts::default(), true);
        let keys = menu_keys(&model);
        let mut bar = MenuBar {
            app: None,
            titled: std::cell::Cell::new(false),
            items: Vec::new(),
            ids: Vec::new(),
            quit: MenuId::new("quit"),
            keys: keys.iter().map(|&(_, k)| k).collect(),
            chosen: Arc::new(Mutex::new(Vec::new())),
        };
        let menu = muda::Menu::new();
        for m in &model {
            let submenu = Submenu::new(if m.menu == Menu::App { "" } else { m.title }, true);
            match m.menu {
                Menu::App => bar.fill_app(&submenu, &m.entries, &keys)?,
                Menu::Window => {
                    let items: [&dyn IsMenuItem; 3] = [
                        &PredefinedMenuItem::minimize(None),
                        &PredefinedMenuItem::maximize(Some("Zoom")),
                        &PredefinedMenuItem::separator(),
                    ];
                    for item in items {
                        submenu.append(item).ok()?;
                    }
                    bar.fill(&submenu, &m.entries, &keys)?;
                    submenu.append(&PredefinedMenuItem::separator()).ok()?;
                    submenu
                        .append(&PredefinedMenuItem::bring_all_to_front(None))
                        .ok()?;
                    submenu.set_as_windows_menu_for_nsapp();
                }
                _ => bar.fill(&submenu, &m.entries, &keys)?,
            }
            menu.append(&submenu).ok()?;
            if m.menu == Menu::App {
                bar.app = Some(submenu);
            }
        }
        menu.init_for_nsapp();
        let chosen = Arc::clone(&bar.chosen);
        let ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if let Ok(mut queue) = chosen.lock() {
                queue.push(event.id);
            }
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }));
        // The application's bar until the process ends.
        std::mem::forget(menu);
        Some(bar)
    }

    /// The application menu: About, the model's own items (Settings…), the system's items, and
    /// Quit.
    fn fill_app(
        &mut self,
        submenu: &Submenu,
        entries: &[Entry],
        keys: &[(Command, KeyboardShortcut)],
    ) -> Option<()> {
        let about = AboutMetadata {
            name: Some("TRS-80 Model I".into()),
            version: Some(trs80_host::diag::version()),
            ..Default::default()
        };
        submenu
            .append(&PredefinedMenuItem::about(
                Some("About TRS-80"),
                Some(about),
            ))
            .ok()?;
        submenu.append(&PredefinedMenuItem::separator()).ok()?;
        self.fill(submenu, entries, keys)?;
        let system: [&dyn IsMenuItem; 6] = [
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::services(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::hide(Some("Hide TRS-80")),
            &PredefinedMenuItem::hide_others(None),
            &PredefinedMenuItem::show_all(None),
        ];
        for item in system {
            submenu.append(item).ok()?;
        }
        let quit = MenuItem::with_id(
            self.quit.clone(),
            "Quit TRS-80",
            true,
            Some(Accelerator::new(Some(Modifiers::SUPER), Code::KeyQ)),
        );
        submenu.append(&PredefinedMenuItem::separator()).ok()?;
        submenu.append(&quit).ok()
    }

    /// A menu's entries as muda items, each with its key if it holds one.
    fn fill(
        &mut self,
        submenu: &Submenu,
        entries: &[Entry],
        keys: &[(Command, KeyboardShortcut)],
    ) -> Option<()> {
        for entry in entries {
            match entry {
                Entry::Separator => submenu.append(&PredefinedMenuItem::separator()).ok()?,
                Entry::Submenu(title, items) => {
                    let inner = Submenu::new(*title, true);
                    self.fill(&inner, items, keys)?;
                    submenu.append(&inner).ok()?;
                }
                Entry::Item(item) if item.command == Command::FullScreen => {
                    let full = PredefinedMenuItem::fullscreen(Some(item.title));
                    submenu.append(&full).ok()?;
                }
                Entry::Item(item) => {
                    let command = item.command;
                    let id = MenuId::new(format!("{command:?}"));
                    let held = keys
                        .iter()
                        .find(|&&(c, _)| c == command)
                        .and_then(|&(_, k)| accelerator(k));
                    let enabled = item.enabled.is_ok();
                    let handle = match item.checked {
                        Some(on) => {
                            let check =
                                CheckMenuItem::with_id(id.clone(), item.title, enabled, on, held);
                            submenu.append(&check).ok()?;
                            Handle::Check(check)
                        }
                        None => {
                            let plain = MenuItem::with_id(id.clone(), item.title, enabled, held);
                            submenu.append(&plain).ok()?;
                            Handle::Plain(plain)
                        }
                    };
                    self.items.push((command, handle));
                    self.ids.push((id, command));
                }
            }
        }
        Some(())
    }

    /// Whether the bar holds `keys`, so the window must leave them alone.
    pub(crate) fn holds(&self, keys: KeyboardShortcut) -> bool {
        self.keys.contains(&keys)
    }

    /// Every item's title, whether it can act and its tick, set from `facts` where they differ
    /// from what the item shows.
    pub(crate) fn sync(&self, facts: &Facts) {
        if let (false, Some(app)) = (self.titled.replace(true), &self.app) {
            app.set_text("TRS-80");
        }
        for (command, handle) in &self.items {
            let title = command.title(facts);
            let enabled = command.enabled(facts).is_ok();
            match handle {
                Handle::Plain(item) => {
                    if item.text() != title {
                        item.set_text(title);
                    }
                    if item.is_enabled() != enabled {
                        item.set_enabled(enabled);
                    }
                }
                Handle::Check(item) => {
                    if item.text() != title {
                        item.set_text(title);
                    }
                    if item.is_enabled() != enabled {
                        item.set_enabled(enabled);
                    }
                    let on = command.checked(facts).unwrap_or(false);
                    if item.is_checked() != on {
                        item.set_checked(on);
                    }
                }
            }
        }
    }

    /// What was chosen since the last frame, in order.
    fn take(&self) -> Vec<Chosen> {
        let ids = match self.chosen.lock() {
            Ok(mut queue) => std::mem::take(&mut *queue),
            Err(_) => return Vec::new(),
        };
        ids.into_iter()
            .filter_map(|id| match id == self.quit {
                true => Some(Chosen::Quit),
                false => self
                    .ids
                    .iter()
                    .find(|(i, _)| *i == id)
                    .map(|&(_, c)| Chosen::Run(c)),
            })
            .collect()
    }
}

impl App {
    /// Run what was chosen from the bar since the last frame, each for the window in front. Quit
    /// asks the window to close, so the questions closing it asks are asked.
    pub(crate) fn run_menu_choices(&mut self, ctx: &egui::Context, view: &MachineView) {
        let Some(bar) = &self.menubar else { return };
        let chosen = bar.take();
        if chosen.is_empty() {
            return;
        }
        let editor = crate::editor::viewport_id();
        let front = match ctx.input_for(editor, |i| i.viewport().focused) {
            Some(true) => Scope::Assembler,
            _ => Scope::Main,
        };
        for choice in chosen {
            match choice {
                Chosen::Run(command) => self.run(for_front(command, front), view, ctx),
                Chosen::Quit => {
                    ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every key a command holds, its shortcut and its second key, has a muda name, so no item
    /// is shown without the shortcut it has.
    #[test]
    fn every_key_in_the_table_has_a_muda_name() {
        for c in Command::ALL {
            for keys in c.all_keys(true) {
                assert!(accelerator(keys).is_some(), "{c:?}: {keys:?}");
            }
        }
    }

    /// The modifiers come across as macOS holds them.
    #[test]
    fn a_shortcut_keeps_its_modifiers() {
        let over = accelerator(Command::StepOver.keys(true).unwrap()).unwrap();
        assert_eq!(
            over,
            Accelerator::new(Some(Modifiers::SUPER | Modifiers::SHIFT), Code::KeyT)
        );
        let full = accelerator(Command::FullScreen.keys(true).unwrap()).unwrap();
        assert_eq!(
            full,
            Accelerator::new(Some(Modifiers::SUPER | Modifiers::CONTROL), Code::KeyF)
        );
        let reset = accelerator(Command::Reset.keys(true).unwrap()).unwrap();
        assert_eq!(reset, Accelerator::new(None, Code::F5));
    }

    /// No key is held by two items, Open… holds ⌘O ahead of Open Source…, and every key in the
    /// menus is held by one of them.
    #[test]
    fn the_first_item_with_a_key_holds_it() {
        let model = menus::model(&Facts::default(), true);
        let held = menu_keys(&model);
        for (i, (a, ka)) in held.iter().enumerate() {
            for (b, kb) in &held[i + 1..] {
                assert_ne!(ka, kb, "{a:?} and {b:?}");
            }
        }
        let open = Command::Open.keys(true).unwrap();
        assert!(held.contains(&(Command::Open, open)));
        assert!(!held.iter().any(|&(c, _)| c == Command::OpenSource));
        for c in Command::ALL {
            if let Some(k) = c.keys(true) {
                assert!(
                    held.iter().any(|&(_, h)| h == k),
                    "{c:?}'s key is held by none"
                );
            }
        }
    }

    /// A choice acts for the window in front: ⌘O is the Assembler's Open Source… there, and Open…
    /// elsewhere. A command no other window shares stays itself.
    #[test]
    fn a_choice_acts_for_the_window_in_front() {
        assert_eq!(
            for_front(Command::Open, Scope::Assembler),
            Command::OpenSource
        );
        assert_eq!(for_front(Command::OpenSource, Scope::Main), Command::Open);
        assert_eq!(for_front(Command::Open, Scope::Main), Command::Open);
        assert_eq!(for_front(Command::Reset, Scope::Assembler), Command::Reset);
        assert_eq!(for_front(Command::Compile, Scope::Main), Command::Compile);
        assert_eq!(
            for_front(Command::PauseResume, Scope::Assembler),
            Command::PauseResume
        );
    }
}
