//! What the Storage tab holds: the cassette decks and the disk drives, and what each control does.
//! Free of the tab around it, so the panels can be drawn wherever the window puts them.

use super::*;

impl App {
    /// Decks, the record arm, and the speaker.
    ///
    /// Sound is off until asked for, because the machine's only audio is games
    /// toggling the cassette port and that is not always something you want to hear.
    /// The capture behind it runs regardless, so an agent sharing this machine can
    /// still ask what was played.
    pub(crate) fn cassette_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Cassette");
        let cas = self.session.view().cassette.clone();
        // Deck 1 is selected through the Expansion Interface. Without one the machine cannot
        // read it, as dropping a file and the media library already knew.
        let has_ei = self.session.view().config.ei.is_some();

        // Two decks *and* a "Save to" read as three ways to do one thing. They are two
        // directions: the decks are what the machine plays, the recording is what it
        // writes. Saying so is the fix — the controls were always right.
        App::group(ui, "Decks — tapes the machine reads");
        for deck in 0..2usize {
            ui.horizontal(|ui| {
                match &cas.decks[deck] {
                    Some((name, pos)) => {
                        let (short, cut) = clipped(name, 16);
                        let shown = ui.label(format!("{}  {short}  {pos:.1}s", deck_name(deck)));
                        if cut {
                            shown.on_hover_text(name.as_str());
                        }
                    }
                    None => {
                        ui.label(format!("{}  (empty)", deck_name(deck)));
                    }
                }
                if cas.decks[deck].is_none() && deck == 1 && !has_ei {
                    ui.label("needs an Expansion Interface (fit one on the Machine tab)");
                    ui.add_enabled(false, egui::Button::new("Insert").small())
                        .on_disabled_hover_text(
                        "deck 1 is on the Expansion Interface, which this machine does not have",
                    );
                } else if cas.decks[deck].is_none() {
                    // There has never been a way to put a tape in from the window:
                    // Eject and Rewind sat here for something only `--tape` could load.
                    let tape = Pick::File {
                        title: "Cassette image",
                        kind: "tape",
                        exts: &["cas", "cpt", "wav"],
                    };
                    let hint = "path to a .cas, .cpt or .wav";
                    App::path_field(ui, &mut self.tape_path[deck], hint, 150.0, tape);
                    let path = &mut self.tape_path[deck];
                    let here = std::path::PathBuf::from(path.trim());
                    let ready = !path.trim().is_empty() && here.is_file();
                    if ui
                        .add_enabled(ready, egui::Button::new("Insert").small())
                        .on_hover_text(".cas, .cpt or .wav — the format is read from the name")
                        .on_disabled_hover_text(missing_file(path.trim(), "a .cas, .cpt or .wav"))
                        .clicked()
                    {
                        let hint = trs80_host::media::tape_hint(&here);
                        let outcome = self
                            .session
                            .with(move |ctx| ctx.tape.insert(&mut ctx.machine, deck, &here));
                        match outcome {
                            Ok(()) => {
                                self.tape_path[deck].clear();
                                self.say(format!("tape in deck {deck} — {hint}"));
                            }
                            Err(e) => self.fail(format!("deck {deck}: {e}")),
                        }
                    }
                }
                if cas.decks[deck].is_some() {
                    if ui.small_button("Eject").clicked() {
                        self.eject_tape(deck);
                    }
                    if ui.small_button("Rewind").clicked() {
                        self.rewind_tape(deck);
                    }
                }
            });
        }

        ui.small(if cas.motor {
            "cassette motor: running"
        } else {
            "cassette motor: stopped"
        })
        .on_hover_text("a readout of the machine, not a setting: CLOAD and CSAVE start it");

        App::group(ui, "Recording — what the machine writes");
        ui.horizontal(|ui| {
            let armed = cas.recording.is_some();
            if ui
                // A verb, like Eject, Rewind and Save beside it — "Recording" was the
                // one state label in a row of actions, so it read as a readout rather
                // than the button that stops the thing it names.
                .small_button(if armed { "Stop" } else { "Record" })
                .clicked()
            {
                self.session.with(move |ctx| {
                    if armed {
                        ctx.tape.disarm();
                    } else {
                        let now = ctx.machine.cycles();
                        ctx.tape.arm(0, now);
                    }
                });
            }
        });
        if cas.dropped > 0 {
            ui.colored_label(
                crate::theme::warn(ui.visuals()),
                crate::text::transitions_lost(cas.dropped),
            );
        }
        // Arming a capture with no way to write it out left the recording reachable only
        // from outside this window: eject discards it, and the warning above described a
        // failure the user could not act on. The path can be typed, or chosen with Save as…,
        // which is the one way to put it somewhere other than the folder the program was
        // started in: a launch from an icon does not choose that folder.
        ui.horizontal(|ui| {
            ui.label("Save to");
            ui.add(
                egui::TextEdit::singleline(&mut self.record_to)
                    .desired_width(160.0)
                    .hint_text("recording.cas"),
            );
            // A typed path makes an accidental overwrite easy and silent. Say so before the
            // click rather than after it; there is nothing to undo afterwards.
            let exists = std::path::Path::new(&self.record_to).exists();
            if exists {
                ui.colored_label(
                    crate::theme::warn(ui.visuals()),
                    "that file exists and will be overwritten",
                );
            }
            if ui.small_button("Save").clicked() {
                self.save_recording(std::path::PathBuf::from(self.record_to.trim()));
            }
            if ui
                .small_button("Save as…")
                .on_hover_text("choose where the recording goes: .cas, .cpt or .wav")
                .clicked()
            {
                let name = std::path::Path::new(self.record_to.trim())
                    .file_name()
                    .map_or("recording.cas".into(), |n| n.to_string_lossy().into_owned());
                if let Some(path) =
                    App::browse_new("Save the recording", "Tape", &["cas", "cpt", "wav"], &name)
                {
                    self.record_to = path.display().to_string();
                    self.save_recording(path);
                }
            }
        });

        App::group(ui, "Sound");
        let mut on = cas.audio_on;
        if ui
            .checkbox(&mut on, "Speaker (games use the tape port for sound)")
            .on_hover_text(
                "independent of the recording above: the capture runs whether or not \
                 anything is listening, so you can hear a CSAVE while you save it",
            )
            .changed()
        {
            self.set_audio(on);
        }
    }

    /// Write the recording to `path` and say where, whole: a bare `recording.cas` said
    /// nothing about which folder it had gone to.
    pub(crate) fn save_recording(&mut self, path: PathBuf) {
        let to = path.clone();
        match self.session.with(move |ctx| ctx.tape.save(&to)) {
            Ok(n) => {
                let whole = std::fs::canonicalize(&path)
                    .or_else(|_| std::path::absolute(&path))
                    .unwrap_or(path);
                self.say(format!("wrote {n} bytes to {}", whole.display()));
            }
            Err(e) => self.fail(e.to_string()),
        }
    }

    /// Take the tape out of `deck`. Shared by the Storage tab and the media window.
    pub(crate) fn eject_tape(&mut self, deck: usize) {
        self.session.with(move |ctx| {
            let m = &mut ctx.machine;
            ctx.tape.eject(m, deck);
        });
    }

    /// Wind the tape in `deck` back to its start. Shared as [`eject_tape`](Self::eject_tape) is.
    pub(crate) fn rewind_tape(&mut self, deck: usize) {
        self.session.with(move |ctx| ctx.machine.rewind_tape(deck));
    }

    /// Attach or mute the audio device, opening one on first use.
    #[cfg(feature = "audio")]
    pub(crate) fn set_audio(&mut self, on: bool) {
        if !on {
            self.session.with(|ctx| ctx.set_muted(true));
            return;
        }
        match trs80_audio::open() {
            Ok(sink) => self.session.with(move |ctx| {
                ctx.set_audio(Some(sink));
                ctx.set_muted(false);
            }),
            Err(e) => self.fail(format!("no audio: {e}")),
        }
    }

    /// Without the `audio` feature there is no device to attach, only the capture the
    /// tape recorder and the agent's tone summary already run on.
    #[cfg(not(feature = "audio"))]
    pub(crate) fn set_audio(&mut self, _on: bool) {
        self.fail("built without audio support");
    }
}
