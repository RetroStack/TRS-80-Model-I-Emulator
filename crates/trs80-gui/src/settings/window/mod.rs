//! The machine Settings window: what to build, and what it will cost to build it.
//!
//! A window of its own rather than a strip down the side. The strip was 260px of an
//! 879px window — 30% of the screen given up whether or not anyone was using it — and
//! too narrow to lay a form out in, so every label sat to the right of its control and no
//! two rows lined up. An `egui::Window` would not have fixed that: those are areas inside
//! the viewport and are clipped to it, so one would always cover the picture it is there
//! to help you adjust. `show_viewport_immediate` gives a real second OS window that can
//! sit beside the emulator, and reports `ViewportClass::Embedded` when a backend cannot
//! do that, which is where the floating fallback comes in.
//!
//! Everything here needs a rebuilt machine. Everything that acts on the machine as it is
//! stays in the main window, so "will this restart my machine?" is answered by which
//! window the control is in rather than by a badge on every row.

use crate::keymap::KeyMode;
use crate::settings::model::{CharSource, Edit, Field, Printer};
use crate::{App, Request};
use trs80_core::{CharGenJumper, CharSet, Doubler, MachineConfig, RamFill, RamSize};
use trs80_host::MachineView;
mod general;
mod machine;
pub(crate) mod search;
mod video;

use search::info;

/// The width Settings opens at, Lectern's.
pub(crate) const WIDTH: f32 = 660.0;

/// The height it opens at, the same on every tab: the tallest tab's, short of Lectern's 560.
pub(crate) const HEIGHT: f32 = 520.0;

/// Which page of the Settings window is showing.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tab {
    Machine,
    /// Settings about the emulator rather than about the machine it is emulating. Where
    /// Settings opens, unless changes are waiting on the Machine or Video tab.
    #[default]
    General,
    Video,
    Display,
    Input,
    /// The chat's provider, key and model, and its skills, with a Save of its own.
    Chat,
    /// Every row of the others, found by its title or what its ⓘ says.
    Search,
}

impl Tab {
    // General first: it is about the emulator rather than the machine, and what it saves
    // spans every tab after it. Display and Input go with it, being the emulator's too, then
    // what the machine is; the tab bar puts a gap between the two. What is done to the machine
    // now is in the main window's sidebar.
    pub const ALL: [Tab; 7] = [
        Tab::General,
        Tab::Display,
        Tab::Input,
        Tab::Chat,
        Tab::Machine,
        Tab::Video,
        Tab::Search,
    ];

    /// Which kind the tab is: how the emulator behaves (0), what the machine is (1), or a way
    /// through the rest (2).
    pub(crate) fn kind(self) -> u8 {
        match self {
            Tab::General | Tab::Display | Tab::Input | Tab::Chat => 0,
            Tab::Machine | Tab::Video => 1,
            Tab::Search => 2,
        }
    }

    /// The icon its tab shows in the strip along the top.
    fn icon(self) -> crate::icons::Icon {
        use crate::icons::Icon;
        match self {
            // Sliders, how the emulator behaves: the gear is the Settings window itself.
            Tab::General => Icon::Sliders,
            Tab::Display => Icon::Monitor,
            Tab::Input => Icon::Keyboard,
            Tab::Chat => Icon::Bubble,
            Tab::Search => Icon::Magnifier,
            Tab::Machine => Icon::Computer,
            Tab::Video => Icon::Glyph,
        }
    }

    /// Where its settings act, in a line under the strip: at once, or when the machine is built
    /// again.
    fn scope(self) -> &'static str {
        match self {
            Tab::General | Tab::Display | Tab::Input => "These take effect at once.",
            Tab::Chat => "Save checks the key or the address, then the chat uses these.",
            Tab::Search => "Finds a setting by its name or by what it does.",
            Tab::Machine | Tab::Video => {
                "Changes wait for Apply and Restart, which builds the machine again."
            }
        }
    }

    /// The tab a change to `field` is made on.
    pub(crate) fn of(field: Field) -> Tab {
        Part::of(field).tab()
    }

    /// Its parts, in the order its switch shows them; none on a tab that is one page.
    pub(crate) fn parts(self) -> &'static [Part] {
        match self {
            Tab::Machine => &[Part::Model, Part::Expansion, Part::Drives],
            Tab::Video => &[Part::Roms, Part::Characters, Part::Options],
            _ => &[],
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Tab::Machine => "Machine",
            Tab::Video => "Video",
            Tab::Display => "Display",
            Tab::Input => "Input",
            Tab::General => "General",
            Tab::Chat => "Chat",
            Tab::Search => "Search",
        }
    }
}

/// A part of a tab: the segments under the strip, on a tab with more than fits one page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Part {
    /// What the machine starts from, its RAM and what RAM holds at power-on.
    Model,
    /// The Expansion Interface and its cards.
    Expansion,
    /// The floppy controller, its doubler and its drives.
    Drives,
    /// The system ROM.
    Roms,
    /// The character generators.
    Characters,
    /// The jumper, wide mode and the glyph's first line.
    Options,
}

impl Part {
    /// The tab it is a part of.
    pub(crate) fn tab(self) -> Tab {
        match self {
            Part::Model | Part::Expansion | Part::Drives => Tab::Machine,
            Part::Roms | Part::Characters | Part::Options => Tab::Video,
        }
    }

    pub(crate) fn title(self) -> &'static str {
        match self {
            Part::Model => "Model",
            Part::Expansion => "Expansion",
            Part::Drives => "Drives",
            Part::Roms => "ROMs",
            Part::Characters => "Characters",
            Part::Options => "Options",
        }
    }

    /// The part a change to `field` is made in.
    pub(crate) fn of(field: Field) -> Part {
        match field {
            Field::Preset | Field::Ram | Field::Lowercase | Field::RamFill => Part::Model,
            Field::Ei | Field::Rtc | Field::Printer | Field::Rs232 => Part::Expansion,
            Field::Controller | Field::Doubler | Field::Drive(_) => Part::Drives,
            Field::CharSet | Field::CharSetB => Part::Characters,
            Field::Chargen | Field::AllowWide | Field::GlyphLine => Part::Options,
        }
    }
}

/// The part each tab with parts showed last, which it shows again when it comes back.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Parts {
    machine: Part,
    video: Part,
}

impl Default for Parts {
    fn default() -> Self {
        Parts {
            machine: Part::Model,
            video: Part::Roms,
        }
    }
}

impl Parts {
    /// The part `tab` shows, when it has parts.
    pub(crate) fn of(&self, tab: Tab) -> Option<Part> {
        [self.machine, self.video]
            .into_iter()
            .find(|p| p.tab() == tab && tab.parts().contains(p))
    }

    /// Show `part` when its tab is next shown.
    pub(crate) fn set(&mut self, part: Part) {
        match part.tab() {
            Tab::Machine => self.machine = part,
            _ => self.video = part,
        }
    }
}

/// The smallest the Settings window may be made.
pub(crate) const MIN_SETTINGS: egui::Vec2 = egui::vec2(520.0, 360.0);

/// A combo box over `options`, each shown by `name`, with `now` selected, and what was picked when
/// it differs. `label` is what a screen reader calls it. RAM, Doubler, Tracks and the jumper each
/// wrote this out.
fn enum_combo<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash,
    now: T,
    options: impl IntoIterator<Item = T>,
    name: impl Fn(T) -> String,
    label: &str,
) -> (egui::Response, Option<T>) {
    let mut value = now;
    let shown = name(now);
    let response = egui::ComboBox::from_id_salt(salt)
        .selected_text(shown.clone())
        .show_ui(ui, |ui| {
            for option in options {
                ui.selectable_value(&mut value, option, name(option));
            }
        })
        .response;
    crate::named(&response, label, &shown);
    (response, (value != now).then_some(value))
}

/// Settings' own window, when the backend gives it one.
pub(crate) fn viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("trs80-settings")
}

impl App {
    pub(crate) fn settings_window(&mut self, ctx: &egui::Context, view: &MachineView) {
        if !self.show_settings {
            // Closed, it asks nothing: the question stayed, and a later Apply found it asked.
            self.confirm_restart = false;
            return;
        }
        let id = viewport_id();
        // Titled with its tab, as a Mac's settings window is; under a unified title bar on
        // macOS, as the main window is.
        let title = self.tab.title();
        let builder = crate::toolbar::unified(egui::ViewportBuilder::default())
            .with_title(title)
            .with_inner_size([WIDTH, HEIGHT])
            // The footer's buttons still fit on their row at this width.
            .with_min_inner_size(MIN_SETTINGS);
        ctx.show_viewport_immediate(id, builder, |ctx, class| {
            if class != egui::ViewportClass::Embedded {
                // An edit chosen from a menu with this window in front, to its focused field.
                self.take_edit(ctx, id);
                self.settings_keys(ctx);
            }
            if class == egui::ViewportClass::Embedded {
                // No multi-window backend. A floating window is worse — it covers the
                // screen — but it is better than the settings being unreachable.
                let mut open = true;
                egui::Window::new(title)
                    .id(egui::Id::new("trs80-settings-fallback"))
                    .open(&mut open)
                    .default_size([WIDTH, HEIGHT])
                    .show(ctx, |ui| self.settings_layout(ui, view));
                if !open {
                    self.close_settings();
                }
            } else {
                // On the panel's colour, so the band under the title bar is the window's own
                // surface rather than the clear colour behind it.
                let fill = ctx.style().visuals.panel_fill;
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.fill(fill))
                    .show(ctx, |ui| {
                        crate::toolbar::title_band(ui, crate::commands::MAC);
                        self.settings_layout(ui, view)
                    });
                // Kept open while a typed key is asked about, on the Chat tab.
                if ctx.input(|i| i.viewport().close_requested()) && !self.close_settings() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                }
                self.settings_typing = ctx.memory(|m| m.focused().is_some());
            }
        });
    }

    /// All of Settings: the footer, with the change list, Revert and Apply, and the tabs above it.
    /// One layout for its own window and for the one drawn inside the main window where there
    /// is no second, as `editor_layout` is for the assembler: the fallback drew the tabs alone,
    /// so nothing changed there could be applied.
    fn settings_layout(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        // The staged footer on the tabs whose changes wait for it; on the others, the status
        // line alone, where what an action here said is shown.
        egui::TopBottomPanel::bottom("settings-footer").show_inside(ui, |ui| {
            match self.tab.kind() {
                1 => self.settings_footer(ui),
                _ => self.status_line(ui),
            }
        });
        egui::CentralPanel::default().show_inside(ui, |ui| self.settings_ui(ui, view));
    }

    fn settings_ui(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        self.settings_tabs(ui);
        ui.vertical_centered(|ui| {
            let scope = egui::RichText::new(self.tab.scope())
                .font(crate::theme::caption())
                .weak();
            ui.add(egui::Label::new(scope).wrap());
        });
        if let Some(mut part) = self.parts.of(self.tab) {
            let choices: Vec<(Part, &str)> =
                (self.tab.parts().iter()).map(|&p| (p, p.title())).collect();
            let marked = self.changed_parts();
            ui.add_space(4.0);
            ui.vertical_centered(|ui| {
                let focus = crate::Focus::Takes;
                if crate::form::segmented_marked(ui, &mut part, &choices, &marked, focus) {
                    self.parts.set(part);
                }
            });
        }
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| match self.tab {
            Tab::Machine => self.settings_machine_tab(ui),
            Tab::Video => self.settings_video_tab(ui),
            Tab::Display => self.settings_display_tab(ui, view),
            Tab::General => self.settings_general_tab(ui),
            Tab::Input => self.settings_input_tab(ui),
            Tab::Chat => self.chat_settings_tab(ui),
            Tab::Search => self.settings_search_tab(ui),
        });
    }

    /// The strip of icon tabs along the top, centred, the chosen one lit: one a tab, each read
    /// out by its name, as Lectern's Settings window has them. A tab of its own window, so it
    /// takes the keyboard as the rest of Settings does.
    fn settings_tabs(&mut self, ui: &mut egui::Ui) {
        let tile = crate::form::TILE;
        let gap = 4.0;
        // A wider gap between kinds, the emulator's tabs, the machine's and Search, as the old
        // row's rule was: the kinds sat together with nothing to show where one stopped. Narrow
        // enough that the strip fits the smallest window.
        let apart = 10.0;
        let n = Tab::ALL.len() as f32;
        let kinds = Tab::ALL
            .windows(2)
            .filter(|w| w[0].kind() != w[1].kind())
            .count() as f32;
        let width = tile.x * n + gap * (n - 1.0) + apart * kinds;
        ui.vertical_centered(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(width, tile.y),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (i, tab) in Tab::ALL.into_iter().enumerate() {
                        if i > 0 && Tab::ALL[i - 1].kind() != tab.kind() {
                            ui.add_space(apart);
                        }
                        let on = self.tab == tab;
                        let focus = crate::Focus::Takes;
                        // The changes waiting on it, counted as the toolbar's Settings counts
                        // them all, and read out the same way.
                        let waiting = self.waiting_on(tab);
                        let title = tab.title();
                        let name = match waiting {
                            0 => title.to_owned(),
                            n => format!("{title} ({n} waiting)"),
                        };
                        let icon = tab.icon();
                        let tile = crate::form::tile_named(ui, icon, title, &name, on, focus);
                        if waiting > 0 {
                            let at = egui::pos2(tile.rect.center().x + 12.0, tile.rect.top() + 8.0);
                            crate::toolbar::badge(ui.painter(), at, waiting);
                        }
                        if tile.clicked() {
                            self.tab = tab;
                            // Its field takes the keyboard, so typing searches at once.
                            self.search.focus |= tab == Tab::Search;
                        }
                    }
                },
            );
        });
    }

    /// The parts with a change waiting in them, where the part switch puts its dots. "Start
    /// from" has no change of its own, but marks Model while the machine it names is not the
    /// running one.
    fn changed_parts(&self) -> Vec<Part> {
        let mut parts: Vec<Part> = (self.model.changes().iter())
            .map(|c| Part::of(c.field))
            .collect();
        if self.model.differs(Field::Preset) {
            parts.push(Part::Model);
        }
        parts
    }

    /// How many changes wait on `tab`: its badge. Across the tabs they add up to the count on
    /// the toolbar's Settings.
    pub(crate) fn waiting_on(&self, tab: Tab) -> usize {
        (self.model.changes().iter())
            .filter(|c| Tab::of(c.field) == tab)
            .count()
    }

    /// The tab Settings opens on: General, unless changes are waiting, when it is the tab they
    /// were made on — Machine where any are, else Video.
    pub(crate) fn opening_tab(&self) -> Tab {
        if self.waiting_on(Tab::Machine) > 0 {
            Tab::Machine
        } else if self.waiting_on(Tab::Video) > 0 {
            Tab::Video
        } else {
            Tab::General
        }
    }

    /// Open Settings as ⌘, F10, the menu and the toolbar do: on [`opening_tab`](Self::opening_tab),
    /// at the first of its parts with a change waiting. A change, not "Start from"'s mark,
    /// which lights for any change that leaves the preset behind: a drive fitted opened Model.
    pub(crate) fn open_settings(&mut self) {
        let tab = self.opening_tab();
        let changes = self.model.changes();
        let changed: Vec<Part> = changes.iter().map(|c| Part::of(c.field)).collect();
        if let Some(&part) = tab.parts().iter().find(|p| changed.contains(p)) {
            self.parts.set(part);
        }
        self.tab = tab;
        self.show_settings = true;
    }

    /// The keys Settings' own window answers: Cmd+F (Ctrl+F elsewhere) goes to Search, with its
    /// field taking the keyboard. No menu item has the key, so the window sees it.
    pub(crate) fn settings_keys(&mut self, ctx: &egui::Context) {
        let find = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::F);
        if ctx.input_mut(|i| i.consume_shortcut(&find)) {
            self.tab = Tab::Search;
            self.search.focus = true;
        }
    }

    /// Open Settings on `tab`, as "Chat Settings…" and the pane links do.
    pub(crate) fn open_settings_at(&mut self, tab: Tab) {
        self.tab = tab;
        self.show_settings = true;
    }

    /// Close Settings, as its close button, ⌘W, the gear and F10 do, dropping a chat form not
    /// saved. With a key typed there and not saved it asks first, on the Chat tab, and stays open:
    /// whether it closed.
    pub(crate) fn close_settings(&mut self) -> bool {
        if self.chat.typed_key_waiting() {
            self.tab = Tab::Chat;
            self.chat.ask_close();
            return false;
        }
        self.chat.close_form();
        self.show_settings = false;
        true
    }

    /// Open Settings on `part` of its tab, as a lamp does.
    pub(crate) fn open_settings_on(&mut self, part: Part) {
        self.tab = part.tab();
        self.parts.set(part);
        self.show_settings = true;
    }

    /// The hardware warnings about the rows `about` picks, under those rows. They were printed
    /// together at the foot of the Machine tab, the jumper's a tab away from the jumper.
    fn settings_warnings_about(&self, ui: &mut egui::Ui, about: impl Fn(Field) -> bool) {
        for (field, w) in self.model.placed_warnings() {
            if about(field) {
                ui.colored_label(crate::theme::warn(ui.visuals()), w);
            }
        }
    }

    /// What the last action said, then what Apply will do, and the buttons that do it.
    fn settings_footer(&mut self, ui: &mut egui::Ui) {
        // This window sits over the main one's status bar, where every action here reported,
        // so a Go that failed said nothing where it was pressed. The library and the store
        // repeat the status the same way.
        self.status_line(ui);
        let changes = self.model.changes();
        // With nothing left to restart for, edited back by hand or reverted, there is nothing
        // to ask about.
        if changes.is_empty() {
            self.confirm_restart = false;
        }
        // In a scroll of their own, as the change list is: kept until Apply, the notes can
        // grow, and the footer did not scroll, so a long list pushed Apply off the window.
        egui::ScrollArea::vertical()
            .id_salt("settings-coercions")
            .max_height(80.0)
            .show(ui, |ui| {
                for c in self.model.coercions() {
                    ui.colored_label(
                        crate::theme::warn(ui.visuals()),
                        format!("{} — {}", c.what, c.why),
                    );
                }
            });

        if changes.is_empty() {
            ui.horizontal(|ui| {
                ui.label("nothing to apply");
                ui.add_enabled(false, egui::Button::new("Apply and restart"))
                    .on_disabled_hover_text("nothing has been changed");
            });
            return;
        }

        egui::CollapsingHeader::new(format!(
            "{} change{}",
            changes.len(),
            if changes.len() == 1 { "" } else { "s" }
        ))
        .default_open(true)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("settings-changes")
                .max_height(120.0)
                .show(ui, |ui| {
                    for c in &changes {
                        // "to", not an arrow: `→` is in Hack alone, so in this proportional
                        // label it rendered as a box — "RAM: 16K ◻ 48K". A word cannot go
                        // missing from a font.
                        ui.small(format!("{}: {} to {}", c.what, c.from, c.to));
                    }
                });
        });

        if let Err(e) = self.model.can_apply() {
            ui.colored_label(crate::theme::warn(ui.visuals()), e.to_string());
        }

        let plan = self.restart_plan();
        // Inline rather than a modal, which this crate decided against for a live
        // emulator and was right about for a reason the comment does not give: egui
        // buttons are not focusable, so `wants_keyboard_input()` stays false and a modal
        // would sit there while every keystroke went into BASIC underneath it.
        let warning = plan.warning();
        if self.confirm_restart {
            if let Some(w) = warning {
                ui.colored_label(crate::theme::warn(ui.visuals()), w);
            }
            ui.horizontal(|ui| {
                if !plan.dirty.is_empty() && ui.button("Write disks back, then restart").clicked() {
                    self.request = Some(Request::Restart { flush: true });
                    self.confirm_restart = false;
                }
                if ui.button("Discard and restart").clicked() {
                    self.request = Some(Request::Restart { flush: false });
                    self.confirm_restart = false;
                }
                if ui.button("Cancel").clicked() {
                    self.confirm_restart = false;
                }
            });
            return;
        }
        // Said before Apply as well, so what a restart will cost is read before it is asked
        // about, and what it costs nothing to know (an endpoint left with no card) is said.
        if let Some(w) = warning {
            ui.small(w);
        }

        ui.horizontal(|ui| {
            if ui.button("Revert").clicked() {
                self.model.revert();
            }
            let can = self.model.can_apply();
            let apply = ui.add_enabled(can.is_ok(), egui::Button::new("Apply and restart"));
            // `on_disabled_hover_text`: the button is greyed exactly when there is a reason.
            if let Err(e) = &can {
                apply.on_disabled_hover_text(e.to_string());
            } else if apply.clicked() {
                if plan.needs_confirmation() {
                    self.confirm_restart = true;
                } else {
                    self.request = Some(Request::Restart { flush: false });
                }
            }
        });
    }
}

#[cfg(test)]
mod tests;
