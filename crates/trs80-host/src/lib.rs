//! Runs a [`Machine`] on its own thread and paces it against wall-clock time.
//!
//! # Why the machine owns a thread
//!
//! A [`Session`] handle is `Clone`, and that is the whole answer to "one machine, two
//! front-ends": the window holds one clone, the agent interface holds another, and
//! every mutation is serialised through a single mailbox. Nothing else is needed for
//! hybrid operation, and determinism comes for free because there is exactly one
//! place where state changes.
//!
//! Letting the GUI own the machine instead was tempting and wrong. A live window
//! resize on macOS blocks the event loop for hundreds of milliseconds — which would
//! freeze the emulated machine mid-tape-load — an agent's request would have to wait
//! for the next frame, and headless mode would need a second, differently shaped run
//! loop.
//!
//! ```no_run
//! use trs80_host::{Session, Speed};
//! use trs80_core::{MachineConfig, Roms};
//!
//! let session = Session::spawn(MachineConfig::base_16k(), Roms::embedded(), Speed::AUTHENTIC)?;
//! let gui = session.clone();          // the window
//! let agent = session.clone();        // the LLM interface
//! let pc = agent.with(|c| c.machine.cpu.pc);   // runs on the machine thread
//! # Ok::<(), trs80_host::HostError>(())
//! ```

pub mod audio;
pub mod cassette;
mod ctx;
pub mod diag;
pub mod disk;
pub mod doctor;
pub mod dos;
pub mod fetch;
pub mod files;
pub mod keychain;
pub mod lamps;
pub mod media;
pub mod notice;
pub mod pacer;
pub mod palette;
pub mod paste;
pub mod printer;
pub mod readout;
pub mod restart;
mod runner;
pub mod screen;
pub mod serial;
mod session;
pub mod settings;
pub mod setup;
#[cfg(test)]
mod testutil;
mod view;

pub use ctx::Ctx;
pub use session::{step_over_returns, Pace, RunRequest, Session};
pub(crate) use session::{Around, Envelope, Job};
pub use view::{
    cassette_view, disk_view, CassetteView, DiskSlot, DiskView, MachineView, PrinterView,
    SerialView,
};

pub use audio::{AudioBridge, AudioSink};
pub use cassette::{format_of as tape_format_of, DeckError, Format as TapeFormat, TapeHost};
pub use disk::{DiskError, DiskHost, DriveState};
pub use dos::{DosError, DosLibrary};
pub use media::{Crawl, Media, MediaItem, MediaLibrary, Scan};
pub use serial::{Endpoint, EndpointKind, SerialError, SerialHost};
pub use settings::{Settings, SettingsError, SETTINGS_FILE};
// The window needs to name a container and a layout to make a blank disk, and does not
// depend on `trs80-disk`. Re-exported here for the same reason `TapeFormat` is.
pub use trs80_disk::{Format as DiskFormat, Layout as DiskLayout};

pub use pacer::{Pacer, Speed};

use arc_swap::ArcSwap;
use crossbeam_channel::{bounded, Sender};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use trs80_core::{
    Activity, CellRect, ConfigError, Machine, MachineConfig, MachineEvent, Roms, RunOutcome,
    Snapshot, StopSet, VRAM_LEN,
};

#[derive(Debug, thiserror::Error)]
pub enum HostError {
    // `transparent`, not `"{0}"`. Both render the inner error, but `"{0}"` also leaves
    // `source()` pointing at it — so anyhow prints the message, then "Caused by:", then
    // the identical message again. `transparent` forwards both `Display` and `source`,
    // which is what a wrapper that adds no words of its own should do.
    #[error(transparent)]
    Config(ConfigError),
    /// The machine thread has ended: shut down, or panicked, when this carries what the panic
    /// said.
    #[error("the emulated machine stopped{}", why_suffix(.0))]
    Disconnected(Option<String>),
    #[error(transparent)]
    Disk(#[from] crate::disk::DiskError),
    #[error(transparent)]
    Serial(#[from] crate::serial::SerialError),
}

fn why_suffix(why: &Option<String>) -> String {
    why.as_deref().map(|w| format!(": {w}")).unwrap_or_default()
}

/// What a panic said, from its payload: a `&str` or a `String` unless something panicked with
/// a value of its own, which nothing here does.
fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a panic with no message".to_string())
}

impl From<ConfigError> for HostError {
    fn from(e: ConfigError) -> Self {
        HostError::Config(e)
    }
}

/// What every front end says when the machine's thread has ended, as `SessionError::Disconnected`
/// does: it was said five ways, the thread, the worker, the machine.
pub const MACHINE_STOPPED: &str = "the emulated machine stopped";

#[cfg(test)]
mod tests;
