//! The menus, built from the command table: which menus there are, in what order, what each
//! holds, and for every item its title now, its keys, whether it can act and whether it is
//! ticked.
//!
//! The model is a pure function of the table and the [`Facts`], so it is one thing on every
//! platform and a test can hold it still: `menus.snapshot` pins it as macOS shows it and as
//! Windows and Linux do. macOS puts the menus in its own menu bar. Windows and Linux have none, so
//! the window draws the same menus as a band above the toolbar ([`App::menu_band`]).

use crate::commands::{Command, Facts, Menu, MAC};
use crate::App;
use trs80_host::MachineView;

/// The order the commands sit in their menus: the table's own order is the one that keeps a key
/// before any key that contains it, which is not the order a person reads.
const ORDER: [Command; 42] = [
    Command::About,
    Command::Settings,
    Command::NewSource,
    Command::Open,
    Command::SaveSource,
    Command::SaveSourceAs,
    Command::CloseWindow,
    Command::SaveState,
    Command::LoadState,
    Command::WriteDisksBack,
    Command::SaveScreenshot,
    Command::Undo,
    Command::Redo,
    Command::Cut,
    Command::Copy,
    Command::Paste,
    Command::SelectAll,
    Command::PauseResume,
    Command::Reset,
    Command::PowerCycle,
    Command::QuarterSpeed,
    Command::AuthenticSpeed,
    Command::FourTimes,
    Command::Unthrottled,
    Command::Step,
    Command::StepOver,
    Command::ShowPc,
    Command::Compile,
    Command::CompileAndRun,
    Command::Load,
    Command::ToggleSidebar,
    Command::MediaLibrary,
    Command::StoragePane,
    Command::ProgramPane,
    Command::Debugger,
    Command::FullScreen,
    Command::Assembler,
    Command::AssemblerChat,
    Command::KeyboardReference,
    Command::CopyDiagnostics,
    Command::ReportProblem,
    Command::Licences,
];

/// The menus, left to right.
const MENUS: [(Menu, &str); 9] = [
    (Menu::App, "TRS-80"),
    (Menu::File, "File"),
    (Menu::Edit, "Edit"),
    (Menu::Machine, "Machine"),
    (Menu::Debug, "Debug"),
    (Menu::Build, "Build"),
    (Menu::View, "View"),
    (Menu::Window, "Window"),
    (Menu::Help, "Help"),
];

/// One item, as the facts make it now.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Item {
    pub(crate) command: Command,
    pub(crate) title: &'static str,
    /// Its keys in words, for the right-hand side of the item.
    pub(crate) keys: Option<String>,
    /// Whether it can act, and if not why not.
    pub(crate) enabled: Result<(), &'static str>,
    /// Whether it is ticked, for an item that can be.
    pub(crate) checked: Option<bool>,
}

/// What a menu holds, in order.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Entry {
    Item(Item),
    Separator,
    Submenu(&'static str, Vec<Entry>),
}

/// One menu: its title and what it holds.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MenuModel {
    pub(crate) menu: Menu,
    pub(crate) title: &'static str,
    pub(crate) entries: Vec<Entry>,
}

/// The submenu a command sits in within its menu, if it is in one.
fn submenu(command: Command) -> Option<&'static str> {
    match command {
        Command::QuarterSpeed
        | Command::AuthenticSpeed
        | Command::FourTimes
        | Command::Unthrottled => Some("Speed"),
        _ => None,
    }
}

/// The menu a command sits in on macOS when `mac`, or on Windows and Linux, which have no
/// application menu: there Settings… closes the File menu and About closes Help.
fn menu_of(command: Command, mac: bool) -> Menu {
    match command.spec().menu {
        Menu::App if !mac && command == Command::About => Menu::Help,
        Menu::App if !mac => Menu::File,
        menu => menu,
    }
}

/// The menus as `facts` make them, as macOS shows them when `mac` and as Windows and Linux do
/// otherwise.
pub(crate) fn model(facts: &Facts, mac: bool) -> Vec<MenuModel> {
    let item = |command: Command| {
        Entry::Item(Item {
            command,
            title: command.title(facts),
            keys: command.key_text(mac),
            enabled: command.enabled(facts),
            checked: command.checked(facts),
        })
    };
    let mut menus = Vec::new();
    for (menu, title) in MENUS {
        if menu == Menu::App && !mac {
            continue;
        }
        let mut commands: Vec<Command> = ORDER
            .into_iter()
            .filter(|&c| menu_of(c, mac) == menu)
            .collect();
        // The application menu's items close the menu that takes them in.
        commands.sort_by_key(|c| c.spec().menu != menu);
        let mut entries = Vec::new();
        let mut group = None;
        let mut open: Option<(&'static str, Vec<Entry>)> = None;
        for command in commands {
            // The application menu's items keep a group of their own where they close another.
            let g = match command.spec().menu {
                Menu::App if menu != Menu::App => u8::MAX,
                _ => command.spec().group,
            };
            if group.is_some_and(|was| was != g) {
                if let Some((title, items)) = open.take() {
                    entries.push(Entry::Submenu(title, items));
                }
                entries.push(Entry::Separator);
            }
            group = Some(g);
            match submenu(command) {
                Some(title) => match &mut open {
                    Some((_, items)) => items.push(item(command)),
                    None => open = Some((title, vec![item(command)])),
                },
                None => entries.push(item(command)),
            }
        }
        if let Some((title, items)) = open {
            entries.push(Entry::Submenu(title, items));
        }
        menus.push(MenuModel {
            menu,
            title,
            entries,
        });
    }
    menus
}

#[cfg(test)]
/// The menus in words, one item a line, for the snapshot: an item's title, its keys, a tick, and
/// why it is greyed.
pub(crate) fn render(menus: &[MenuModel]) -> String {
    fn entries(out: &mut String, list: &[Entry], indent: &str) {
        for entry in list {
            match entry {
                Entry::Separator => out.push_str(&format!("{indent}---\n")),
                Entry::Submenu(title, items) => {
                    out.push_str(&format!("{indent}{title} >\n"));
                    entries(out, items, &format!("{indent}  "));
                }
                Entry::Item(item) => {
                    let mut line = format!("{indent}{}", item.title);
                    if let Some(keys) = &item.keys {
                        line.push_str(&format!("  [{keys}]"));
                    }
                    if let Some(on) = item.checked {
                        line.push_str(if on { "  (ticked)" } else { "  (not ticked)" });
                    }
                    if let Err(why) = item.enabled {
                        line.push_str(&format!("  (greyed: {why})"));
                    }
                    out.push_str(&line);
                    out.push('\n');
                }
            }
        }
    }
    let mut out = String::new();
    for menu in menus {
        out.push_str(&format!("== {} ==\n", menu.title));
        entries(&mut out, &menu.entries, "  ");
    }
    out
}

/// What the band above the toolbar takes, on Windows and Linux. macOS has its own menu bar.
pub(crate) const BAND_H: f32 = if MAC { 0.0 } else { 26.0 };

impl App {
    /// The menus drawn as a band, for Windows and Linux: the same model macOS puts in its menu
    /// bar. What was chosen runs after the band is drawn, as the toolbar's buttons do.
    ///
    /// No part of the band takes the keyboard focus, as no toolbar button does: a menu that kept
    /// it after a choice left the machine deaf, with nothing on screen to say why.
    pub(crate) fn menu_band(&mut self, ui: &mut egui::Ui, view: &MachineView, facts: &Facts) {
        let mut chosen = None;
        egui::MenuBar::new().ui(ui, |ui| {
            for menu in model(facts, false) {
                let title = egui::Button::new(menu.title).sense(egui::Sense::CLICK);
                egui::containers::menu::MenuButton::from_button(title)
                    .ui(ui, |ui| draw(ui, &menu.entries, &mut chosen));
            }
        });
        if let Some(command) = chosen {
            self.run(command, view, ui.ctx());
        }
    }
}

/// A menu's entries, drawn: each item with its keys on the right, greyed with its reason when
/// it cannot act, and lit when it is ticked.
fn draw(ui: &mut egui::Ui, entries: &[Entry], chosen: &mut Option<Command>) {
    for entry in entries {
        match entry {
            Entry::Separator => {
                ui.separator();
            }
            Entry::Submenu(title, items) => {
                let title = egui::Button::new(*title).sense(egui::Sense::CLICK);
                egui::containers::menu::SubMenuButton::from_button(title)
                    .ui(ui, |ui| draw(ui, items, chosen));
            }
            Entry::Item(item) => {
                let mut button = egui::Button::new(item.title).sense(egui::Sense::CLICK);
                if let Some(keys) = &item.keys {
                    button = button.shortcut_text(keys.as_str());
                }
                if let Some(on) = item.checked {
                    button = button.selected(on);
                }
                let hit = ui.add_enabled(item.enabled.is_ok(), button);
                let hit = match item.enabled {
                    Err(why) => hit.on_disabled_hover_text(why),
                    Ok(()) => hit,
                };
                if hit.clicked() {
                    *chosen = Some(item.command);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every command is in the menus once, on both platforms, so none is reachable only by a key
    /// or a button.
    #[test]
    fn every_command_is_in_the_menus_once() {
        fn walk(entries: &[Entry], found: &mut Vec<Command>) {
            for entry in entries {
                match entry {
                    Entry::Item(item) => found.push(item.command),
                    Entry::Submenu(_, items) => walk(items, found),
                    Entry::Separator => {}
                }
            }
        }
        for mac in [true, false] {
            let mut found = Vec::new();
            for menu in model(&Facts::default(), mac) {
                walk(&menu.entries, &mut found);
            }
            for c in Command::ALL {
                let n = found.iter().filter(|&&f| f == c).count();
                assert_eq!(n, 1, "{c:?} is in the menus {n} times on mac={mac}");
            }
        }
    }

    /// The menus as each platform shows them, held still: a change to a title, a key, an order or
    /// a reason shows here, and is made on purpose or not at all.
    #[test]
    fn the_menus_are_as_the_snapshot_has_them() {
        let facts = Facts::default();
        let actual = format!(
            "# macOS\n{}\n# Windows and Linux\n{}",
            render(&model(&facts, true)),
            render(&model(&facts, false))
        );
        let expected = include_str!("menus.snapshot");
        assert!(
            actual == expected,
            "the menus changed.\n\nIf that was deliberate, replace \
             crates/trs80-gui/src/menus.snapshot with:\n\n{actual}"
        );
    }

    /// The window with its menu band, as `update` runs it: what the keys ask of the machine is
    /// read first, then the band is drawn. What reached the machine is kept beside the window.
    fn band() -> egui_kittest::Harness<'static, (App, Vec<crate::input::Post>)> {
        let app = crate::testkit::app(
            trs80_core::MachineConfig::base_16k(),
            trs80_host::Speed::Paused,
        );
        egui_kittest::Harness::builder()
            .with_size(egui::vec2(900.0, 500.0))
            .build_ui_state(
                |ui, (app, posted): &mut (App, Vec<crate::input::Post>)| {
                    let view = (**app.session.view()).clone();
                    posted.extend(app.machine_posts(ui.ctx(), &view));
                    let facts = app.facts(&view, ui.ctx());
                    app.menu_band(ui, &view, &facts);
                },
                (app, Vec::new()),
            )
    }

    /// Esc that closes a menu closes the menu and nothing else: it is also BREAK, and it was
    /// typed into the machine on the way.
    #[test]
    fn esc_that_closes_a_menu_does_not_send_break() {
        use crate::input::Post;
        use egui_kittest::kittest::Queryable;
        let mut h = band();
        h.run();
        h.get_by_label("Machine").click();
        h.run();
        h.get_by_label("Power Cycle");
        h.state_mut().1.clear();
        h.key_press(egui::Key::Escape);
        h.run();
        assert!(
            h.query_by_label("Power Cycle").is_none(),
            "Esc should close the menu"
        );
        let broke = h
            .state()
            .1
            .contains(&Post::Key(trs80_core::Key::Break, true));
        assert!(
            !broke,
            "Esc closing the menu was also BREAK: {:?}",
            h.state().1
        );
        h.state().0.session.shutdown();
    }

    /// With no menu open, Esc is BREAK as it always was.
    #[test]
    fn esc_with_no_menu_open_is_still_break() {
        use crate::input::Post;
        let mut h = band();
        h.run();
        h.key_press(egui::Key::Escape);
        h.run();
        let broke = h
            .state()
            .1
            .contains(&Post::Key(trs80_core::Key::Break, true));
        assert!(broke, "{:?}", h.state().1);
        h.state().0.session.shutdown();
    }

    /// What a screen reader hears for an item: its title, then its keys.
    fn heard(item: &Item) -> String {
        match &item.keys {
            Some(keys) => format!("{} {keys}", item.title),
            None => item.title.to_owned(),
        }
    }

    /// Every item of every menu is found in the band, a submenu's by opening it: none is
    /// reachable only from a key or a button.
    #[test]
    fn every_command_is_reachable_from_the_band() {
        use egui_kittest::kittest::Queryable;
        let mut h = band();
        h.run();
        let view = (**h.state().0.session.view()).clone();
        let facts = h.state().0.facts(&view, &h.ctx);
        for menu in &model(&facts, false) {
            h.get_by_label(menu.title).click();
            h.run();
            for entry in &menu.entries {
                match entry {
                    Entry::Item(item) => {
                        h.get_by_label(&heard(item));
                    }
                    Entry::Submenu(title, items) => {
                        h.get_by_label_contains(title).hover();
                        h.run();
                        for entry in items {
                            if let Entry::Item(item) = entry {
                                h.get_by_label(&heard(item));
                            }
                        }
                    }
                    Entry::Separator => {}
                }
            }
            h.key_press(egui::Key::Escape);
            h.run();
        }
        h.state().0.session.shutdown();
    }

    /// After a menu item is chosen, what is typed goes to the machine: the band keeps no focus
    /// that would leave the machine deaf.
    #[test]
    fn typing_after_a_menu_choice_reaches_the_machine() {
        use crate::input::Post;
        use egui_kittest::kittest::Queryable;
        let mut h = band();
        h.run();
        h.get_by_label("Machine").click();
        h.run();
        h.get_by_label_contains("Reset").click();
        h.run();
        assert!(
            h.query_by_label("Power Cycle").is_none(),
            "the menu should close"
        );
        h.state_mut().1.clear();
        // A letter arrives as text, which is what the machine's keyboard reads it from.
        h.input_mut().events.push(egui::Event::Text("a".to_owned()));
        h.run();
        let typed = h
            .state()
            .1
            .iter()
            .any(|p| matches!(p, Post::Key(trs80_core::Key::A, true)));
        assert!(typed, "A did not reach the machine: {:?}", h.state().1);
        h.state().0.session.shutdown();
    }

    /// Tab lands on nothing in the band, so it can never park the keyboard there and leave the
    /// machine deaf: the rule every control in the machine's window keeps.
    #[test]
    fn tab_lands_on_nothing_in_the_band() {
        let mut h = band();
        crate::testkit::tab_focuses_nothing(&mut h);
        h.state().0.session.shutdown();
    }

    /// Opening a menu in the band takes the keyboard from the field that had it; an edit chosen
    /// there gives it back and reaches the field, as the macOS menu bar's do.
    #[test]
    fn an_edit_from_the_band_reaches_the_field_the_menu_took_the_keyboard_from() {
        use egui_kittest::kittest::Queryable;
        let mut app = crate::testkit::app(
            trs80_core::MachineConfig::base_16k(),
            trs80_host::Speed::Paused,
        );
        app.clipboard = || Some("HELLO".into());
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(900.0, 500.0))
            .build_ui_state(
                |ui, (app, text): &mut (App, String)| {
                    app.take_edit(ui.ctx(), egui::ViewportId::ROOT);
                    app.remember_field(ui.ctx());
                    let view = (**app.session.view()).clone();
                    let facts = app.facts(&view, ui.ctx());
                    app.menu_band(ui, &view, &facts);
                    ui.add(egui::TextEdit::singleline(text).id_salt("field"));
                },
                (app, String::new()),
            );
        h.run();
        h.get_by_role(egui::accesskit::Role::TextInput).click();
        h.run();
        h.get_by_label("Edit").click();
        h.run();
        h.get_by_label_contains("Paste").click();
        h.run();
        assert_eq!(h.state().1, "HELLO");
        h.state().0.session.shutdown();
    }
}
