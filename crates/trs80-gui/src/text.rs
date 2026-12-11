//! Sentences the window says in more than one place, each written once.
//!
//! The lamp tips and the Storage pane each built the controller's readout and the "no
//! controller" advice, and had drifted in punctuation; the store said its waiting-changes
//! sentence twice. Wording changes go here, so every place that says a thing changes with it.

use trs80_host::DiskView;

/// No floppy controller on this machine.
pub(crate) const NO_CONTROLLER: &str = "no floppy controller fitted";

/// How to fit one: where the switch is, and what comes with it.
pub(crate) const FIT_CONTROLLER: &str = "tick \"Floppy controller\" on the Machine tab, then \
     Apply and restart — the controller lives on the Expansion Interface, so that comes too";

/// The settings window's one name, in its button, its title and every sentence that sends a
/// person there: the name the Lectern rework gives it. It was "Setup", "machine setup" and
/// "Machine setup", though it holds General, Display and Input too.
pub(crate) const SETTINGS: &str = "Settings";

/// The assembler window's one name. Its button is captioned Code, and its tip names it.
pub(crate) const ASSEMBLER: &str = "Assembler";

/// What F6, F7 and the toolbar's state buttons need before they can act.
pub(crate) const NAME_A_SLOT: &str = "name a state slot on the Program pane first";

/// Why a store switch is refused while Settings holds edits.
pub(crate) const SETTINGS_WAITING: &str =
    "Settings has machine changes waiting: apply or revert them, then switch";

/// The floppy controller's live state, in one line.
pub(crate) fn controller_readout(disk: &DiskView) -> String {
    format!(
        "motor {} · {} density · side {}",
        if disk.motor { "running" } else { "stopped" },
        if disk.double_density {
            "double"
        } else {
            "single"
        },
        disk.side
    )
}

/// A recording that lost transitions, as the lamp and the cassette panel say it: the panel
/// said "recording incomplete" beside a Save that refuses it.
pub(crate) fn transitions_lost(n: u64) -> String {
    format!(
        "{n} transitions lost — this recording is short and cannot be saved; Stop and record again"
    )
}

#[cfg(test)]
mod tests {
    /// A recording that lost transitions says it cannot be saved and what to do, in one
    /// sentence wherever it is shown: the cassette panel said "recording incomplete" beside a
    /// Save that refuses it, and the lamp said it another way.
    #[test]
    fn a_recording_that_lost_transitions_says_what_to_do() {
        let said = super::transitions_lost(143);
        assert!(said.starts_with("143 transitions lost"), "{said}");
        assert!(said.contains("cannot be saved"), "{said}");
        assert!(said.contains("Stop and record again"), "{said}");
    }

    /// One phrase per concept in what the window says. A disk written to and not yet in its
    /// file was "modified", "written to and not saved", "was written to and has not been
    /// saved" and "has unwritten changes"; a recording was "still armed", "still running" and
    /// "in progress"; a halted CPU was "HALTED" and "halted".
    #[test]
    fn the_window_says_one_thing_one_way() {
        // Built from parts, so this file does not find itself.
        let other_ways = [
            concat!("\"modi", "fied\""),
            concat!("written to ", "and"),
            concat!("unwritten ", "changes"),
            concat!("modified ", "disk"),
            concat!("still ", "armed"),
            concat!("recording is still ", "running"),
            concat!("recording in ", "progress"),
            concat!("recording ", "incomplete"),
            concat!("\"hal", "ted\""),
        ];
        let mut said = Vec::new();
        let mut dirs = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                if path
                    .extension()
                    .is_none_or(|e| e != "rs" && e != "snapshot")
                {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                for line in text.lines() {
                    if line.trim_start().starts_with("//") {
                        continue;
                    }
                    for way in other_ways {
                        if line.contains(way) {
                            said.push(format!("{}: {}", path.display(), line.trim()));
                        }
                    }
                }
            }
        }
        assert!(said.is_empty(), "{said:#?}");
    }
}
