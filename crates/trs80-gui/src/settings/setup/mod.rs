//! The machine setup window: what to build, and what it will cost to build it.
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
use crate::{App, Pick, Request};
use trs80_core::{CharGenJumper, CharSet, Doubler, MachineConfig, RamFill, RamSize};
use trs80_host::MachineView;
mod general;
mod machine;
mod program;
mod video;

/// The window's title, and the floating window's where there is no second window: one name,
/// [`crate::text::SETTINGS`].
pub(crate) const TITLE: &str = "TRS-80 — Settings";
pub(crate) const FALLBACK: &str = crate::text::SETTINGS;

/// Which page of the setup window is showing.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tab {
    #[default]
    Machine,
    /// Settings about the emulator rather than about the machine it is emulating.
    General,
    Storage,
    Program,
    Video,
    Display,
    Input,
}

impl Tab {
    // General first: it is about the emulator rather than the machine, and what it saves
    // spans every tab after it. Display and Input go with it, being the emulator's too, then
    // what the machine is, then what is done to it; the tab bar puts a gap between the three.
    // The selected tab still starts on Machine, which is what the window is for.
    pub const ALL: [Tab; 7] = [
        Tab::General,
        Tab::Display,
        Tab::Input,
        Tab::Machine,
        Tab::Video,
        Tab::Storage,
        Tab::Program,
    ];

    /// Which of the module doc's three kinds the tab is: how the emulator behaves (0), what the
    /// machine is (1), or what is done to it now (2).
    pub(crate) fn kind(self) -> u8 {
        match self {
            Tab::General | Tab::Display | Tab::Input => 0,
            Tab::Machine | Tab::Video => 1,
            Tab::Storage | Tab::Program => 2,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Tab::Machine => "Machine",
            Tab::Storage => "Storage",
            Tab::Program => "Program",
            Tab::Video => "Video",
            Tab::Display => "Display",
            Tab::Input => "Input",
            Tab::General => "General",
        }
    }
}

/// The smallest the Setup window may be made.
pub(crate) const MIN_SETUP: egui::Vec2 = egui::vec2(480.0, 360.0);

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
    egui::ViewportId::from_hash_of("trs80-setup")
}

impl App {
    pub(crate) fn setup_window(&mut self, ctx: &egui::Context, view: &MachineView) {
        if !self.show_setup {
            // Closed, it asks nothing: the question stayed, and a later Apply found it asked.
            self.confirm_restart = false;
            return;
        }
        let id = viewport_id();
        let builder = egui::ViewportBuilder::default()
            .with_title(TITLE)
            .with_inner_size([640.0, 520.0])
            // The tabs wrap below this, and the footer's buttons still fit on their row.
            .with_min_inner_size(MIN_SETUP);
        ctx.show_viewport_immediate(id, builder, |ctx, class| {
            if class != egui::ViewportClass::Embedded {
                // An edit chosen from a menu with this window in front, to its focused field.
                self.take_edit(ctx, id);
            }
            if class == egui::ViewportClass::Embedded {
                // No multi-window backend. A floating window is worse — it covers the
                // screen — but it is better than the settings being unreachable.
                let mut open = true;
                egui::Window::new(FALLBACK)
                    .open(&mut open)
                    .default_width(560.0)
                    .show(ctx, |ui| self.setup_layout(ui, view));
                self.show_setup = open;
            } else {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| self.setup_layout(ui, view));
                if ctx.input(|i| i.viewport().close_requested()) {
                    self.show_setup = false;
                }
                self.setup_typing = ctx.memory(|m| m.focused().is_some());
            }
        });
    }

    /// All of Setup: the footer, with the change list, Revert and Apply, and the tabs above it.
    /// One layout for its own window and for the one drawn inside the main window where there
    /// is no second, as `editor_layout` is for the assembler: the fallback drew the tabs alone,
    /// so nothing changed there could be applied.
    fn setup_layout(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        egui::TopBottomPanel::bottom("setup-footer").show_inside(ui, |ui| self.setup_footer(ui));
        egui::CentralPanel::default().show_inside(ui, |ui| self.setup_ui(ui, view));
    }

    fn setup_ui(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        // Wrapped, so a narrow window moves tabs to a second row rather than clipping them.
        ui.horizontal_wrapped(|ui| {
            for (i, tab) in Tab::ALL.into_iter().enumerate() {
                // A gap between the kinds, which nothing showed.
                if i > 0 && Tab::ALL[i - 1].kind() != tab.kind() {
                    ui.separator();
                }
                if crate::tab(ui, self.tab == tab, tab.title(), crate::Focus::Takes).clicked() {
                    self.tab = tab;
                }
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| match self.tab {
            Tab::Machine => self.setup_machine_tab(ui),
            Tab::Storage => self.setup_storage_tab(ui, view),
            Tab::Program => self.setup_program_tab(ui, view),
            Tab::Video => self.setup_video_tab(ui),
            Tab::Display => self.setup_display_tab(ui, view),
            Tab::General => self.setup_general_tab(ui),
            Tab::Input => self.setup_input_tab(ui),
        });
    }

    /// A row's label, marked when the row differs from the running machine. Made before the row
    /// is drawn, so the row's control can then change the model.
    fn setup_label(&self, field: Field, text: &str) -> RowLabel {
        RowLabel {
            text: text.to_string(),
            changed: self.model.differs(field),
        }
    }

    /// The hardware warnings about the rows `about` picks, under those rows. They were printed
    /// together at the foot of the Machine tab, the jumper's a tab away from the jumper.
    fn setup_warnings_about(&self, ui: &mut egui::Ui, about: impl Fn(Field) -> bool) {
        for (field, w) in self.model.placed_warnings() {
            if about(field) {
                ui.colored_label(crate::theme::warn(ui.visuals()), w);
            }
        }
    }

    /// What the last action said, then what Apply will do, and the buttons that do it.
    fn setup_footer(&mut self, ui: &mut egui::Ui) {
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
            .id_salt("setup-coercions")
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
                .id_salt("setup-changes")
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
