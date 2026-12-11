//! What the Storage pane holds: the cassette decks and the disk drives, and what each control does.
//! Free of the tab around it, so the panels can be drawn wherever the window puts them.

use super::*;
use crate::widgets::click;
use trs80_host::DiskView;

/// What the Storage panels keep: the paths typed for each deck and drive, where a recording goes,
/// the system picked to boot, and the two questions that wait for an answer.
pub(crate) struct Storage {
    /// Typed paths for the two decks, so a tape can be loaded without the command line.
    pub(crate) tape_path: [String; 2],
    /// The path each drive's Insert button reads, and the New button writes. Per drive,
    /// so typing one does not disturb another.
    pub(crate) disk_path: [String; 4],
    /// Where a recording is written, edited in the cassette panel: typed, or chosen with
    /// its Save as… dialog.
    pub(crate) record_to: String,
    /// Which catalogued operating system the Mount button would put in drive 0.
    pub(crate) pending_dos: Dos,
    /// A drive and a path that "New blank…" is about to format over, waiting for a yes.
    /// Inline rather than a modal, for the reason `confirm_restart` is: a modal over a
    /// live emulator swallows the keystrokes meant for the machine.
    pub(crate) blank_confirm: Option<(usize, std::path::PathBuf)>,
    /// A drive whose Discard was pressed, waiting for a yes: inline, as `blank_confirm` is.
    pub(crate) discard_confirm: Option<usize>,
}

impl Default for Storage {
    fn default() -> Self {
        Storage {
            tape_path: Default::default(),
            disk_path: Default::default(),
            record_to: "recording.cas".into(),
            pending_dos: Dos::default(),
            blank_confirm: None,
            discard_confirm: None,
        }
    }
}

/// The first deck that is both empty and reachable.
///
/// Deck 1 is selected by bit 0 of the Expansion Interface's latch at `37E4`, so a machine
/// without one has exactly one deck — and a tape in the second was a tape the machine
/// could not read, put there by a control that said it had worked.
/// Why "Mount in 0" cannot put a system disk in, when the machine has no drive 0 to take one.
pub(crate) fn mount_blocked(cfg: &trs80_core::MachineConfig) -> Option<&'static str> {
    (!cfg.has_drive(0)).then_some(
        "this machine has no drive 0: tick \"Floppy controller\" and drive 0 on the Machine \
         tab, then Apply",
    )
}

impl App {
    /// Decks, the record arm, and the speaker.
    ///
    /// Sound is off until asked for, because the machine's only audio is games
    /// toggling the cassette port and that is not always something you want to hear.
    /// The capture behind it runs regardless, so an agent sharing this machine can
    /// still ask what was played.
    pub(crate) fn cassette_panel(&mut self, ui: &mut egui::Ui) {
        let cas = self.session.view().cassette.clone();
        // Deck 1 is selected through the Expansion Interface. Without one the machine cannot
        // read it, as dropping a file and the media library already knew.
        let has_ei = self.session.view().config.ei.is_some();

        // Two decks *and* a "Save to" read as three ways to do one thing. They are two
        // directions: the decks are what the machine plays, the recording is what it
        // writes. Saying so is the fix — the controls were always right.
        crate::widgets::group(ui, "Decks — tapes the machine reads");
        for deck in 0..2usize {
            ui.horizontal_wrapped(|ui| {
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
                    ui.add_enabled(false, click("Insert").small())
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
                    crate::widgets::path_field_with(
                        ui,
                        &mut self.storage.tape_path[deck],
                        hint,
                        150.0,
                        tape,
                        crate::Focus::Never,
                    );
                    let path = &mut self.storage.tape_path[deck];
                    let here = std::path::PathBuf::from(path.trim());
                    let ready = !path.trim().is_empty() && here.is_file();
                    if ui
                        .add_enabled(ready, click("Insert").small())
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
                                self.storage.tape_path[deck].clear();
                                self.say(format!("tape in deck {deck} — {hint}"));
                            }
                            Err(e) => self.fail(format!("deck {deck}: {e}")),
                        }
                    }
                }
                if cas.decks[deck].is_some() {
                    if ui.add(click("Eject").small()).clicked() {
                        self.eject_tape(deck);
                    }
                    if ui.add(click("Rewind").small()).clicked() {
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

        crate::widgets::group(ui, "Recording — what the machine writes");
        ui.horizontal_wrapped(|ui| {
            let armed = cas.recording.is_some();
            if ui
                // A verb, like Eject, Rewind and Save beside it — "Recording" was the
                // one state label in a row of actions, so it read as a readout rather
                // than the button that stops the thing it names.
                .add(click(if armed { "Stop" } else { "Record" }).small())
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
        ui.horizontal_wrapped(|ui| {
            ui.label("Save to");
            ui.add(
                egui::TextEdit::singleline(&mut self.storage.record_to)
                    .desired_width(160.0)
                    .hint_text("recording.cas"),
            );
            // A typed path makes an accidental overwrite easy and silent. Say so before the
            // click rather than after it; there is nothing to undo afterwards.
            let exists = std::path::Path::new(&self.storage.record_to).exists();
            if exists {
                ui.colored_label(
                    crate::theme::warn(ui.visuals()),
                    "that file exists and will be overwritten",
                );
            }
            if ui.add(click("Save").small()).clicked() {
                self.save_recording(std::path::PathBuf::from(self.storage.record_to.trim()));
            }
            if ui
                .add(click("Save as…").small())
                .on_hover_text("choose where the recording goes: .cas, .cpt or .wav")
                .clicked()
            {
                let name = std::path::Path::new(self.storage.record_to.trim())
                    .file_name()
                    .map_or("recording.cas".into(), |n| n.to_string_lossy().into_owned());
                if let Some(path) = crate::widgets::save_file(
                    "Save the recording",
                    "Tape",
                    &["cas", "cpt", "wav"],
                    &name,
                    None,
                ) {
                    self.storage.record_to = path.display().to_string();
                    self.save_recording(path);
                }
            }
        });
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

    /// Take the tape out of `deck`. Shared by the Storage pane and the media window.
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

    /// The path field and its two buttons, shown under an empty drive.
    pub(crate) fn mount_row(&mut self, ui: &mut egui::Ui, drive: usize) {
        ui.horizontal_wrapped(|ui| {
            let disk = Pick::File {
                title: "Disk image",
                kind: "disk",
                exts: trs80_host::media::DISK_EXTENSIONS,
            };
            crate::widgets::path_field_with(
                ui,
                &mut self.storage.disk_path[drive],
                "path to a .dsk",
                180.0,
                disk,
                crate::Focus::Never,
            );
            let typed = self.storage.disk_path[drive].trim().to_string();
            let path = std::path::PathBuf::from(&typed);
            let exists = !typed.is_empty() && path.exists();

            if ui
                .add_enabled(exists, click("Insert"))
                .on_hover_text("put this image in the drive")
                .on_disabled_hover_text(missing_file(&typed, "a disk image"))
                .clicked()
            {
                self.insert_disk(drive, path.clone());
            }
            // This used to be enabled only for a typed path that did *not* exist, which
            // is a state no button in the window could produce: "Browse…" opens a file
            // chooser, and a file chooser only offers files that are there. So the one
            // route to a blank disk was to know that you had to type a name for a file
            // that does not exist — and the button spent the rest of its life greyed out
            // looking broken. It asks where to put the disk now, like every other
            // control in this window that makes a file.
            // What this drive gets, said before it is made: the drive's own tracks, and double
            // density when a doubler is fitted.
            let (layout, format) = trs80_host::disk::blank_for(
                &self.session.view().config,
                drive,
                std::path::Path::new("drive.dsk"),
            );
            let made = trs80_host::disk::blank_words(&layout, format);
            if ui
                .add(click("New blank…"))
                .on_hover_text(format!(
                    "format an empty {made} disk and insert it; a .dmk, .jv3 or .jv1 name \
                     picks that container instead"
                ))
                .clicked()
            {
                let suggested = if typed.is_empty() {
                    format!("drive{drive}.dsk")
                } else {
                    typed.clone()
                };
                let kinds = trs80_host::media::DISK_EXTENSIONS;
                if let Some(p) =
                    crate::widgets::save_file("New blank disk", "disk", kinds, &suggested, None)
                {
                    // The dialog asks about replacing a file it can see, but not every
                    // portal does, and a mistyped name over a system disk is not
                    // recoverable. `insert_blank` refuses an existing path unless forced;
                    // that refusal becomes this second button rather than an error.
                    if p.exists() {
                        self.storage.blank_confirm = Some((drive, p));
                    } else {
                        self.make_blank(drive, &p, false);
                    }
                }
            }
            // Said of a path that is not there. An orange "exists" was said of one that was,
            // which is the path working, and read as a warning.
            if !typed.is_empty() && !exists {
                ui.weak("no file there");
            }
        });

        if let Some((d, path)) = self
            .storage
            .blank_confirm
            .clone()
            .filter(|(d, _)| *d == drive)
        {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    crate::theme::warn(ui.visuals()),
                    format!("{} already exists", path.display()),
                );
                if ui
                    .add(click("Overwrite"))
                    .on_hover_text("format over it — whatever is in that file is gone")
                    .clicked()
                {
                    self.storage.blank_confirm = None;
                    self.make_blank(d, &path, true);
                }
                if ui.add(click("Cancel")).clicked() {
                    self.storage.blank_confirm = None;
                }
            });
        }
    }

    /// Format an empty disk at `path` and put it in the drive.
    pub(crate) fn make_blank(&mut self, drive: usize, path: &std::path::Path, force: bool) {
        let p = path.to_path_buf();
        match self.session.with(move |ctx| {
            // As this machine formats one, and in the container the name asks for. It was
            // always a 35-track single-density JV1, whatever the drive, the doubler or the name.
            let (layout, format) = trs80_host::disk::blank_for(ctx.machine.config(), drive, &p);
            ctx.disk
                .insert_blank(&mut ctx.machine, drive, &p, &layout, format, force)
                .map(|()| trs80_host::disk::blank_words(&layout, format))
        }) {
            Ok(made) => {
                self.storage.disk_path[drive] = path.display().to_string();
                self.say(format!(
                    "drive {drive}: blank {made} disk at {}",
                    path.display()
                ));
            }
            Err(e) => self.fail(e.to_string()),
        }
    }

    /// Take the disk out of `drive`, writing its changes back first, and say so. Shared by the
    /// Storage pane and the media window.
    pub(crate) fn eject_disk(&mut self, drive: usize) {
        match self.session.with(move |ctx| {
            let m = &mut ctx.machine;
            ctx.disk.eject(m, drive)
        }) {
            // "written back" alone never said the disk came out, so the one action the user
            // asked for went unconfirmed.
            Ok(true) => self.say(format!("drive {drive} ejected, changes written back")),
            Ok(false) => self.say(format!("drive {drive} ejected")),
            Err(e) => self.fail(format!("drive {drive}: {e}")),
        }
    }

    /// Write every modified disk back to the file it came from, without ejecting.
    ///
    /// Shared by the toolbar button and the Storage pane's, so the two cannot drift.
    pub(crate) fn flush_disks_now(&mut self) {
        let failed = self.session.with(|ctx| {
            let trs80_host::Ctx { disk, machine, .. } = ctx;
            disk.flush_failures(machine)
        });
        if failed.is_empty() {
            self.say("disks written back");
        } else {
            self.fail(failed.join("; "));
        }
    }

    /// The four drives, the head position, and what is waiting to be written back —
    /// plus, now, a way to put something in one.
    ///
    /// There is still no file picker, for the same reason there is none for tapes: the
    /// path is typed, as the debugger's addresses are. What has changed is that disks no
    /// longer arrive only from `--disk0` before the window opened, which meant a user who
    /// did not think about disks in advance had to close the window and start again.
    pub(crate) fn disk_panel(&mut self, ui: &mut egui::Ui, view: &MachineView, disk: &DiskView) {
        // The panel used to return here, so on a preset with no controller the whole
        // section was invisible — to exactly the person who most needed it. Say what is
        // missing and where the switch is instead.
        if !disk.fitted {
            ui.colored_label(crate::theme::warn(ui.visuals()), crate::text::NO_CONTROLLER);
            ui.small(crate::text::FIT_CONTROLLER);
            return;
        }
        // `DiskView` says what is *in* a drive, not which drives exist, so an empty one
        // used to be skipped entirely — a fitted controller with no disk rendered a
        // heading and a motor line with nothing between them. That is the newcomer's
        // worst moment: the machine polls the data register for ever waiting for a boot
        // sector, exactly as real hardware does, and the screen stays blank. The panel
        // said least at the moment it needed to say most.
        let fitted: Vec<bool> = view
            .config
            .ei
            .map(|e| e.disk.drives.iter().map(|d| d.present).collect())
            .unwrap_or_default();
        if disk.drives.iter().all(|d| d.is_none()) {
            ui.colored_label(crate::theme::warn(ui.visuals()), "no disk in any drive");
            ui.small(
                "The ROM waits for a boot sector for ever with drive 0 empty — that is \
                 what the real machine does. Mount something in drive 0 below, then \
                 press F5 to reset. Apply and restart works too, and now puts the disks \
                 back, but it is a whole new machine for the sake of a reset.",
            );
        }
        // Mounting a catalogued system, which is the shortest path from an empty machine
        // to a running one. Only drive 0, because that is the one the ROM boots from.
        // The window used to hard-code `from_env`, so `--disk-dir`'s equivalent did not
        // exist here at all: an image anywhere but $TRS80_DISK_DIR or ./disks was
        // unreachable without restarting the whole program.
        let library = {
            let base = trs80_host::DosLibrary::from_env();
            match self.disk_dir.trim() {
                "" => base,
                dir => base.with_dir(std::path::PathBuf::from(dir)),
            }
        };
        ui.horizontal_wrapped(|ui| {
            let shown = self.storage.pending_dos.name();
            let pending = &mut self.storage.pending_dos;
            crate::widgets::click_picker(ui, "Operating system", shown, |ui| {
                for dos in Dos::ALL {
                    let here = library.find(dos).is_some();
                    // Say which are actually here, so a disabled-looking choice is explained
                    // rather than mysterious.
                    let item = egui::Button::selectable(*pending == dos, dos_label(dos, here));
                    if ui.add(item.sense(egui::Sense::CLICK)).clicked() {
                        *pending = dos;
                    }
                }
            });
            let dos = self.storage.pending_dos;
            let found = library.find(dos);
            let blocked = mount_blocked(&self.session.view().config);
            let button = ui.add_enabled(found.is_some() && blocked.is_none(), click("Mount in 0"));
            let about = format!("{} — {}", dos.title(), dos.describe());
            if button
                .on_hover_text(about.as_str())
                .on_disabled_hover_text(blocked.unwrap_or(about.as_str()))
                .clicked()
            {
                if let Some(path) = found {
                    self.insert_disk(0, path);
                }
            }
        });
        if library.find(self.storage.pending_dos).is_none() {
            ui.small(dos_hint(self.storage.pending_dos, self.disk_dir.trim()));
        }
        ui.separator();

        for drive in 0..4usize {
            let Some(slot) = disk.drives[drive].clone() else {
                if fitted.get(drive).copied().unwrap_or(false) {
                    ui.label(format!("{drive}. (empty)"));
                    self.mount_row(ui, drive);
                }
                continue;
            };
            ui.horizontal_wrapped(|ui| {
                let (short, cut) = clipped(&slot.label, 16);
                let selected = disk.select & (1 << drive) != 0;
                // In words: a bare `*` said nothing about what it marked.
                let shown = ui.label(format!(
                    "{drive}. {short}  track {}{}",
                    slot.track,
                    if selected { "  in use" } else { "" }
                ));
                let mut tip = Vec::new();
                if cut {
                    tip.push(slot.label.clone());
                }
                if selected {
                    tip.push("in use: the drive the controller has selected now".to_string());
                }
                if !tip.is_empty() {
                    shown.on_hover_text(tip.join("\n"));
                }
                if ui
                    .add(click("Eject").small())
                    .on_hover_text("writes changes back to the file it came from")
                    .clicked()
                {
                    self.eject_disk(drive);
                }
                // `DiskHost::discard` has always existed and nothing called it, so the
                // window could only ever eject *through* a write-back — there was no way
                // to take a disk out and leave the file as it was. It asks first, and stands
                // apart from Eject: one click beside it lost every write, with no undo.
                if slot.dirty {
                    ui.add_space(12.0);
                    if ui
                        .add(click("Discard").small())
                        .on_hover_text("take the disk out and throw away what was written to it")
                        .clicked()
                    {
                        self.storage.discard_confirm = Some(drive);
                    }
                }
                let mut protect = slot.write_protect;
                // A switch draws no words of its own: in a form its row's label says what it
                // is, and here this does.
                ui.label("protect");
                if crate::form::switch(ui, &mut protect, "protect", crate::Focus::Never).changed() {
                    // Through the host, which keeps its record with the drive's and will not
                    // take protection off a file that cannot be written.
                    let set = self
                        .session
                        .with(move |ctx| ctx.disk.protect(&mut ctx.machine, drive, protect));
                    if let Err(e) = set {
                        self.fail(format!("drive {drive}: {e}"));
                    }
                }
                if slot.dirty {
                    ui.colored_label(crate::theme::warn(ui.visuals()), "unsaved changes");
                }
            });
            if self.storage.discard_confirm == Some(drive) {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        crate::theme::warn(ui.visuals()),
                        format!("Drive {drive}: throw away unsaved changes?"),
                    );
                    if ui
                        .add(click("Discard changes"))
                        .on_hover_text("take the disk out; the file stays as it was before them")
                        .clicked()
                    {
                        self.storage.discard_confirm = None;
                        self.session.with(move |ctx| {
                            let m = &mut ctx.machine;
                            ctx.disk.discard(m, drive)
                        });
                        self.say(format!("drive {drive} ejected, changes discarded"));
                    }
                    if ui.add(click("Cancel")).clicked() {
                        self.storage.discard_confirm = None;
                    }
                });
            }
        }
        // Three unlabelled words under a list of drives read as a setting nobody could
        // find the control for. It is instrumentation: name each field, say so, and put
        // it under its own heading at the end rather than trailing off the drives.
        crate::widgets::group(ui, "Controller");
        ui.small(crate::text::controller_readout(disk))
            .on_hover_text(
                "a live readout of the floppy controller, for when a disk misbehaves. \
             Nothing here is a setting.",
            );
    }
}

impl App {
    /// The Storage pane: two tiles, writing every disk back and the speaker, then a section each
    /// for the drives, the cassette decks, the printer and the RS-232 card, each folding to a
    /// line saying what it holds, and at its foot a link to where the drives and cards are
    /// fitted. It was Settings' Storage tab.
    pub(crate) fn storage_pane(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        use crate::window_state::Pane;
        let disk = self.session.with(|ctx| trs80_host::disk_view(ctx));
        self.storage_tiles(ui, view, &disk);
        ui.add_space(8.0);

        let (held, attention) = drives_summary(&disk);
        let attention = attention || self.storage.discard_confirm.is_some();
        self.section(ui, Pane::Storage, "Drives", &held, attention, |app, ui| {
            app.disk_panel(ui, view, &disk)
        });
        let cas = &view.cassette;
        let (decks, armed) = decks_summary(cas);
        self.section(ui, Pane::Storage, "Cassette", &decks, armed, |app, ui| {
            app.cassette_panel(ui)
        });
        let printed = printer_summary(view);
        self.section(ui, Pane::Storage, "Printer", &printed, false, |app, ui| {
            app.printer_panel(ui, view)
        });
        let serial = serial_summary(view);
        self.section(ui, Pane::Storage, "RS-232", &serial, false, |app, ui| {
            app.rs232_panel(ui, view)
        });
        let machine = crate::settings::window::Tab::Machine;
        self.pane_foot(ui, "Drives and cards, in Settings…", machine);
    }

    /// The tiles at the top of the Storage pane: Write back, while a disk holds changes, and the
    /// speaker, lit while it is on.
    fn storage_tiles(&mut self, ui: &mut egui::Ui, view: &MachineView, disk: &DiskView) {
        use crate::form::tile;
        use crate::icons::Icon;
        let dirty = disk.drives.iter().flatten().any(|d| d.dirty);
        let on = view.cassette.audio_on;
        let (write, speaker) = ui
            .horizontal(|ui| {
                let write = ui
                    .add_enabled_ui(dirty, |ui| {
                        tile(
                            ui,
                            Icon::DiskWrite,
                            "Write back",
                            false,
                            crate::Focus::Never,
                        )
                    })
                    .inner;
                // `flush_all` writes every drive back to the file it came from. It existed
                // and nothing in this window called it: the only way to save a disk was to
                // eject it, and closing the window merely warned — to stderr, which nobody
                // launching from an icon ever sees. The toolbar's Write is the same.
                crate::tip(
                    ui,
                    &write,
                    if dirty {
                        "save every disk with unsaved changes to the file it came from, \
                         without ejecting"
                    } else {
                        "no disk holds changes that are not in its file"
                    },
                );
                let speaker = tile(ui, Icon::Speaker, "Speaker", on, crate::Focus::Never);
                crate::tip(
                    ui,
                    &speaker,
                    "the machine's sound: games use the tape port for it. The capture behind \
                     it runs whether or not anything is listening, so a CSAVE can be heard \
                     while it is saved",
                );
                (write, speaker)
            })
            .inner;
        if write.clicked() {
            // The toolbar has a button for this too, and they share the body so the two
            // cannot report differently on the same failure.
            self.flush_disks_now();
        }
        if speaker.clicked() {
            self.set_audio(!on);
        }
    }
}

/// What the Drives section says while folded, and whether it should stay open: each drive
/// holding a disk, as "Drive 0 — LDOS.dsk, modified", that none does, or that there is no
/// controller; open while a disk holds changes not yet written back.
fn drives_summary(disk: &DiskView) -> (String, bool) {
    if !disk.fitted {
        return (String::from("no controller fitted"), false);
    }
    let held: Vec<String> = (disk.drives.iter().enumerate())
        .filter_map(|(n, slot)| {
            let slot = slot.as_ref()?;
            let modified = if slot.dirty { ", modified" } else { "" };
            Some(format!("Drive {n} — {}{modified}", slot.label))
        })
        .collect();
    let dirty = disk.drives.iter().flatten().any(|d| d.dirty);
    match held.is_empty() {
        true => (String::from("no disk in any drive"), dirty),
        false => (held.join(" · "), dirty),
    }
}

/// What the Cassette section says while folded, and whether it should stay open: the tapes in
/// the decks and whether a recording is armed; open while one is, since it is lost unless
/// saved.
fn decks_summary(cas: &trs80_host::CassetteView) -> (String, bool) {
    let mut held: Vec<String> = (cas.decks.iter().enumerate())
        .filter_map(|(n, deck)| {
            deck.as_ref()
                .map(|(label, _)| format!("Deck {n} — {label}"))
        })
        .collect();
    let armed = cas.recording.is_some();
    if armed {
        held.push(String::from("recording"));
    }
    match held.is_empty() {
        true => (String::from("no tape in"), armed),
        false => (held.join(" · "), armed),
    }
}

/// What the Printer section says while folded: how much was printed, or why nothing will be.
fn printer_summary(view: &MachineView) -> String {
    use crate::settings::model::Printer;
    match Printer::of(&view.config) {
        Printer::None => String::from("no printer card"),
        Printer::Fitted => String::from("not capturing"),
        Printer::Capturing => {
            trs80_host::printer::PrinterHost::held_line(view.printer.held, view.printer.dropped)
        }
    }
}

/// What the RS-232 section says while folded: what the card is plugged into and how much went
/// each way, or that there is no card.
fn serial_summary(view: &MachineView) -> String {
    if !view.config.ei.is_some_and(|e| e.rs232) {
        return String::from("no card");
    }
    let serial = &view.serial;
    match serial.endpoint {
        trs80_host::EndpointKind::None => String::from("nothing plugged in"),
        kind => format!(
            "{} · {} sent · {} received",
            kind.label(),
            serial.sent,
            serial.received
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit;

    /// A new blank disk follows the machine: double density in DMK with a doubler fitted, on
    /// the drive's own 40 tracks; and a `.jv3` name gets a JV3. It was always a 35-track
    /// single-density JV1, whatever the drive, the doubler or the name.
    #[test]
    fn a_new_blank_disk_follows_the_drive_and_the_doubler() {
        let mut cfg = trs80_core::MachineConfig::preset("ei-48k-doubler").unwrap();
        cfg.ei.as_mut().unwrap().disk.drives[0].tracks = 40;
        let mut app = crate::testkit::app(cfg, trs80_host::Speed::Paused);
        let s = crate::testkit::Scratch::new("blank");
        let dsk = s.0.join("dd.dsk");
        app.make_blank(0, &dsk, false);
        let (format, image) = trs80_disk::detect::parse(&std::fs::read(&dsk).unwrap()).unwrap();
        assert_eq!(format, trs80_disk::Format::Dmk);
        assert_eq!(image.tracks(), 40);
        // Track 0 stays single density on a double-density disk, so the boot ROM can read it.
        let track = image.track(1, 0).unwrap();
        assert_eq!(track.density(), trs80_disk::Density::Double);
        let jv3 = s.0.join("other.jv3");
        app.make_blank(1, &jv3, false);
        let (format, _) = trs80_disk::detect::parse(&std::fs::read(&jv3).unwrap()).unwrap();
        assert_eq!(format, trs80_disk::Format::Jv3);
        app.session.shutdown();
    }

    /// Discard asks first. It sat beside Eject as a small button of the same size, and one
    /// click threw away every write the session had made to the disk, with no undo.
    #[test]
    fn discarding_a_disk_asks_first() {
        use egui_kittest::kittest::Queryable;
        let dir = testkit::Scratch::new("discard");
        let disk = dir.disk("game.dsk");
        let mut app = testkit::app(trs80_core::MachineConfig::ei_48k_disk(), Speed::Paused);
        app.session.with(move |ctx| {
            ctx.disk.insert(&mut ctx.machine, 0, &disk).unwrap();
            let fdc = ctx.machine.fdc_mut().unwrap();
            fdc.drives[0].track_mut(0).unwrap().bytes[100] ^= 0xFF;
        });
        let mounted = |app: &App| {
            app.session
                .with(|ctx| ctx.machine.fdc().unwrap().drives[0].loaded())
        };
        std::thread::sleep(std::time::Duration::from_millis(50));

        let press = |app: &mut App, label: &str| {
            let view = (**app.session.view()).clone();
            let disk = app.session.with(|ctx| trs80_host::disk_view(ctx));
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(900.0, 600.0))
                .build_ui(|ui| app.disk_panel(ui, &view, &disk));
            harness.run();
            harness.get_by_label(label).click();
            harness.run();
        };
        press(&mut app, "Discard");
        assert!(mounted(&app), "one click threw the writes away");
        assert_eq!(app.storage.discard_confirm, Some(0));

        press(&mut app, "Cancel");
        assert!(mounted(&app));
        assert_eq!(app.storage.discard_confirm, None);

        press(&mut app, "Discard");
        press(&mut app, "Discard changes");
        assert!(
            !mounted(&app),
            "the confirmed discard did not take the disk out"
        );
        app.session.shutdown();
    }

    /// Deck 1 is offered only on a machine with an Expansion Interface, the only thing that
    /// can select it.
    ///
    /// The panel offered a path, Browse and Insert for both decks whatever the machine, and
    /// reported "tape in deck 1" for a tape the machine could never read. Dropping a file and
    /// the media library already kept to deck 0 without one.
    #[test]
    fn deck_one_needs_an_expansion_interface() {
        let browses = |config: trs80_core::MachineConfig| {
            let mut app = testkit::app(config, Speed::Paused);
            let (browse, said) = {
                let mut harness = egui_kittest::Harness::builder()
                    .with_size(egui::vec2(700.0, 500.0))
                    .build_ui(|ui| app.cassette_panel(ui));
                harness.run();
                let browse = testkit::labels(&harness, testkit::button)
                    .iter()
                    .filter(|l| l.starts_with("Browse"))
                    .count();
                (browse, testkit::text(&harness, testkit::any))
            };
            app.session.shutdown();
            (browse, said)
        };

        let (browse, said) = browses(trs80_core::MachineConfig::base_16k());
        assert_eq!(
            browse, 1,
            "deck 1 offered on a machine that cannot select it"
        );
        assert!(said.contains("needs an Expansion Interface"), "{said}");

        let (browse, said) = browses(trs80_core::MachineConfig::ei_48k());
        assert_eq!(browse, 2, "both decks, with an interface");
        assert!(!said.contains("needs an Expansion Interface"), "{said}");
    }

    /// "Mount in 0" is offered only where there is a drive 0, and says why not where there is
    /// none: it put the system disk into a drive the machine did not have.
    #[test]
    fn mount_in_0_needs_a_drive_0() {
        assert!(mount_blocked(&trs80_core::MachineConfig::base_16k()).is_some());
        let disk = trs80_core::MachineConfig::ei_48k_disk();
        assert_eq!(mount_blocked(&disk), None);
        let mut no_zero = disk;
        if let Some(ei) = &mut no_zero.ei {
            ei.disk.drives[0].present = false;
        }
        assert!(mount_blocked(&no_zero).is_some_and(|why| why.contains("drive 0")));
    }

    /// A greyed Insert says why when hovered: nothing typed, or no file at the path. It said
    /// nothing at all, and "exists" was drawn in warning orange beside a path that worked.
    #[test]
    fn a_greyed_insert_says_why() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let mut app = testkit::app(trs80_core::MachineConfig::ei_48k_disk(), Speed::Paused);
        app.storage.disk_path[1] = "/nowhere/game.dsk".into();
        let view = (**app.session.view()).clone();
        let disk = app.session.with(|ctx| trs80_host::disk_view(ctx));
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(800.0, 600.0))
            .build_ui(|ui| app.disk_panel(ui, &view, &disk));
        harness.ctx.style_mut(|s| s.interaction.tooltip_delay = 0.0);
        harness.run();
        harness.get_by_label("no file there");
        let inserts = harness.query_all_by_label("Insert").collect::<Vec<_>>();
        assert!(!inserts.is_empty());
        for insert in &inserts {
            assert!(insert.accesskit_node().is_disabled());
        }
        inserts[0].hover();
        harness.run();
        assert!(
            harness
                .query_by_label_contains("type or browse to a disk image first")
                .is_some()
                || harness
                    .query_by_label_contains("there is no file at")
                    .is_some(),
            "the greyed Insert's tooltip says why"
        );
        drop(harness);
        assert_eq!(
            missing_file("", "a disk image"),
            "type or browse to a disk image first"
        );
        assert_eq!(
            missing_file(" /x.dsk ", "a disk"),
            "there is no file at /x.dsk"
        );
        app.session.shutdown();
    }
}
