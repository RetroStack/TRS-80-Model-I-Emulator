//! What a restart is about to do to whatever is loaded.
//!
//! Restarting the window builds a new `Machine` and swaps it into the session, which
//! empties every drive and every deck: the media lives on the machine, and the new one
//! has never had any. The paths survive on the host side, so the media can be put back —
//! but only some of it, and only if the question is asked before anything is torn down.
//!
//! No `egui` here either. `DriveState` and `DeckState` are plain host structs, so working
//! out the plan is a pure function over them and the config that is about to be built.

use crate::cassette::DeckState;
use crate::disk::DriveState;
use std::path::PathBuf;
use trs80_core::MachineConfig;

/// Why something cannot come back.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Lost {
    /// It was never written anywhere, so there is no file to re-read.
    NeverSaved(String),
    /// The machine being built has no drive to put it in.
    DriveRemoved(usize, String),
    /// The machine being built has no floppy controller at all.
    ControllerRemoved(usize, String),
    /// The machine being built has no such deck: deck 1 is the Expansion Interface's.
    DeckRemoved(usize, String),
}

impl Lost {
    pub fn describe(&self) -> String {
        match self {
            Lost::NeverSaved(what) => format!("{what} was never saved to a file"),
            Lost::DriveRemoved(n, what) => {
                format!("{what} is in drive {n}, which the new machine does not have")
            }
            Lost::ControllerRemoved(_, what) => {
                format!("{what} has nowhere to go: the new machine has no floppy controller")
            }
            Lost::DeckRemoved(n, what) => format!(
                "{what} is in deck {n}, which the new machine does not have without the \
                 Expansion Interface"
            ),
        }
    }
}

/// Everything a restart will do to the media, worked out in advance.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct RestartPlan {
    pub remount_disks: Vec<(usize, PathBuf)>,
    pub remount_tapes: Vec<(usize, PathBuf)>,
    /// Drives holding unwritten changes. Restarting is the point of no return for these.
    pub dirty: Vec<usize>,
    pub lost: Vec<Lost>,
    /// A recording is armed, and the swap resets the machine's cycle counter — which the
    /// tape host reads as a rewind and clears the capture. Whatever has been recorded so
    /// far goes, silently, unless it is saved first.
    pub recording_armed: bool,
    /// Saved states stop restoring: a snapshot carries a fingerprint of the config it was
    /// taken under, and this restart changes it.
    pub checkpoints_invalidated: usize,
    /// A serial endpoint is connected and the new machine has no card for it.
    pub serial_orphaned: bool,
}

impl RestartPlan {
    #[allow(clippy::too_many_arguments)]
    pub fn of(
        drives: &[DriveState; 4],
        dirty: &[bool; 4],
        decks: &[DeckState; 2],
        recording: Option<usize>,
        next: &MachineConfig,
        checkpoints: usize,
        config_changes: bool,
        serial_connected: bool,
    ) -> RestartPlan {
        let disk = next
            .ei
            .map(|e| e.disk)
            .unwrap_or(trs80_core::DiskConfig::NONE);
        let mut plan = RestartPlan {
            recording_armed: recording.is_some(),
            checkpoints_invalidated: if config_changes { checkpoints } else { 0 },
            serial_orphaned: serial_connected && !next.ei.is_some_and(|e| e.rs232),
            ..RestartPlan::default()
        };

        for (n, drive) in drives.iter().enumerate() {
            if !drive.loaded() {
                continue;
            }
            let what = drive.label.clone();
            if dirty[n] {
                plan.dirty.push(n);
            }
            // The order matters: a disk with no file cannot come back wherever it would
            // have gone, so that reason is reported first.
            match &drive.path {
                None => plan.lost.push(Lost::NeverSaved(what)),
                Some(_) if !disk.fitted => plan.lost.push(Lost::ControllerRemoved(n, what)),
                Some(_) if !disk.drives[n].present => plan.lost.push(Lost::DriveRemoved(n, what)),
                Some(p) => plan.remount_disks.push((n, p.clone())),
            }
        }

        for (n, deck) in decks.iter().enumerate() {
            if !deck.loaded() {
                continue;
            }
            let what = deck.label.clone();
            match &deck.path {
                None => plan.lost.push(Lost::NeverSaved(what)),
                Some(_) if !next.has_deck(n) => plan.lost.push(Lost::DeckRemoved(n, what)),
                Some(p) => plan.remount_tapes.push((n, p.clone())),
            }
        }

        plan
    }

    /// Whether restarting would throw something away that cannot be got back. Saved states
    /// that will not restore count: they are the work a checkpoint was taken to keep.
    pub fn needs_confirmation(&self) -> bool {
        !self.dirty.is_empty()
            || !self.lost.is_empty()
            || self.recording_armed
            || self.checkpoints_invalidated > 0
    }

    /// Everything worth saying before a restart, in one sentence: what would be thrown
    /// away, and an endpoint left with no card. `None` when there is nothing to say. Asked
    /// about only when [`needs_confirmation`](Self::needs_confirmation) says so.
    pub fn warning(&self) -> Option<String> {
        let mut parts: Vec<String> = Vec::new();
        if !self.dirty.is_empty() {
            let list: Vec<String> = self.dirty.iter().map(|n| n.to_string()).collect();
            parts.push(format!(
                "drive{} {} {} unsaved changes",
                if self.dirty.len() == 1 { "" } else { "s" },
                list.join(", "),
                if self.dirty.len() == 1 { "has" } else { "have" },
            ));
        }
        if self.recording_armed {
            parts.push(String::from("a recording is armed"));
        }
        for l in &self.lost {
            parts.push(l.describe());
        }
        match self.checkpoints_invalidated {
            0 => {}
            n => parts.push(format!(
                "{n} saved state{} will no longer restore, since a snapshot carries a \
                 fingerprint of the machine it was taken on",
                if n == 1 { "" } else { "s" }
            )),
        }
        if self.serial_orphaned {
            parts.push(
                "the serial endpoint stays connected to a machine with no RS-232 card".into(),
            );
        }
        (!parts.is_empty()).then(|| parts.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trs80_core::{DiskConfig, DriveSpec, EiConfig};

    fn disked() -> MachineConfig {
        MachineConfig {
            ei: Some(EiConfig {
                disk: DiskConfig::TWO_DRIVES,
                ..EiConfig::default()
            }),
            ..MachineConfig::ei_48k()
        }
    }

    fn loaded(name: &str) -> DriveState {
        DriveState {
            path: Some(PathBuf::from(format!("/images/{name}"))),
            label: name.into(),
            format: None,
            write_protect: false,
        }
    }

    fn plan(drives: [DriveState; 4], dirty: [bool; 4], next: &MachineConfig) -> RestartPlan {
        RestartPlan::of(
            &drives,
            &dirty,
            &Default::default(),
            None,
            next,
            0,
            true,
            false,
        )
    }

    /// The whole point: a disk that came from a file goes back into the same drive.
    #[test]
    fn a_disk_with_a_file_comes_back() {
        let mut drives: [DriveState; 4] = Default::default();
        drives[0] = loaded("trsdos.dsk");
        let p = plan(drives, [false; 4], &disked());
        assert_eq!(
            p.remount_disks,
            vec![(0, PathBuf::from("/images/trsdos.dsk"))]
        );
        assert!(p.lost.is_empty());
        assert!(!p.needs_confirmation());
    }

    /// A blank that was never written has no file to be read back from.
    #[test]
    fn a_disk_that_was_never_saved_is_lost() {
        let mut drives: [DriveState; 4] = Default::default();
        drives[1] = DriveState {
            path: None,
            label: "new disk".into(),
            ..Default::default()
        };
        let p = plan(drives, [false; 4], &disked());
        assert!(p.remount_disks.is_empty());
        assert_eq!(p.lost, vec![Lost::NeverSaved("new disk".into())]);
        assert!(p.needs_confirmation());
    }

    /// A drive the new machine does not have cannot take its disk back.
    ///
    /// `DiskHost::insert` indexes a fixed array of four and returns `Ok` whatever the
    /// config says, while `Machine::insert_disk` quietly does nothing with no controller.
    /// So the naive version reports success and the disk is nowhere.
    #[test]
    fn a_disk_in_a_drive_the_new_machine_drops_is_lost() {
        let mut drives: [DriveState; 4] = Default::default();
        drives[1] = loaded("scratch.dsk");
        let one_drive = MachineConfig {
            ei: Some(EiConfig {
                disk: DiskConfig {
                    fitted: true,
                    drives: [
                        DriveSpec::FITTED,
                        DriveSpec::NONE,
                        DriveSpec::NONE,
                        DriveSpec::NONE,
                    ],
                    ..DiskConfig::TWO_DRIVES
                },
                ..EiConfig::default()
            }),
            ..MachineConfig::ei_48k()
        };
        let p = plan(drives, [false; 4], &one_drive);
        assert!(p.remount_disks.is_empty());
        assert!(matches!(p.lost[0], Lost::DriveRemoved(1, _)));
    }

    /// And a machine with no controller at all is the wider case.
    #[test]
    fn taking_the_controller_away_loses_every_disk() {
        let mut drives: [DriveState; 4] = Default::default();
        drives[0] = loaded("a.dsk");
        drives[1] = loaded("b.dsk");
        let p = plan(drives, [false; 4], &MachineConfig::ei_48k());
        assert!(p.remount_disks.is_empty());
        assert_eq!(p.lost.len(), 2);
        assert!(p
            .lost
            .iter()
            .all(|l| matches!(l, Lost::ControllerRemoved(..))));
    }

    /// Unwritten changes are the thing worth stopping for.
    #[test]
    fn a_dirty_drive_needs_confirmation_and_is_named() {
        let mut drives: [DriveState; 4] = Default::default();
        drives[0] = loaded("work.dsk");
        let p = plan(drives, [true, false, false, false], &disked());
        assert_eq!(p.dirty, vec![0]);
        assert!(p.needs_confirmation());
        let w = p.warning().unwrap();
        assert!(w.contains("drive 0"), "{w}");
        assert!(w.contains("drive 0 has unsaved changes"), "{w}");
    }

    /// A clean disk with a file behind it is not worth stopping for.
    #[test]
    fn a_clean_disk_restarts_without_a_question() {
        let mut drives: [DriveState; 4] = Default::default();
        drives[0] = loaded("clean.dsk");
        let p = plan(drives, [false; 4], &disked());
        assert!(!p.needs_confirmation());
        assert_eq!(p.warning(), None);
    }

    /// Tapes come back the same way, now that a deck remembers where its tape came from.
    #[test]
    fn a_tape_comes_back_too() {
        let mut decks: [DeckState; 2] = Default::default();
        decks[0] = DeckState {
            path: Some(PathBuf::from("/tapes/game.cas")),
            label: "game.cas".into(),
            write_protect: false,
        };
        let p = RestartPlan::of(
            &Default::default(),
            &[false; 4],
            &decks,
            None,
            &disked(),
            0,
            true,
            false,
        );
        assert_eq!(p.remount_tapes, vec![(0, PathBuf::from("/tapes/game.cas"))]);
    }

    /// An armed recording does not survive, and the reason is not obvious.
    ///
    /// A tape in deck 1 cannot come back on a machine without the Expansion Interface, whose
    /// deck it is: it was remounted into a deck the new machine could not select.
    #[test]
    fn a_tape_in_deck_one_is_lost_to_a_machine_without_the_interface() {
        let mut decks: [DeckState; 2] = Default::default();
        decks[1] = DeckState {
            path: Some(PathBuf::from("/tapes/second.cas")),
            label: "second.cas".into(),
            ..DeckState::default()
        };
        let p = RestartPlan::of(
            &Default::default(),
            &[false; 4],
            &decks,
            None,
            &MachineConfig::base_16k(),
            0,
            true,
            false,
        );
        assert!(p.remount_tapes.is_empty(), "{p:?}");
        assert_eq!(p.lost.len(), 1, "{p:?}");
        assert!(p.lost[0].describe().contains("deck 1"), "{p:?}");
    }

    /// Swapping the machine resets its cycle counter, which the tape host reads as a
    /// rewind and answers by clearing the capture. Whatever has been recorded is gone
    /// before anyone notices, and the exit warning still claims it is unsaved.
    #[test]
    fn an_armed_recording_is_worth_stopping_for() {
        let p = RestartPlan::of(
            &Default::default(),
            &[false; 4],
            &Default::default(),
            Some(0),
            &disked(),
            0,
            true,
            false,
        );
        assert!(p.recording_armed);
        assert!(p.needs_confirmation());
        assert!(p.warning().unwrap().contains("recording"));
    }

    /// Saved states carry a fingerprint of the config they were taken under.
    #[test]
    fn changing_the_machine_invalidates_the_checkpoints() {
        let changed = RestartPlan::of(
            &Default::default(),
            &[false; 4],
            &Default::default(),
            None,
            &disked(),
            3,
            true,
            false,
        );
        assert_eq!(changed.checkpoints_invalidated, 3);

        // A restart that rebuilds the same machine leaves them alone.
        let same = RestartPlan::of(
            &Default::default(),
            &[false; 4],
            &Default::default(),
            None,
            &disked(),
            3,
            false,
            false,
        );
        assert_eq!(same.checkpoints_invalidated, 0);
    }

    /// A serial endpoint wired to a machine with no card is worth saying out loud.
    #[test]
    fn dropping_the_rs232_card_orphans_the_endpoint() {
        let p = RestartPlan::of(
            &Default::default(),
            &[false; 4],
            &Default::default(),
            None,
            &disked(),
            0,
            true,
            true,
        );
        assert!(p.serial_orphaned);
    }

    /// Saved states that a restart makes unrestorable are said, and asked about: they cannot
    /// be got back. The plan counted them and nothing read the count, so Apply threw them
    /// away without a word.
    #[test]
    fn saved_states_that_will_not_restore_are_named_and_asked_about() {
        let p = RestartPlan::of(
            &Default::default(),
            &[false; 4],
            &Default::default(),
            None,
            &disked(),
            3,
            true,
            false,
        );
        assert!(p.needs_confirmation());
        let w = p.warning().expect("a warning");
        assert!(w.contains("3 saved states will no longer restore"), "{w}");
    }

    /// An endpoint left with no card is said, but asked about it is not: nothing is lost,
    /// and the card can be fitted again.
    #[test]
    fn an_orphaned_serial_endpoint_is_said_without_asking() {
        let p = RestartPlan::of(
            &Default::default(),
            &[false; 4],
            &Default::default(),
            None,
            &disked(),
            0,
            true,
            true,
        );
        assert!(!p.needs_confirmation());
        let w = p.warning().expect("a note");
        assert!(w.contains("serial endpoint"), "{w}");
    }
}
