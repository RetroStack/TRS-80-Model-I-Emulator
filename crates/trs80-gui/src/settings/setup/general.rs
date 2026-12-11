//! The General, Display and Input tabs: how the emulator behaves, rather than what
//! the machine is.

use super::*;

impl App {
    /// How the picture is drawn. None of it touches the machine.
    pub(super) fn setup_display_tab(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        crate::widgets::group(ui, "The picture");
        ui.checkbox(&mut self.scanlines, "Scanline gaps")
            .on_hover_text(
                "dim alternate raster lines, the way a photograph of the real tube looks",
            );
        ui.checkbox(&mut self.green, "Green phosphor")
            .on_hover_text("for anyone who had a monitor rather than a television");

        crate::widgets::group(ui, "What the machine is showing");
        ui.label(format!(
            "The machine is showing {}.",
            if view.wide {
                "32 columns"
            } else {
                "64 columns"
            }
        ));
        if self.chargen.has_alt() {
            ui.label(format!(
                "Character generator {} is selected.",
                if view.alt_charset { "B" } else { "A" }
            ));
        }
        ui.small(
            "Which generator is fitted, and whether the machine can switch, is on the Video tab.",
        );

        crate::widgets::group(ui, "The window");
        ui.checkbox(&mut self.integer_scale, "Crisp scaling")
            .on_hover_text(
                "a whole number of host pixels per dot. Sharper, at the cost of a border when the window is not a multiple of the raster.",
            );
        // Reads the window's own state rather than a remembered flag, so it still says
        // the right thing after the green button or the window menu has been used.
        let full = crate::is_fullscreen(ui.ctx());
        if ui
            .button(if full {
                "Leave full screen"
            } else {
                "Full screen"
            })
            .on_hover_text(
                "Settings closes first: macOS gives a full-screen window a Space of its own. \
                 The toolbar's Full leaves it; Esc is BREAK.",
            )
            .clicked()
        {
            // Closed first, rather than left on the other Space out of reach.
            if !full {
                self.show_setup = false;
            }
            crate::set_fullscreen(ui.ctx(), !full);
        }

        crate::widgets::group(ui, "Capture");
        if ui
            .button("Save screenshot…")
            .on_hover_text("the machine's screen as a PNG, at four pixels per dot")
            .clicked()
        {
            self.save_screenshot();
        }
    }

    /// The emulator's own settings, rather than the emulated machine's.
    ///
    /// A tab of its own because what it saves spans every other one — the machine, the
    /// folders, the picture, the sound and what is loaded — so filing it under any single
    /// tab would describe only a fraction of what the tick does.
    pub(super) fn setup_general_tab(&mut self, ui: &mut egui::Ui) {
        let save_to = self.save_to.clone();

        // Both things that happen on the way out, under one heading. They were a tab
        // apart — settings here, disks on Storage — which is two answers to one
        // question, and saying "when the window closes" twice is the same fault again.
        crate::widgets::group(ui, "When the window closes");
        if save_to.is_some() {
            ui.checkbox(&mut self.save_on_exit, "Save these settings")
                .on_hover_text(
                    "the machine, the folders, the picture, the sound and what is \
                     loaded. A command-line flag always beats the file.",
                );
        }
        ui.checkbox(
            &mut self.write_back_on_exit,
            "Write disks with unsaved changes back to their files",
        )
        .on_hover_text(
            "the same write-back the Storage tab's button does, run on the way out — \
             this is what --save-disks does on the command line",
        );

        crate::widgets::group(ui, "Folders");
        // Both of them, because they are the same kind of thing and are saved together.
        // The disk one lived on Storage; the media one was only ever in the F8 window,
        // so the setup window never mentioned it at all.
        crate::widgets::folder_row(
            ui,
            "Disk images",
            &mut self.disk_dir,
            "$TRS80_DISK_DIR, then ./disks",
            "searched first, the same order --disk-dir uses",
        );
        crate::widgets::folder_row(
            ui,
            "Media",
            &mut self.library_window.media_dir,
            crate::library::MEDIA_FOLDERS,
            "the tapes, disks and programs the Media library (F8) lists — --media-dir",
        );

        crate::widgets::group(ui, "Saved settings");
        let Some(path) = save_to else {
            // Nothing to offer rather than a tick that would do nothing: a run started
            // with --no-config, the courtesy window over `trs80 mcp`, or a run whose
            // settings file could not be read owns no file. The last used to be told to
            // drop a --no-config it never passed; this window cannot tell which it is.
            match &self.not_saving {
                Some(why) => ui.small(format!(
                    "Settings are not being saved this run: {why}. Name a file with --config \
                     to keep them."
                )),
                None => ui.small(
                    "Settings are not being saved this run: it was started with --no-config, \
                     it is the window beside trs80 mcp, or the settings file here could not \
                     be read. Name a file with --config to keep them.",
                ),
            };
            self.setup_about_section(ui);
            return;
        };
        let shown = path.display().to_string();
        let pressed = ui
            .button("Save settings now")
            .on_hover_text(format!(
                "write {shown} without waiting for the window to close"
            ))
            .clicked();
        if pressed {
            self.save_settings_now();
        }
        // On its own line rather than only in a tooltip: a tab about a file should say
        // which file, and the answer is the directory the emulator was started from,
        // which is not otherwise visible from in here.
        ui.add_space(4.0);
        ui.small(format!("Written to {shown}"));
        ui.small("A command-line flag always beats what is saved here.");
        self.setup_about_section(ui);
    }

    /// Last on the tab, after everything that can be changed.
    pub(super) fn setup_about_section(&mut self, ui: &mut egui::Ui) {
        crate::widgets::group(ui, "About");
        self.about_group(ui);
    }

    /// How the host keyboard reaches the matrix.
    pub(super) fn setup_input_tab(&mut self, ui: &mut egui::Ui) {
        crate::widgets::group(ui, "How typing reaches the machine");
        ui.radio_value(
            &mut self.key_mode,
            KeyMode::Symbolic,
            "Symbolic (comfortable)",
        )
        .on_hover_text("the character you typed, wherever it is on your keyboard");
        ui.radio_value(
            &mut self.key_mode,
            KeyMode::Positional,
            "Positional (for games)",
        )
        .on_hover_text(
            "the matrix key in the same place, for a game that reads the matrix directly",
        );

        crate::widgets::group(ui, "Keys");
        // These were two `ui.small` lines at the bottom of a scroll, so they vanished
        // with the panel that carried them.
        egui::Grid::new("keys")
            .num_columns(2)
            .spacing([16.0, 4.0])
            .show(ui, |ui| {
                for (key, means) in [
                    ("Esc", "BREAK — stops a running BASIC program"),
                    ("Home", "CLEAR"),
                    (
                        "Backspace",
                        "left arrow, which the ROM treats as a destructive backspace",
                    ),
                    ("Tab", "left alone, so it can still move focus"),
                    (
                        "`",
                        "@, in positional mode, which has no key there otherwise",
                    ),
                    (
                        "F1 – F4",
                        "quarter speed, authentic, four times, unthrottled",
                    ),
                    ("F5", "RESET button — a warm start, not a power cycle"),
                    (
                        "F6 / F7",
                        "save and restore the state slot named on the Program tab",
                    ),
                    ("F8", "media library"),
                    ("F9", "debugger"),
                    ("F10", "this window"),
                    ("F12", "assembler"),
                    ("Shift+F12", "the assembler's Chat tab"),
                    (
                        "Cmd+V / Ctrl+V",
                        "types what you copied into the machine, at the ROM's pace; what has \
                         no key on a Model I is left out",
                    ),
                ] {
                    ui.monospace(key);
                    ui.label(means);
                    ui.end_row();
                }
                // From the table the keys are read from, so the list cannot drift from them.
                for c in crate::commands::Command::listed() {
                    ui.monospace(c.both_key_texts().unwrap_or_default());
                    ui.label(c.spec().does);
                    ui.end_row();
                }
            });
        ui.small(
            "On macOS the function keys are brightness and volume unless \"use F1, F2, \
             etc. as standard function keys\" is on, or you hold fn.",
        );
    }
}
