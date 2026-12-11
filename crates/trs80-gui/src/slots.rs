//! Saving the machine and putting it back.
//!
//! Two durabilities, because they answer different questions. A **slot** lives in the
//! session's own `checkpoints` map and is gone when the process is: it is the undo you
//! reach for before trying something. A **file** outlives the run.
//!
//! Both go through the agent's own arms rather than touching `postcard` here, so the
//! wire format — and in particular the version peek that stops a snapshot from another
//! build decoding as plausible garbage — stays in one place.
//!
//! What a restore does *not* put back is the interesting part, and the pure half of it
//! is [`Mounted`], below.

use super::*;
use trs80_host::cassette::DeckState;
use trs80_host::disk::DriveState;

/// How long Undo is offered after Power or a quick load.
pub(crate) const UNDO_LIFETIME: std::time::Duration = std::time::Duration::from_secs(10);

/// The machine as it was before Power or a quick load threw its memory away, kept in the
/// window rather than among the checkpoints, so it is never one of the slots.
pub(crate) struct Undo {
    pub(crate) what: &'static str,
    pub(crate) at: std::time::Instant,
    pub(crate) snap: Box<trs80_core::Snapshot>,
}

/// What was in the drives and decks, so a restore can say if it has moved.
///
/// A snapshot carries the FDC's `disk_id` and the drive's write overlay, but not the
/// images themselves — those are bulk data deliberately left out to keep a checkpoint
/// cheap. So restoring after swapping a disk lands the machine on a drive whose id no
/// longer matches: `Drive::attach` drops the write patches and rewinds to track 0,
/// silently, while the host still names the file that is really in there. Nothing
/// corrupts and nothing says anything either, which is the part worth fixing.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Mounted {
    pub disks: [Option<String>; 4],
    pub tapes: [Option<String>; 2],
}

impl Mounted {
    pub fn of(drives: &[DriveState; 4], decks: &[DeckState; 2]) -> Mounted {
        let label = |loaded: bool, name: &str| loaded.then(|| name.to_string());
        Mounted {
            disks: std::array::from_fn(|i| label(drives[i].loaded(), &drives[i].label)),
            tapes: std::array::from_fn(|i| label(decks[i].loaded(), &decks[i].label)),
        }
    }

    /// What has changed since the state was saved, in words.
    pub fn differences(&self, then: &Mounted) -> Vec<String> {
        let mut out = Vec::new();
        for i in 0..4 {
            if let Some(text) = moved(
                "drive",
                i,
                then.disks[i].as_deref(),
                self.disks[i].as_deref(),
            ) {
                out.push(text);
            }
        }
        for i in 0..2 {
            if let Some(text) = moved(
                "deck",
                i,
                then.tapes[i].as_deref(),
                self.tapes[i].as_deref(),
            ) {
                out.push(text);
            }
        }
        out
    }
}

fn moved(what: &str, n: usize, then: Option<&str>, now: Option<&str>) -> Option<String> {
    match (then, now) {
        (a, b) if a == b => None,
        (Some(a), Some(b)) => Some(format!("{what} {n} held {a}, now {b}")),
        (Some(a), None) => Some(format!("{what} {n} held {a}, now empty")),
        (None, Some(b)) => Some(format!("{what} {n} was empty, now {b}")),
        (None, None) => None,
    }
}

impl App {
    /// Ask the agent, as the toolbar and the tabs do: one over this session, given `req`. A
    /// failure, building it or answering, comes back in a person's words.
    pub(crate) fn ask_agent(
        &self,
        req: trs80_agent::Request,
    ) -> Result<trs80_agent::Response, String> {
        trs80_agent::Agent::new(self.session.clone(), &self.roms)
            .and_then(|mut agent| agent.dispatch(req))
            .map_err(|e| e.for_people())
    }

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
                self.program
                    .slot_media
                    .insert(path.display().to_string(), mounted);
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
    pub(crate) fn mounted(&self) -> Mounted {
        self.session
            .with(|ctx| Mounted::of(&ctx.disk.drives, &ctx.tape.decks))
    }

    /// Save the machine into a named slot, and remember what was mounted at the time.
    pub(crate) fn save_slot(&mut self, name: &str) {
        match self.ask_agent(trs80_agent::Request::Trs80File(trs80_agent::FileReq {
            op: "save".into(),
            kind: Some("checkpoint".into()),
            name: Some(name.to_string()),
            ..Default::default()
        })) {
            Ok(_) => {
                self.program
                    .slot_media
                    .insert(name.to_string(), self.mounted());
                self.say(format!("saved state {name:?}"));
            }
            Err(e) => self.fail(e),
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

    /// A slot loaded from the toolbar, F7 or Settings, with Undo offered after it.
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
        match self.ask_agent(trs80_agent::Request::Trs80File(trs80_agent::FileReq {
            op: "load".into(),
            kind: Some("checkpoint".into()),
            name: Some(name.to_string()),
            ..Default::default()
        })) {
            Ok(_) => self.after_restore(format!("restored state {name:?}"), name, armed),
            Err(e) => self.fail(e),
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
        if let Some(then) = self.program.slot_media.get(name) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit;

    fn disk(name: &str) -> DriveState {
        DriveState {
            path: Some(name.into()),
            label: name.into(),
            format: None,
            write_protect: false,
        }
    }

    fn deck(name: &str) -> DeckState {
        DeckState {
            path: Some(name.into()),
            label: name.into(),
        }
    }

    fn mounted(disks: [Option<&str>; 4], tapes: [Option<&str>; 2]) -> Mounted {
        let d: [DriveState; 4] = std::array::from_fn(|i| match disks[i] {
            Some(n) => disk(n),
            None => DriveState::default(),
        });
        let t: [DeckState; 2] = std::array::from_fn(|i| match tapes[i] {
            Some(n) => deck(n),
            None => DeckState::default(),
        });
        Mounted::of(&d, &t)
    }

    #[test]
    fn nothing_moved_is_nothing_to_say() {
        let then = mounted([Some("trsdos.dsk"), None, None, None], [None, None]);
        let now = then.clone();
        assert!(now.differences(&then).is_empty());
    }

    /// The case that motivates the whole module: the write overlay in the snapshot
    /// belongs to a disk that is no longer in the drive, so restoring drops it.
    #[test]
    fn a_swapped_disk_is_reported() {
        let then = mounted([Some("work.dsk"), None, None, None], [None, None]);
        let now = mounted([Some("other.dsk"), None, None, None], [None, None]);
        let said = now.differences(&then);
        assert_eq!(said.len(), 1);
        assert!(said[0].contains("drive 0"), "{said:?}");
        assert!(
            said[0].contains("work.dsk") && said[0].contains("other.dsk"),
            "{said:?}"
        );
    }

    #[test]
    fn an_ejected_disk_and_a_new_one_both_count() {
        let then = mounted([Some("a.dsk"), None, None, None], [None, None]);
        let now = mounted([None, Some("b.dsk"), None, None], [None, None]);
        let said = now.differences(&then);
        assert_eq!(said.len(), 2);
        assert!(said.iter().any(|s| s.contains("now empty")), "{said:?}");
        assert!(said.iter().any(|s| s.contains("was empty")), "{said:?}");
    }

    /// Decks too: a snapshot carries the deck position and the tape's id, not the tape.
    #[test]
    fn a_swapped_tape_is_reported() {
        let then = mounted([None; 4], [Some("game.cas"), None]);
        let now = mounted([None; 4], [Some("other.cas"), None]);
        let said = now.differences(&then);
        assert_eq!(said.len(), 1);
        assert!(said[0].starts_with("deck 0"), "{said:?}");
    }
    /// F6 and F7 with no slot named say what to fill in. They did nothing, silently.
    #[test]
    fn f6_with_no_slot_named_says_what_to_fill_in() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        app.program.slot_name.clear();
        let view = (**app.session.view()).clone();
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::F6,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let _ = egui::Context::default().run(input, |ctx| app.hotkeys(ctx, &view));
        assert!(
            testkit::said(&app).contains("state slot"),
            "{}",
            testkit::said(&app)
        );
        app.session.shutdown();
    }

    /// A slot that is not there is said in the window's words: it said "no checkpoint", the
    /// agent's name for what the window calls a saved state.
    /// What a slot says when it is saved and when it is put back: its name, as the toolbar and
    /// F6 and F7 show it.
    #[test]
    fn a_slot_is_said_by_name_when_saved_and_restored() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        app.save_slot("before");
        assert_eq!(testkit::said(&app), "saved state \"before\"");
        app.load_slot("before");
        assert_eq!(testkit::said(&app), "restored state \"before\"");
        app.session.shutdown();
    }

    /// A restore after a disk swap says what moved. A saved state carries a drive's writes but not
    /// its image, so putting it back over another disk loses those writes: it restores, and warns,
    /// naming both disks.
    #[test]
    fn a_restore_after_a_disk_swap_names_the_disk_that_moved() {
        let dir = testkit::Scratch::new("slot-swap");
        let mut app = testkit::app(trs80_core::MachineConfig::ei_48k_disk(), Speed::Paused);
        assert!(app.insert_disk(0, dir.disk("game.dsk")));
        app.save_slot("before");
        assert!(app.insert_disk(0, dir.disk("other.dsk")));
        app.load_slot("before");
        let status = app.status.as_ref().expect("said");
        assert_eq!(status.level, Severity::Warn, "{}", status.text);
        assert_eq!(
            status.text,
            "restored state \"before\", but drive 0 held game.dsk, now other.dsk"
        );
        app.session.shutdown();
    }

    #[test]
    fn a_missing_slot_is_said_as_a_saved_state() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        app.load_slot("nope");
        let said = testkit::said(&app);
        assert!(
            said.contains("nope") && !said.contains("checkpoint"),
            "{said}"
        );
        app.session.shutdown();
    }

    /// Power and a quick load can be undone for a few seconds. Both throw away what is in memory,
    /// Power sits first on the toolbar beside Reset, and neither asked, so one slip lost a
    /// program typed in. Power and Reset also say what they did, as F5 always has.
    #[test]
    fn a_power_cycle_and_a_quick_load_can_be_undone() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        let view = (**app.session.view()).clone();
        let ctx = egui::Context::default();
        app.session.with(|c| c.machine.poke(0x7000, 0xA5));
        app.toolbar_action(toolbar::Action::Power, &view, &ctx);
        assert!(
            testkit::said(&app).contains("power cycled"),
            "{}",
            testkit::said(&app)
        );
        assert_ne!(
            app.session.with(|c| c.machine.peek(0x7000)),
            0xA5,
            "memory was cleared"
        );
        assert!(app.undo_live());
        app.undo_last();
        assert_eq!(
            app.session.with(|c| c.machine.peek(0x7000)),
            0xA5,
            "and is back"
        );
        assert!(testkit::said(&app).contains("undid the power cycle"));
        assert!(!app.undo_live(), "once");

        app.save_slot("quick");
        app.session.with(|c| c.machine.poke(0x7000, 0x5A));
        app.program.slot_name = "quick".into();
        app.toolbar_action(toolbar::Action::LoadSlot, &view, &ctx);
        assert_eq!(app.session.with(|c| c.machine.peek(0x7000)), 0xA5);
        app.undo_last();
        assert_eq!(
            app.session.with(|c| c.machine.peek(0x7000)),
            0x5A,
            "the load undone"
        );

        app.toolbar_action(toolbar::Action::Reset, &view, &ctx);
        assert!(
            testkit::said(&app).contains("RESET"),
            "{}",
            testkit::said(&app)
        );
        app.session.shutdown();
    }

    /// A restore that worked, with something to point out, is a warning, not a failure. It
    /// went through `fail`, so it was drawn as an error, and a library "Load and start" that
    /// read the status to decide whether to start would have taken it for one. A restore that
    /// did not happen is still a failure.
    #[test]
    fn a_restore_with_a_caveat_is_a_warning_not_a_failure() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        app.after_restore("restored state \"a\"".into(), "a", true);
        let status = app.status.as_ref().expect("said");
        assert_eq!(status.level, Severity::Warn, "{}", status.text);
        assert!(!status.failed());
        app.load_slot("never-saved");
        assert!(app.status.as_ref().expect("said").failed());
        app.session.shutdown();
    }
}
