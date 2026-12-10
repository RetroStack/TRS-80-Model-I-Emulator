//! Sentences the window says in more than one place, each written once.
//!
//! The lamp tips and the Storage tab each built the controller's readout and the "no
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

/// Why a store switch is refused while Settings holds edits.
pub(crate) const SETUP_WAITING: &str =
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
