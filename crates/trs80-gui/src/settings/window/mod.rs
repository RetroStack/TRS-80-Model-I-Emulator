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
use crate::widgets::{section, RowLabel};
use crate::{App, Request};
use trs80_core::{CharGenJumper, CharSet, Doubler, MachineConfig, RamFill, RamSize};
use trs80_host::MachineView;
mod general;
mod machine;
mod video;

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
}

impl Tab {
    // General first: it is about the emulator rather than the machine, and what it saves
    // spans every tab after it. Display and Input go with it, being the emulator's too, then
    // what the machine is; the tab bar puts a gap between the two. What is done to the machine
    // now is in the main window's sidebar.
    pub const ALL: [Tab; 5] = [
        Tab::General,
        Tab::Display,
        Tab::Input,
        Tab::Machine,
        Tab::Video,
    ];

    /// Which kind the tab is: how the emulator behaves (0), or what the machine is (1).
    pub(crate) fn kind(self) -> u8 {
        match self {
            Tab::General | Tab::Display | Tab::Input => 0,
            Tab::Machine | Tab::Video => 1,
        }
    }

    /// The icon its tab shows in the strip along the top.
    fn icon(self) -> crate::icons::Icon {
        use crate::icons::Icon;
        match self {
            Tab::General => Icon::Gear,
            Tab::Display => Icon::Monitor,
            Tab::Input => Icon::Keyboard,
            Tab::Machine => Icon::Computer,
            Tab::Video => Icon::Glyph,
        }
    }

    /// Where its settings act, in a line under the strip: at once, or when the machine is built
    /// again.
    fn scope(self) -> &'static str {
        match self {
            Tab::General | Tab::Display | Tab::Input => "These take effect at once.",
            Tab::Machine | Tab::Video => {
                "Changes wait for Apply and Restart, which builds the machine again."
            }
        }
    }

    /// The tab a change to `field` is made on.
    pub(crate) fn of(field: Field) -> Tab {
        match field {
            Field::AllowWide
            | Field::GlyphLine
            | Field::Chargen
            | Field::CharSet
            | Field::CharSetB => Tab::Video,
            _ => Tab::Machine,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Tab::Machine => "Machine",
            Tab::Video => "Video",
            Tab::Display => "Display",
            Tab::Input => "Input",
            Tab::General => "General",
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

/// A checkbox for one setting, and its new value when it was clicked. `name` is what a screen
/// reader calls it. Seven rows wrote this out.
fn tick(ui: &mut egui::Ui, now: bool, text: &str, name: &str) -> (egui::Response, Option<bool>) {
    let mut on = now;
    let response = ui.checkbox(&mut on, text);
    crate::ticked(&response, on, name);
    let changed = response.changed().then_some(on);
    (response, changed)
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
                self.show_settings = open;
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
                if ctx.input(|i| i.viewport().close_requested()) {
                    self.show_settings = false;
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
        egui::TopBottomPanel::bottom("settings-footer")
            .show_inside(ui, |ui| self.settings_footer(ui));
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
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| match self.tab {
            Tab::Machine => self.settings_machine_tab(ui),
            Tab::Video => self.settings_video_tab(ui),
            Tab::Display => self.settings_display_tab(ui, view),
            Tab::General => self.settings_general_tab(ui),
            Tab::Input => self.settings_input_tab(ui),
        });
    }

    /// The strip of icon tabs along the top, centred, the chosen one lit: one a tab, each read
    /// out by its name, as Lectern's Settings window has them. A tab of its own window, so it
    /// takes the keyboard as the rest of Settings does.
    fn settings_tabs(&mut self, ui: &mut egui::Ui) {
        let tile = crate::form::TILE;
        let gap = 4.0;
        // A wider gap between the emulator's tabs and the machine's, as the old row's rule
        // was: the kinds sat together with nothing to show where one stopped.
        let apart = 16.0;
        let n = Tab::ALL.len() as f32;
        let width = tile.x * n + gap * (n - 1.0) + apart;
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
                        if crate::form::tile(ui, tab.icon(), tab.title(), on, focus).clicked() {
                            self.tab = tab;
                        }
                    }
                },
            );
        });
    }

    /// The tab Settings opens on: General, unless changes are waiting, when it is the tab they
    /// were made on — Machine where any are, else Video.
    pub(crate) fn opening_tab(&self) -> Tab {
        use Field::*;
        let fields = [
            Ram, Ei, Rtc, Printer, Rs232, Controller, Doubler, Lowercase, RamFill, Preset,
            AllowWide, GlyphLine, Chargen, CharSet, CharSetB,
        ];
        let drives = (0..4).map(Drive);
        let waiting: Vec<Tab> = (fields.into_iter().chain(drives))
            .filter(|&f| self.model.differs(f))
            .map(Tab::of)
            .collect();
        if waiting.contains(&Tab::Machine) {
            Tab::Machine
        } else if waiting.contains(&Tab::Video) {
            Tab::Video
        } else {
            Tab::General
        }
    }

    /// A row's label, marked when the row differs from the running machine. Made before the row
    /// is drawn, so the row's control can then change the model.
    fn settings_label(&self, field: Field, text: &str) -> RowLabel {
        RowLabel {
            text: text.to_string(),
            changed: self.model.differs(field),
        }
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
