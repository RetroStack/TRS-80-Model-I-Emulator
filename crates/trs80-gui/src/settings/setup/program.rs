//! The Storage and Program tabs: what is done to the machine now, its media, the
//! program to load and the saved states.

use super::*;

impl App {
    /// Drives and decks: the things you change while the machine is running.
    ///
    /// They are in this window rather than the main one only because there is room for
    /// them here. Nothing on this tab needs a restart, which is why it has no `●` marks
    /// and takes no part in the footer's change list.
    pub(super) fn setup_storage_tab(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        self.disk_panel(ui, view);

        // These two sat between the Disk and Cassette headings under no heading of
        // their own, which made them read as a tail of the drive list.
        // The tick that used to share this group is on the General tab now.
        crate::widgets::group(ui, "Saving disks");
        ui.horizontal(|ui| {
            // `flush_all` writes every drive back to the file it came from. It existed
            // and nothing in this window called it: the only way to save a disk was to
            // eject it, and closing the window merely warned — to stderr, which nobody
            // launching from an icon ever sees.
            if ui
                .button("Write all disks back")
                .on_hover_text(
                    "save every disk with unsaved changes to the file it came from, \
                     without ejecting",
                )
                .clicked()
            {
                // The toolbar has a button for this too, and they share the body so the
                // two cannot report differently on the same failure.
                self.flush_disks_now();
            }
            // You were right that this wants to be a checkmark — but it wants to be
            // both. "Save now" is a real thing to want in the middle of a session, and
            // "do not lose my work when I quit" is a different one. Until this box
            // existed the second was answered by a line on stderr that nobody launching
            // from an icon ever sees.
        });
        // The "…and when the window closes" tick that used to sit beside that button is
        // on General now, next to the other thing that happens when the window closes.
        // The folder these images are looked for in is there too, beside the media one.

        ui.separator();
        self.cassette_panel(ui);

        ui.separator();
        self.printer_panel(ui, view);

        ui.separator();
        self.rs232_panel(ui, view);
    }

    /// What is in the machine's memory: a program to put there, and the state of it.
    ///
    /// Nothing here needs a restart, so it takes no part in the footer's change list.
    pub(super) fn setup_program_tab(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        crate::widgets::group(ui, "Load a program");
        ui.horizontal(|ui| {
            let program = Pick::File {
                title: "Program",
                kind: "program",
                exts: &["cmd", "bas", "asm", "z80"],
            };
            let hint = "path to a .bas, .asm, .z80 or .cmd";
            crate::widgets::path_field(ui, &mut self.program.program_path, hint, 280.0, program);
            let path = std::path::PathBuf::from(self.program.program_path.trim());
            let ready = !self.program.program_path.trim().is_empty() && path.is_file();
            if ui
                .add_enabled(ready, egui::Button::new("Load"))
                .on_hover_text(
                    "straight into memory, through the same loader --load and an \
                     agent use",
                )
                .on_disabled_hover_text(crate::missing_file(
                    &self.program.program_path,
                    "a program",
                ))
                .clicked()
            {
                self.load_program(&path);
            }
        });
        ui.small(
            "A .bas is tokenised and injected, which needs the machine at READY and \
             costs no typing time. A .asm is assembled, and can INCLUDE its neighbours. \
             A .cmd is the container the assembler writes, loaded at the addresses it \
             carries.",
        );

        ui.separator();
        ui.horizontal(|ui| {
            let label = ui.label("Run from");
            ui.add(
                egui::TextEdit::singleline(&mut self.program.run_from)
                    .desired_width(80.0)
                    .hint_text("7D00"),
            )
            .labelled_by(label.id);
            crate::addr::unread_mark(ui, &self.program.run_from);
            let addr = self.program.run_from.trim().to_string();
            if ui
                .add_enabled(!addr.is_empty(), egui::Button::new("Go"))
                .on_disabled_hover_text("type an address first, as in 7D00")
                .on_hover_text(
                    "a jump, not a call: nothing is pushed and nothing is restored, so \
                     the program is left running",
                )
                .clicked()
            {
                match crate::addr::run_from(&addr) {
                    Ok(addr) => self.run_from_address(&addr),
                    Err(why) => self.fail(why),
                }
            }
            if view.halted {
                ui.colored_label(crate::theme::warn(ui.visuals()), "HALTED");
            }
        });
        ui.small("Filled in for you by a .asm or .cmd that carries an entry point. A BASIC program is started by typing RUN.");

        self.setup_state_section(ui);
    }

    /// Saved states, in two durabilities.
    pub(super) fn setup_state_section(&mut self, ui: &mut egui::Ui) {
        crate::widgets::group(ui, "Saved states");
        ui.horizontal(|ui| {
            let label = ui.label("Slot");
            ui.add(
                egui::TextEdit::singleline(&mut self.program.slot_name)
                    .desired_width(100.0)
                    .hint_text("quick"),
            )
            .labelled_by(label.id);
            let name = self.program.slot_name.trim().to_string();
            let named = !name.is_empty();
            if ui
                .add_enabled(named, egui::Button::new("Save State"))
                .on_hover_text("F6 — in memory, and gone when the emulator closes")
                .on_disabled_hover_text("name the slot first")
                .clicked()
            {
                self.save_slot(&name);
            }
            let wanted = name.clone();
            let exists = self
                .session
                .with(move |ctx| ctx.checkpoints.contains_key(&wanted));
            if ui
                .add_enabled(named && exists, egui::Button::new("Load State"))
                .on_hover_text("F7 — put back the state saved in that slot")
                .on_disabled_hover_text(if named {
                    format!("nothing is saved in slot {name} yet")
                } else {
                    String::from("name the slot first")
                })
                .clicked()
            {
                self.load_slot_undoably(&name);
            }
        });
        let slots: Vec<String> = self
            .session
            .with(|ctx| ctx.checkpoints.keys().cloned().collect());
        if slots.is_empty() {
            ui.small("No states saved yet. A slot is the undo you take before trying something.");
        } else {
            ui.small(format!("In memory: {}", slots.join(", ")));
        }

        ui.separator();
        ui.horizontal(|ui| {
            // A phone's quick save from before 0.2.0 is a `.snap`: the same thing.
            let state = Pick::File {
                title: "Saved state",
                kind: "state",
                exts: &["state", "snap"],
            };
            crate::widgets::path_field(
                ui,
                &mut self.program.state_path,
                "path to a .state",
                240.0,
                state,
            );
            let typed = self.program.state_path.trim().to_string();
            let path = std::path::PathBuf::from(&typed);
            if ui
                .add_enabled(!typed.is_empty(), egui::Button::new("Save to file"))
                .on_disabled_hover_text("type or browse to a file first, or use Save as…")
                .clicked()
            {
                self.save_state_file(&path);
            }
            // Browse… offers only files that already exist, which is right for Load and no use
            // for naming a new one.
            if ui
                .small_button("Save as…")
                .on_hover_text("choose a new file to write the machine's state to")
                .clicked()
            {
                if let Some(p) = crate::widgets::save_file(
                    "Save the machine's state",
                    "state",
                    &["state"],
                    "machine.state",
                    None,
                ) {
                    self.program.state_path = p.display().to_string();
                    self.save_state_file(&p);
                }
            }
            if ui
                .add_enabled(path.is_file(), egui::Button::new("Load file"))
                .on_disabled_hover_text(crate::missing_file(&typed, "a .state file"))
                .clicked()
            {
                self.load_state_file(&path);
            }
        });
        ui.small(
            "A file outlives the run. It records the machine it was taken on, so it \
             will not load into a different one — changing RAM, the Expansion Interface \
             or a ROM makes an old state unusable, and so can another version of the \
             emulator.",
        );
    }
}
