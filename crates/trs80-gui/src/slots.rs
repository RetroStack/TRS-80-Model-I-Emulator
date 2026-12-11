//! Saving the machine and putting it back: slots, which last as long as the run, and state files,
//! which outlast it, with the one-step undo a power cycle or a quick load leaves.

use super::*;

/// How long Undo is offered after Power or a quick load.
pub(crate) const UNDO_LIFETIME: std::time::Duration = std::time::Duration::from_secs(10);

/// The machine as it was before Power or a quick load threw its memory away, kept in the
/// window rather than among the checkpoints, so it is never one of the slots.
pub(crate) struct Undo {
    pub(crate) what: &'static str,
    pub(crate) at: std::time::Instant,
    pub(crate) snap: Box<trs80_core::Snapshot>,
}

impl App {
    /// Write the machine to a file, through the agent's own snapshot arm.
    ///
    /// Rooted at the file's directory for the same reason `load_program` is: `Root`
    /// refuses absolute paths and a dialog returns nothing else. Going through the arm
    /// rather than reaching for `postcard` here keeps the wire format — and the version
    /// peek that reads it back — in one place.
    pub(crate) fn state_file(
        &mut self,
        path: &std::path::Path,
        op: &str,
    ) -> Result<String, String> {
        let req = trs80_agent::FileReq {
            op: op.into(),
            kind: Some("snapshot".into()),
            ..Default::default()
        };
        trs80_agent::file_at(self.session.clone(), &self.roms, path, req)
            .map(|r| r.to_text().trim().to_string())
            .map_err(|e| e.for_people())
    }

    pub(crate) fn save_state_file(&mut self, path: &std::path::Path) {
        match self.state_file(path, "save") {
            Ok(_) => {
                let mounted = self.mounted();
                self.slot_media.insert(path.display().to_string(), mounted);
                self.say(format!("wrote {}", path.display()));
            }
            Err(e) => self.fail(e),
        }
    }

    pub(crate) fn load_state_file(&mut self, path: &std::path::Path) {
        let armed = self.session.with(|ctx| ctx.tape.recording.is_some());
        let name = path.display().to_string();
        match self.state_file(path, "load") {
            Ok(_) => self.after_restore(format!("restored {name}"), &name, armed),
            Err(e) => self.fail(e),
        }
    }

    /// What is in the drives and decks right now.
    pub(crate) fn mounted(&self) -> settings::state::Mounted {
        self.session
            .with(|ctx| settings::state::Mounted::of(&ctx.disk.drives, &ctx.tape.decks))
    }

    /// Save the machine into a named slot, and remember what was mounted at the time.
    pub(crate) fn save_slot(&mut self, name: &str) {
        let mut agent = match trs80_agent::Agent::new(self.session.clone(), &self.roms) {
            Ok(a) => a,
            Err(e) => return self.fail(e.for_people()),
        };
        match agent.dispatch(trs80_agent::Request::Trs80File(trs80_agent::FileReq {
            op: "save".into(),
            kind: Some("checkpoint".into()),
            name: Some(name.to_string()),
            ..Default::default()
        })) {
            Ok(_) => {
                self.slot_media.insert(name.to_string(), self.mounted());
                self.say(format!("saved state {name:?}"));
            }
            Err(e) => self.fail(e.for_people()),
        }
    }

    /// Keep the machine as it is, so what is about to throw its memory away can be undone.
    pub(crate) fn keep_undo(&mut self, what: &'static str) {
        self.undo = self
            .session
            .try_with(|ctx| ctx.machine.snapshot())
            .ok()
            .map(|snap| Undo {
                what,
                at: std::time::Instant::now(),
                snap: Box::new(snap),
            });
    }

    /// Whether Undo is offered: for a few seconds after Power or a quick load.
    pub(crate) fn undo_live(&self) -> bool {
        self.undo
            .as_ref()
            .is_some_and(|u| u.at.elapsed() < UNDO_LIFETIME)
    }

    /// Put the machine back as it was before the last power cycle or quick load. Once.
    pub(crate) fn undo_last(&mut self) {
        let Some(undo) = self.undo.take().filter(|u| u.at.elapsed() < UNDO_LIFETIME) else {
            return;
        };
        let snap = undo.snap;
        match self.session.try_with(move |ctx| ctx.machine.restore(&snap)) {
            Ok(Ok(())) => {
                self.drawn = None;
                self.say(format!("undid the {}", undo.what));
            }
            Ok(Err(e)) => self.fail(format!("could not undo the {}: {e}", undo.what)),
            Err(e) => self.fail(format!("could not undo the {}: {e}", undo.what)),
        }
    }

    /// A slot loaded from the toolbar, F7 or Setup, with Undo offered after it.
    pub(crate) fn load_slot_undoably(&mut self, name: &str) {
        self.keep_undo("load");
        self.load_slot(name);
        // A load that did not happen has nothing to undo.
        if self.status.as_ref().is_some_and(|s| s.failed()) {
            self.undo = None;
        }
    }

    /// Put a slot back, and say what the restore could not put back with it.
    pub(crate) fn load_slot(&mut self, name: &str) {
        let armed = self.session.with(|ctx| ctx.tape.recording.is_some());
        let mut agent = match trs80_agent::Agent::new(self.session.clone(), &self.roms) {
            Ok(a) => a,
            Err(e) => return self.fail(e.for_people()),
        };
        match agent.dispatch(trs80_agent::Request::Trs80File(trs80_agent::FileReq {
            op: "load".into(),
            kind: Some("checkpoint".into()),
            name: Some(name.to_string()),
            ..Default::default()
        })) {
            Ok(_) => self.after_restore(format!("restored state {name:?}"), name, armed),
            Err(e) => self.fail(e.for_people()),
        }
    }

    /// Everything a restore has to do besides putting the bytes back.
    ///
    /// The texture cache is keyed on the video version, and a restored screen can carry
    /// a *lower* one than the picture on display — so it is dropped, the same way a
    /// rebuild drops it. No pause or resume around any of this: a `session.with` job
    /// runs to completion with no slice between it and the next, so the restore is
    /// already atomic, and resuming unconditionally would start a machine somebody had
    /// deliberately stopped.
    pub(crate) fn after_restore(&mut self, what: String, name: &str, was_recording: bool) {
        self.drawn = None;
        let mut notes: Vec<String> = Vec::new();
        if let Some(then) = self.slot_media.get(name) {
            notes.extend(self.mounted().differences(then));
        }
        // The swap rewinds the emulated clock, which the tape host reads as a rewind and
        // answers by clearing the capture.
        if was_recording {
            notes.push("the armed recording was lost".into());
        }
        if notes.is_empty() {
            self.say(what);
        } else {
            // Not a failure — the machine restored. But the write overlay for a disk
            // that has been swapped out is gone, and nothing else would have said so.
            self.warn(format!("{what}, but {}", notes.join("; ")));
        }
    }
}
