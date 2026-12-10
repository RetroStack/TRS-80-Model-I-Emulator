//! Carrying out what the Setup window decides: rebuilding the machine with its media put back,
//! and writing the settings file.
//!
//! The decisions are pure and live beside this: [`trs80_host::restart`] works out what a restart
//! keeps, and [`super::saved`] what the settings file holds. This is the half that drives them from
//! the window, and it sat in `lib.rs` between panels that have nothing to do with it (STR-17).

use crate::{read_chargen, settings, App, Request};
use std::path::PathBuf;
use trs80_core::{CharGen, Machine, Roms};
use trs80_host::restart::RestartPlan;

impl App {
    /// The ROM images a restart should use: the system ROM this window was started
    /// with, and whatever character generators the pickers name.
    pub(crate) fn rebuild_roms(&self) -> Result<Roms, String> {
        use settings::model::CharSource;
        let charset = match &self.model.pending().charset {
            CharSource::Builtin(c) => c.bytes().to_vec(),
            CharSource::File(p) => read_chargen(p)?,
            CharSource::AsStarted | CharSource::Empty => self.started_roms.charset.clone(),
        };
        let mut roms = Roms {
            system: self.started_roms.system.clone(),
            charset,
            charset_alt: None,
        };
        // The second socket, which nothing could fill from the window before.
        let alt = match &self.model.pending().charset_b {
            CharSource::Builtin(c) => Some(c.bytes().to_vec()),
            CharSource::File(p) => Some(read_chargen(p)?),
            CharSource::Empty => None,
            CharSource::AsStarted => self.started_roms.charset_alt.clone(),
        };
        if let Some(bytes) = alt {
            roms = roms.with_alt_charset(&bytes);
        }
        Ok(roms)
    }

    /// What the panel asked for, carried out after every panel has drawn.
    ///
    /// A restart used to run inside the paint closure, three `match`es deep, which is why
    /// its failure paths were easy to get wrong and why it could not be given a
    /// confirmation step without tangling the two. The panel now only ever *sets* this.
    pub(crate) fn take_request(&mut self) {
        let Some(request) = self.request.take() else {
            return;
        };
        match request {
            Request::Restart { flush } => self.apply_pending(flush),
        }
    }

    /// Rebuild the machine, and put back what was in it.
    ///
    /// The media lives on the machine, so swapping it empties every drive and deck. The
    /// paths survive on the host side, so most of it can go back — `RestartPlan` works
    /// out which, before anything is torn down.
    pub(crate) fn apply_pending(&mut self, flush: bool) {
        let roms = match self.rebuild_roms() {
            Ok(r) => r,
            Err(e) => return self.fail(e),
        };
        if let Err(e) = self.model.can_apply() {
            return self.fail(e.to_string());
        }
        let plan = self.restart_plan();

        if flush {
            // `flush_all` reports per drive rather than failing as a whole, because one
            // unwritable image should not stop the other three from being saved. But a
            // restart discards whatever did not get written, so any failure here stops
            // the restart rather than being reported after the disk is gone.
            let failed: Vec<String> = self.session.with(|ctx| {
                let trs80_host::Ctx { disk, machine, .. } = ctx;
                disk.flush_all(machine)
                    .into_iter()
                    .filter_map(|(n, r)| r.err().map(|e| format!("drive {n}: {e}")))
                    .collect()
            });
            if !failed.is_empty() {
                return self.fail(format!("nothing was restarted — {}", failed.join("; ")));
            }
        }

        // Read the images *before* the swap. `session.with` runs on the machine thread,
        // and re-reading four floppies inside it would stop emulation for the length of
        // four file reads.
        let disks: Vec<(usize, PathBuf)> = plan.remount_disks.clone();
        let tapes: Vec<(usize, PathBuf)> = plan.remount_tapes.clone();

        let cfg = self.model.config().clone();
        // Taken up as the running set only once the machine is built from them: a restart
        // that fails leaves the old machine, and with it the old images, running.
        let running = roms.clone();

        // One closure, because the ROM probes the controller for a boot sector about
        // 151,000 T-states in and an unthrottled machine is past that in well under a
        // millisecond. A second mailbox turn to put the disks back would be too late.
        let outcome = self.session.with(move |ctx| {
            let m = Machine::new(cfg, roms).map_err(|e| e.to_string())?;
            // Each drive's protect tick, to put back with its disk: read from the file again,
            // a disk came up as the file says, and a tick set by hand was lost.
            let protected: [bool; 4] = std::array::from_fn(|n| ctx.disk.drives[n].write_protect);
            ctx.machine = m;
            // The new machine holds nothing, so neither do the records of what is in it until
            // something is put back. Only the remounts used to be touched, and a disk in a
            // drive that had gone stayed "in" it: saved into `[loaded]`, and the next launch
            // fitted the removed controller back to hold it.
            ctx.disk.drives = Default::default();
            ctx.tape.decks = Default::default();
            // Each failure with its drive or deck, and the host's reason, which names the file.
            // Only a count of them was kept, so a moved disk read as a quiet success.
            let mut back = 0;
            let mut lost = Vec::new();
            for (n, path) in &disks {
                match ctx.disk.insert(&mut ctx.machine, *n, path) {
                    Ok(()) => {
                        // Refused only for a file that cannot be written, which stays
                        // protected as it should.
                        let _ = ctx.disk.protect(&mut ctx.machine, *n, protected[*n]);
                        back += 1;
                    }
                    Err(e) => lost.push(format!("drive {n}: {e}")),
                }
            }
            for (n, path) in &tapes {
                match ctx.tape.insert(&mut ctx.machine, *n, path) {
                    Ok(_) => back += 1,
                    Err(e) => lost.push(format!("deck {n}: {e}")),
                }
            }
            Ok::<(usize, Vec<String>), String>((back, lost))
        });
        self.drawn = None;

        match outcome {
            Ok((back, lost)) => {
                self.chargen = CharGen::new(&running).expect("character ROM is 1024 bytes");
                self.roms = running;
                // What was pending is what is running now, so Setup has nothing left to list
                // as a change. Without this, every restart left its edits on show, and
                // pressing Apply again restarted the machine a second time for nothing.
                self.model.applied();
                // The chat's agent was made for the machine that has gone. A new one is made at
                // its next call, with the character set this one has.
                let tools = self.chat_tools();
                self.chat.set_tools(tools);
                match (back, lost.is_empty()) {
                    (0, true) => self.say("machine restarted"),
                    (n, true) => self.say(format!("machine restarted, {n} back in place")),
                    (n, false) => self.fail(format!(
                        "machine restarted, {n} back in place; {}",
                        lost.join("; ")
                    )),
                }
            }
            Err(e) => self.fail(e),
        }
    }

    /// What a restart would do to whatever is loaded.
    /// What is in the drives and decks right now, as paths.
    ///
    /// `try_with`, never `with`: this is called from `on_exit` with the machine thread
    /// being torn down around us, and `Session::with` is `try_with(..).expect(..)` — a
    /// panic while quitting, which is the hazard `on_exit`'s own comment is about. The
    /// paths are not in the published view either (`DiskSlot` carries a label, not a
    /// path), so there is no way to dodge the mailbox.
    ///
    /// On failure the settings keep what they were started with, rather than recording
    /// that everything was ejected.
    pub(crate) fn mounted_paths(&self) -> ([Option<PathBuf>; 4], [Option<PathBuf>; 2]) {
        match self.session.try_with(|ctx| {
            let disks = std::array::from_fn(|n| ctx.disk.drives[n].path.clone());
            let tapes = std::array::from_fn(|n| ctx.tape.decks[n].path.clone());
            (disks, tapes)
        }) {
            Ok(both) => both,
            Err(_) => (self.started.loaded.disks(), self.started.loaded.tapes()),
        }
    }

    /// Everything the settings file needs, read off the running window.
    pub(crate) fn snapshot(&self) -> settings::saved::Snapshot {
        let view = self.session.view();
        let (disks, tapes) = self.mounted_paths();
        settings::saved::Snapshot {
            // The machine that is *running*. The setup window's pending build only becomes
            // real on Apply, and quitting is not Apply.
            machine: view.config.clone(),
            charset: self.model.running().charset.clone(),
            charset_b: self.model.running().charset_b.clone(),
            // The speed chosen, not the one running: a pause, a breakpoint or an agent's turbo
            // run is not a speed to start at next time.
            speed: self
                .session
                .try_with(|c| c.chosen_speed())
                .unwrap_or(view.speed),
            audio: view.cassette.audio_on,
            green: self.green,
            scanlines: self.scanlines,
            integer_scale: self.integer_scale,
            key_mode: self.key_mode,
            disk_dir: self.disk_dir.clone(),
            media_dir: self.media_dir.clone(),
            disks,
            tapes,
            write_back_on_exit: self.write_back_on_exit,
            save_on_exit: self.save_on_exit,
            chat: self.chat.saved(),
            serial: self
                .session
                .try_with(|c| c.serial.spec().map(str::to_string))
                .ok()
                .flatten(),
        }
    }

    /// Write the settings file, or say why not. The error names the file.
    pub(crate) fn save_settings(&mut self) -> Result<(), String> {
        let Some(path) = self.save_to.clone() else {
            return Err("this run keeps no settings file".into());
        };
        let out = self.snapshot().into_settings(&self.started);
        out.write(&path).map_err(|e| e.to_string())?;
        self.started = out;
        Ok(())
    }

    /// "Save settings now": write the file, and say in the window how that went.
    ///
    /// A failure used to go only to stderr, which a window launched from an icon has nowhere
    /// to show, so the button seemed to do nothing.
    pub(crate) fn save_settings_now(&mut self) {
        match self.save_settings() {
            Ok(()) => {
                let shown = self
                    .save_to
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                self.say(format!("settings saved to {shown}"));
            }
            Err(e) => self.fail(format!("could not save settings: {e}")),
        }
    }

    pub(crate) fn restart_plan(&self) -> RestartPlan {
        let (drives, dirty, decks, recording, serial, checkpoints) = self.session.with(|ctx| {
            let view = trs80_host::disk_view(ctx);
            let mut dirty = [false; 4];
            for (i, slot) in view.drives.iter().enumerate() {
                dirty[i] = slot.as_ref().is_some_and(|s| s.dirty);
            }
            (
                ctx.disk.drives.clone(),
                dirty,
                ctx.tape.decks.clone(),
                ctx.tape.recording,
                !matches!(ctx.serial.endpoint, trs80_host::serial::Endpoint::None),
                ctx.checkpoints.len(),
            )
        });
        RestartPlan::of(
            &drives,
            &dirty,
            &decks,
            recording,
            self.model.config(),
            checkpoints,
            self.model.strands_saved_states(&self.session.view().config),
            serial,
        )
    }
}

#[cfg(test)]
mod tests {
    use crate::keymap::KeyMode;
    use crate::testkit::{self, Scratch};
    use trs80_host::Speed;

    /// The window really does write its settings file, and reads back what it wrote.
    ///
    /// `App` needs no GL context to be built — only to paint — so the save path can be
    /// exercised for real here rather than by clicking. This is the end-to-end guard for
    /// the feature: `snapshot` reads the live session, `into_settings` folds it, and
    /// `Settings::write` puts it on disk.
    #[test]
    fn the_window_saves_its_settings_and_reads_them_back() {
        let mut path = std::env::temp_dir();
        path.push(format!("trs80-window-save-{}.toml", std::process::id()));
        let _ = std::fs::remove_file(&path);

        let mut app = testkit::app_with(
            trs80_core::MachineConfig::ei_48k(),
            Speed::Unthrottled,
            Vec::new(),
            Some(path.clone()),
        );

        // Change the things the window owns, the way a person would.
        app.green = true;
        app.scanlines = false;
        app.key_mode = KeyMode::Positional;
        app.media_dir = "/games".into();
        app.write_back_on_exit = true;
        app.save_on_exit = true;

        assert!(
            app.save_settings().is_ok(),
            "the save should report success"
        );
        let back = trs80_host::Settings::read(&path).expect("the file should parse");

        assert!(back.display.green);
        assert!(!back.display.scanlines);
        assert_eq!(back.display.key_mode.as_deref(), Some("positional"));
        assert_eq!(
            back.folders.media_dir,
            Some(std::path::PathBuf::from("/games"))
        );
        assert!(back.save_disks_on_exit);
        assert!(back.save_on_exit);
        // The machine that was running, not a default one.
        assert!(
            trs80_core::MachineConfig::from(&back.machine).ei.is_some(),
            "the 48K machine with an Expansion Interface should have been saved"
        );
        // And the speed in a spelling that parses again.
        assert_eq!(
            trs80_host::Speed::parse(back.speed.as_deref().unwrap()),
            Some(trs80_host::Speed::Unthrottled)
        );

        app.session.shutdown();
        let _ = std::fs::remove_file(&path);
    }

    /// A run that owns no file says so instead of pretending to save.
    #[test]
    fn a_window_with_nowhere_to_save_does_not_pretend() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Unthrottled);
        app.save_on_exit = true;
        assert!(
            app.save_settings().is_err(),
            "nowhere to write means no save"
        );
        app.session.shutdown();
    }

    /// "Save settings now" says so in the window when the file cannot be written.
    ///
    /// The failure went only to stderr, which a window launched from an icon has nowhere to
    /// show: the button seemed to do nothing, and the file stayed unwritten.
    #[test]
    fn a_failed_save_now_says_so_in_the_window() {
        let dir = Scratch::new("save-now");
        let path = dir.0.join("no-such-folder").join("trs80.toml");
        let mut app = testkit::app_with(
            trs80_core::MachineConfig::base_16k(),
            Speed::Unthrottled,
            Vec::new(),
            Some(path),
        );
        app.save_settings_now();
        let status = app.status.as_ref().expect("it should have said something");
        assert!(status.failed(), "{}", status.text);
        assert!(status.text.contains("no-such-folder"), "{}", status.text);
        app.session.shutdown();
    }
}
