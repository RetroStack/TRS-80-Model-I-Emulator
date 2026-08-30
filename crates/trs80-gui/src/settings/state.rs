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

use trs80_host::cassette::DeckState;
use trs80_host::disk::DriveState;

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

#[cfg(test)]
mod tests {
    use super::*;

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
            write_protect: false,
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
}
