//! Loading a program into memory, and starting the machine at an address, and the sidebar's
//! Program pane that does both and keeps the saved states.

use super::*;
use crate::widgets::click;

/// What the Program pane keeps: the program to load and where to start it, the slot to save to and
/// what was mounted at each save, and the state file named.
pub(crate) struct Program {
    /// The program to load, and where to jump once it is in.
    pub(crate) program_path: String,
    pub(crate) run_from: String,
    /// The name the state controls act on.
    pub(crate) slot_name: String,
    pub(crate) state_path: String,
    /// What was mounted when each slot was saved, so a restore can say if it moved.
    pub(crate) slot_media: std::collections::BTreeMap<String, slots::Mounted>,
}

impl Default for Program {
    fn default() -> Self {
        Program {
            program_path: String::new(),
            run_from: String::new(),
            slot_name: "quick".into(),
            state_path: String::new(),
            slot_media: Default::default(),
        }
    }
}

impl App {
    /// Start the program in memory at `addr`, leaving it running. What went wrong comes back
    /// in words for people.
    pub(crate) fn start_at(&mut self, addr: &str) -> Result<(), String> {
        self.ask_agent(trs80_agent::Request::Trs80Run(Box::new(
            trs80_agent::RunReq {
                start: Some(addr.to_string()),
                ms: Some(0.0),
                echo: Some("none".into()),
                ..Default::default()
            },
        )))?;
        self.drawn = None;
        Ok(())
    }

    /// Put a program into the machine's memory.
    ///
    /// Everything goes through the same dispatcher an agent uses, so what the window
    /// means by "load" cannot drift from what `trs80 gui --load` and `trs80_file` mean.
    /// The agent is built per action and **rooted at the file's own directory**, with
    /// the bare filename passed in: `Root` refuses absolute paths, which is all a file
    /// dialog ever returns, and rooting it here is what lets an `.asm` reach the
    /// neighbours it `INCLUDE`s — `Options::include` is only wired up when a path was
    /// given, so reading the file here and passing `source` would have failed on an
    /// include with a missing-symbol error rather than a missing file.
    ///
    /// Answers where this program starts, when it loaded and names one.
    pub(crate) fn load_program(&mut self, path: &std::path::Path) -> Option<u16> {
        let Some(kind) = trs80_host::media::program_kind(path) else {
            self.fail(format!(
                "{}: not a program this machine can load. Source is .asm or .bas; a \
                 built program is .cmd",
                path.display()
            ));
            return None;
        };
        // Only a `.bas` needs the machine running: loading one types NEW first, through the
        // keyboard, so a paused machine would swallow it. An `.asm` or a `.cmd` is written
        // straight into memory and does not care. That distinction matters now that a
        // breakpoint parks the machine — refusing everything would mean hitting a breakpoint
        // silently broke the media library, with a message about something nobody did.
        if kind == "bas" && self.session.view().paused {
            self.fail("loading BASIC types NEW first, so the machine has to be running");
            return None;
        }
        let req = trs80_agent::FileReq {
            op: "load".into(),
            kind: Some(kind.into()),
            ..Default::default()
        };
        let outcome = trs80_agent::file_at(self.session.clone(), &self.roms, path, req);
        match outcome {
            Ok(reply) => {
                // A `.asm` or a `/CMD` reports where to start, which is the next thing
                // anyone wants; a `.bas` does not, because `RUN` is how you start one.
                let entry = reply.entry();
                if let Some(entry) = entry {
                    self.program.run_from = format!("{entry:04X}");
                }
                self.drawn = None;
                // The body alone: the header line is for a model, and in the one-line status bar
                // it was all anyone saw.
                let mut note = reply.body_text();
                // A source that was just assembled into the machine is the source you are
                // most likely to want to read next, so it goes into the editor too. Only a
                // source: a `.cmd` has nothing to show and a `.bas` is tokenised, not text.
                if kind == "asm" {
                    match self.editor_preload(path) {
                        Err(why) => {
                            note.push_str(" — ");
                            note.push_str(&why);
                        }
                        Ok(()) => self.editor_map_as_loaded(),
                    }
                }
                self.say(note);
                entry
            }
            Err(e) => {
                self.fail(e.for_people());
                None
            }
        }
    }

    /// Jump to an address and leave the machine running there.
    ///
    /// A jump, not a call: PC is set and `halted` cleared in the same mailbox turn as
    /// the run, nothing is pushed and nothing is restored. That is what `--start` does,
    /// and it is what a game loop needs.
    pub(crate) fn run_from_address(&mut self, addr: &str) {
        match self.start_at(addr) {
            Ok(()) => self.say(format!("started at {addr}")),
            Err(why) => self.fail(why),
        }
    }
}

impl App {
    /// The Program pane: what is in the machine's memory — a program to put there, where to
    /// start it, and the saved states — each a section that folds to a line saying what it
    /// holds. It was Settings' Program tab. It has no Settings tab of its own to link to.
    pub(crate) fn program_pane(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        use crate::window_state::Pane;
        let typed = self.program.program_path.trim();
        let chosen = match std::path::Path::new(typed).file_name() {
            Some(name) if !typed.is_empty() => name.to_string_lossy().into_owned(),
            _ => String::from("nothing chosen"),
        };
        self.section(
            ui,
            Pane::Program,
            "Load a program",
            &chosen,
            false,
            |app, ui| app.program_load(ui),
        );
        let from = match (self.program.run_from.trim(), view.halted) {
            ("", false) => String::from("no address"),
            ("", true) => String::from("no address · halted"),
            (at, false) => at.to_owned(),
            (at, true) => format!("{at} · halted"),
        };
        self.section(ui, Pane::Program, "Run from", &from, false, |app, ui| {
            app.program_run(ui, view)
        });
        // Asked of the machine once a frame, for the summary and the section both.
        let slots: Vec<String> = self
            .session
            .with(|ctx| ctx.checkpoints.keys().cloned().collect());
        let name = self.program.slot_name.trim();
        let held = match slots.len() {
            0 => format!("slot {name} · none saved"),
            n => format!("slot {name} · {n} in memory"),
        };
        self.section(
            ui,
            Pane::Program,
            "Saved states",
            &held,
            false,
            |app, ui| app.state_section(ui, &slots),
        );
    }

    /// A program to put in memory: its path, Load, and how each kind goes in.
    fn program_load(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let program = Pick::File {
                title: "Program",
                kind: "program",
                exts: &["cmd", "bas", "asm", "z80"],
            };
            let hint = "path to a .bas, .asm, .z80 or .cmd";
            let typed = &mut self.program.program_path;
            let never = crate::Focus::Never;
            crate::widgets::path_field_with(ui, typed, hint, 280.0, program, never);
            let path = std::path::PathBuf::from(self.program.program_path.trim());
            let ready = !self.program.program_path.trim().is_empty() && path.is_file();
            if ui
                .add_enabled(ready, click("Load"))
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
    }

    /// Where to start what is in memory: an address, Go, and whether the CPU has halted.
    fn program_run(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        ui.horizontal_wrapped(|ui| {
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
                .add_enabled(!addr.is_empty(), click("Go"))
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
    }

    /// Saved states, in two durabilities: Save State and Load State as tiles, with the slot they
    /// act on beside them, the slots in memory, and a file. `slots` are the names in memory.
    fn state_section(&mut self, ui: &mut egui::Ui, slots: &[String]) {
        use crate::form::tile;
        use crate::icons::Icon;
        let name = self.program.slot_name.trim().to_string();
        let named = !name.is_empty();
        let exists = slots.contains(&name);
        let never = crate::Focus::Never;
        let (save, load) = ui
            .horizontal(|ui| {
                let save = ui
                    .add_enabled_ui(named, |ui| {
                        tile(ui, Icon::StateSave, "Save State", false, never)
                    })
                    .inner;
                let said = if named {
                    "F6 — in memory, and gone when the emulator closes"
                } else {
                    "name the slot first"
                };
                crate::tip(ui, &save, said);
                let load = ui
                    .add_enabled_ui(named && exists, |ui| {
                        tile(ui, Icon::StateLoad, "Load State", false, never)
                    })
                    .inner;
                let said = match (named, exists) {
                    (true, true) => String::from("F7 — put back the state saved in that slot"),
                    (true, false) => format!("nothing is saved in slot {name} yet"),
                    (false, _) => String::from("name the slot first"),
                };
                crate::tip(ui, &load, &said);
                // The slot both tiles act on, beside them and nowhere else.
                ui.vertical(|ui| {
                    let label = ui.label("Slot");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.program.slot_name)
                            .desired_width(100.0)
                            .hint_text("quick"),
                    )
                    .labelled_by(label.id);
                });
                (save, load)
            })
            .inner;
        if save.clicked() {
            self.save_slot(&name);
        }
        if load.clicked() {
            self.load_slot_undoably(&name);
        }
        if slots.is_empty() {
            ui.small("No states saved yet. A slot is the undo you take before trying something.");
        } else {
            ui.small(format!("In memory: {}", slots.join(", ")));
        }

        ui.separator();
        ui.horizontal_wrapped(|ui| {
            // A phone's quick save from before 0.2.0 is a `.snap`: the same thing.
            let state = Pick::File {
                title: "Saved state",
                kind: "state",
                exts: &["state", "snap"],
            };
            crate::widgets::path_field_with(
                ui,
                &mut self.program.state_path,
                "path to a .state",
                240.0,
                state,
                crate::Focus::Never,
            );
            let typed = self.program.state_path.trim().to_string();
            let path = std::path::PathBuf::from(&typed);
            if ui
                .add_enabled(!typed.is_empty(), click("Save to file"))
                .on_disabled_hover_text("type or browse to a file first, or use Save as…")
                .clicked()
            {
                self.save_state_file(&path);
            }
            // Browse… offers only files that already exist, which is right for Load and no use
            // for naming a new one.
            if ui
                .add(click("Save as…").small())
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
                .add_enabled(path.is_file(), click("Load file"))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{self, said, Scratch};

    /// A source loaded from a file is mapped as the program it just put in the machine: the
    /// map is live, and a mark set on a line arms a breakpoint there at once. Both waited for
    /// the editor's own Load.
    #[test]
    fn a_loaded_source_is_mapped_as_loaded() {
        let mut app = crate::testkit::app(
            trs80_core::MachineConfig::base_16k(),
            trs80_host::Speed::Paused,
        );
        let s = crate::testkit::Scratch::new("asm-map");
        let src = s.0.join("prog.asm");
        std::fs::write(
            &src,
            "        ORG 7D00H\nSTART:  LD A,1\nAGAIN:  INC A\n        JR AGAIN\n        END START\n",
        )
        .unwrap();
        app.accept_file(src, false);
        assert_eq!(
            app.editor.breaks.state(),
            trs80_agent::asm::MapState::Live,
            "{}",
            crate::testkit::said(&app)
        );
        app.editor.breaks.toggle(3, &app.session);
        let armed = app.session.with(|ctx| ctx.machine.breakpoints.list());
        assert!(!armed.is_empty(), "the mark armed nothing");
        app.session.shutdown();
    }

    /// "Load and start" keeps what the load said and adds that it started: the start's line
    /// replaced the load's, and with it any warning the load had.
    #[test]
    fn load_and_start_keeps_what_the_load_said() {
        let dir = Scratch::new("load-and-keep");
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Unthrottled);
        let src = dir.0.join("prog.asm");
        std::fs::write(&src, "\tORG\t7D00h\nstart:\tJR\tstart\n\tEND\tstart\n").unwrap();
        app.load_program(&src);
        let loaded = said(&app);
        app.accept_file(src, true);
        // Added to the first line, the one the status bar shows: a load's reply runs to a
        // second, and what came after it was never seen.
        let now = said(&app);
        let first = now.lines().next().unwrap_or("");
        assert!(first.ends_with(" — started at 0x7D00"), "{now}");
        assert_eq!(now.replacen(" — started at 0x7D00", "", 1), loaded);
        app.session.shutdown();
    }
}
