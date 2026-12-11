//! The General, Display and Input tabs: how the emulator behaves, rather than what
//! the machine is.

use super::*;
// The form kit's section, which takes the place of the old heading-and-rows one here.
use crate::form::{section, switch};

impl App {
    /// How the picture is drawn. None of it touches the machine. Full screen is in the View
    /// menu and on the toolbar, and the screenshot in the File menu and on the toolbar.
    pub(super) fn settings_display_tab(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        let focus = crate::Focus::Takes;
        section(ui, Some("The Picture"), None, focus, |rows| {
            rows.row(
                "Scanline Gaps",
                Some("Dims alternate raster lines, the way a photograph of the real tube looks."),
                |ui, _| switch(ui, &mut self.scanlines, "Scanline Gaps", focus),
            );
            rows.row(
                "Green Phosphor",
                Some("For anyone who had a monitor rather than a television."),
                |ui, _| switch(ui, &mut self.green, "Green Phosphor", focus),
            );
            rows.row(
                "Crisp Scaling",
                Some(
                    "A whole number of host pixels per dot: sharper, at the cost of a border \
                     when the window is not a multiple of the raster.",
                ),
                |ui, _| switch(ui, &mut self.integer_scale, "Crisp Scaling", focus),
            );
        });

        let footer = "Which generator is fitted, and whether the machine can switch, is on the \
                      Video tab.";
        section(
            ui,
            Some("What the Machine Is Showing"),
            Some(footer),
            focus,
            |rows| {
                rows.full(|ui| {
                    let columns = if view.wide {
                        "32 columns"
                    } else {
                        "64 columns"
                    };
                    ui.label(format!("The machine is showing {columns}."));
                });
                if self.chargen.has_alt() {
                    rows.full(|ui| {
                        let which = if view.alt_charset { "B" } else { "A" };
                        ui.label(format!("Character generator {which} is selected."));
                    });
                }
            },
        );
    }

    /// The emulator's own settings, rather than the emulated machine's.
    ///
    /// A tab of its own because what it saves spans every other one — the machine, the
    /// folders, the picture, the sound and what is loaded — so filing it under any single
    /// tab would describe only a fraction of what the switch does.
    pub(super) fn settings_general_tab(&mut self, ui: &mut egui::Ui) {
        let focus = crate::Focus::Takes;
        let save_to = self.save_to.clone();

        // Both things that happen on the way out, under one heading. They were a tab
        // apart — settings here, disks on Storage — which is two answers to one
        // question, and saying "when the window closes" twice is the same fault again.
        section(ui, Some("When the Window Closes"), None, focus, |rows| {
            if save_to.is_some() {
                let name = "Save These Settings";
                rows.row(
                    name,
                    Some(
                        "The machine, the folders, the picture, the sound and what is loaded. \
                         A command-line flag always beats the file.",
                    ),
                    |ui, _| switch(ui, &mut self.save_on_exit, name, focus),
                );
            }
            let name = "Write Disks with Unsaved Changes Back to Their Files";
            rows.row(
                name,
                Some(
                    "The same write-back the Storage pane's Write Back does, run on the way out: \
                     what --save-disks does on the command line.",
                ),
                |ui, _| switch(ui, &mut self.write_back_on_exit, name, focus),
            );
        });

        // Both of them, because they are the same kind of thing and are saved together.
        section(ui, Some("Folders"), None, focus, |rows| {
            rows.row(
                "Disk Images",
                Some("Searched first, in the order --disk-dir uses."),
                |ui, said| {
                    let hint = "$TRS80_DISK_DIR, then ./disks";
                    folder_field(ui, &mut self.disk_dir, hint, "Disk images", said)
                },
            );
            rows.row(
                "Media",
                Some("The tapes, disks and programs the Media pane (F8) lists: --media-dir."),
                |ui, said| {
                    let hint = crate::library::MEDIA_FOLDERS;
                    folder_field(ui, &mut self.library_window.media_dir, hint, "Media", said)
                },
            );
        });

        let Some(path) = save_to else {
            // Nothing to offer rather than a switch that would do nothing: a run started
            // with --no-config, the courtesy window over `trs80 mcp`, or a run whose
            // settings file could not be read owns no file. The last used to be told to
            // drop a --no-config it never passed; this window cannot tell which it is.
            let why = match &self.not_saving {
                Some(why) => format!(
                    "Settings are not being saved this run: {why}. Name a file with --config \
                     to keep them."
                ),
                None => String::from(
                    "Settings are not being saved this run: it was started with --no-config, \
                     it is the window beside trs80 mcp, or the settings file here could not be \
                     read. Name a file with --config to keep them.",
                ),
            };
            section(ui, Some("Saved Settings"), None, focus, |rows| {
                rows.full(|ui| ui.add(egui::Label::new(why).wrap()));
            });
            return;
        };
        let shown = path.display().to_string();
        // Which file, under the box rather than only in a tooltip: a tab about a file should say
        // which, and it is the folder the emulator was started from, not otherwise seen here.
        let footer =
            format!("Written to {shown}. A command-line flag always beats what is saved here.");
        let pressed = section(ui, Some("Saved Settings"), Some(&footer), focus, |rows| {
            rows.full(|ui| {
                ui.button("Save Settings Now")
                    .on_hover_text(format!(
                        "write {shown} without waiting for the window to close"
                    ))
                    .clicked()
            })
        });
        if pressed {
            self.save_settings_now();
        }
    }

    /// How the host keyboard reaches the matrix, and every key the window answers to: the
    /// keymap's own, then the command table's, so the reference cannot drift from either.
    pub(super) fn settings_input_tab(&mut self, ui: &mut egui::Ui) {
        let focus = crate::Focus::Takes;
        section(ui, Some("Typing"), None, focus, |rows| {
            rows.row(
                "Key Mode",
                Some(
                    "Symbolic sends the character you typed, wherever it is on your keyboard. \
                     Positional sends the matrix key in the same place, for a game that reads \
                     the matrix directly.",
                ),
                |ui, _| {
                    let modes = [
                        (KeyMode::Positional, "Positional"),
                        (KeyMode::Symbolic, "Symbolic"),
                    ];
                    crate::form::segmented(ui, &mut self.key_mode, &modes, focus)
                },
            );
        });

        let footer = "On macOS the function keys are brightness and volume unless \"use F1, F2, \
                      etc. as standard function keys\" is on, or you hold fn.";
        section(ui, Some("Keys"), Some(footer), focus, |rows| {
            // The keymap's own keys, which are not commands.
            let keymap = [
                ("Esc", "BREAK — stops a running BASIC program"),
                ("Home", "CLEAR"),
                (
                    "Backspace",
                    "left arrow, which the ROM treats as a destructive backspace",
                ),
                ("Tab", "left alone, so it can still move between fields"),
                (
                    "`",
                    "@, in positional mode, which has no key there otherwise",
                ),
                (
                    "Cmd+V / Ctrl+V",
                    "types what you copied into the machine, at the ROM's pace; what has no \
                     key on a Model I is left out",
                ),
            ];
            let keymap = keymap.map(|(key, means)| (key.to_owned(), means));
            // From the table the keys are read from, function keys included.
            let commands = crate::commands::Command::reference()
                .map(|c| (c.reference_keys().unwrap_or_default(), c.spec().does));
            key_list(rows.ui(), keymap.into_iter().chain(commands).collect());
        });
    }
}

/// The key reference: each key in a column as wide as the widest, at most two fifths of the
/// row, and what it does beside it, wrapping within the box. A grid kept every description on
/// one line, and the longest ran past the window's edge.
fn key_list(ui: &mut egui::Ui, keys: Vec<(String, &str)>) {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let widest = keys
        .iter()
        .map(|(key, _)| {
            let galley = ui
                .fonts(|f| f.layout_no_wrap(key.clone(), font.clone(), egui::Color32::PLACEHOLDER));
            galley.size().x
        })
        .fold(0.0, f32::max);
    let column = widest.min(ui.available_width() * 0.4);
    ui.spacing_mut().item_spacing.y = 4.0;
    for (key, means) in keys {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            let left = egui::Layout::left_to_right(egui::Align::TOP);
            ui.allocate_ui_with_layout(egui::vec2(column, 0.0), left, |ui| {
                ui.set_width(column);
                ui.add(egui::Label::new(egui::RichText::new(key).monospace()).wrap())
            });
            ui.add(egui::Label::new(means).wrap());
        });
    }
}

/// A folder's field and then its Browse…, in the room the row leaves after its label: the field
/// takes all of it but Browse…'s own width, measured, so the two end at the row's edge and are
/// read and tabbed through in that order. Named for a screen reader by the row's label, `said`.
fn folder_field(
    ui: &mut egui::Ui,
    value: &mut String,
    hint: &str,
    title: &str,
    said: &egui::Response,
) -> egui::Response {
    const BROWSE: &str = "Browse…";
    let text = egui::WidgetText::from(BROWSE);
    let galley = text.into_galley(ui, None, f32::INFINITY, egui::TextStyle::Button);
    let browse = galley.size().x + 2.0 * ui.spacing().button_padding.x;
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    ui.with_layout(layout, |ui| {
        // The field's width is its text's: its margin comes on top.
        let margin = egui::Margin::symmetric(4, 2);
        let width = ui.available_width() - browse - ui.spacing().item_spacing.x;
        let field = egui::TextEdit::singleline(value)
            .margin(margin)
            .desired_width(width - margin.sum().x)
            .hint_text(hint);
        let field = ui.add(field).labelled_by(said.id);
        if ui.button(BROWSE).clicked() {
            if let Some(p) = crate::widgets::pick_folder(title) {
                *value = p.display().to_string();
            }
        }
        field
    })
    .inner
}
