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
pub mod pacer;
pub mod paste;
pub mod printer;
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
mod tests {
    include!("tests.rs");

    /// The disk boot path through a `Session`, which nothing covered. `boot_disk` in the
    /// CLI waits on `Stop::Idle` for thirty frames of quiet, so it was burning its full
    /// eight emulated seconds on every `--disk0` start; with that condition now able to
    /// match, a mistake here would end the run mid-banner instead, and no test would
    /// have said so.
    #[test]
    fn a_disk_machine_boots_through_a_session() {
        use std::sync::Arc;
        use trs80_core::{DiskConfig, EiConfig};

        let mut cfg = MachineConfig::ei_48k_disk();
        cfg.ei = Some(EiConfig {
            disk: DiskConfig::TWO_DRIVES,
            ..EiConfig::default()
        });
        let s = Session::spawn_with(cfg, Roms::embedded(), Speed::Unthrottled, |ctx| {
            ctx.machine
                .insert_disk(0, Arc::new(trs80_disk::jv1::blank(35)));
            Ok(())
        })
        .unwrap();

        // A blank disk has no boot sector, so the ROM polls the data register for ever —
        // which is what real hardware does. The point here is that the run comes back at
        // all, and comes back saying it hit the deadline rather than hanging.
        let out = s
            .run(RunRequest::until(
                StopSet::new().with(Stop::Idle {
                    quiet_cycles: trs80_core::CYCLES_PER_FRAME * 30,
                }),
                Machine::ms_to_cycles(2000.0),
            ))
            .unwrap();
        assert!(out.cycles_run > 0, "the machine never ran");
        s.shutdown();
    }

    #[test]
    fn a_run_whose_teardown_rewinds_the_clock_reports_no_cycles() {
        let s = session(Speed::Unthrottled);
        // Take a checkpoint, run past it, then restore it on the way out.
        s.with(|ctx| {
            let snap = ctx.machine.snapshot();
            ctx.checkpoints.insert("before".into(), snap);
        });
        let out = s
            .run_around(
                |_| {},
                |ctx| {
                    let snap = ctx.checkpoints.get("before").cloned().unwrap();
                    ctx.machine.restore(&snap).unwrap();
                },
                RunRequest::for_cycles(100_000),
            )
            .unwrap();
        assert_eq!(
            out.cycles_run, 0,
            "a rewound clock means no forward progress, not 18 quintillion cycles"
        );
        s.shutdown();
    }

    #[test]
    fn authentic_speed_really_is_slow() {
        let s = session(Speed::AUTHENTIC);
        let start = Instant::now();
        // A quarter second of emulated time, paced, should take about that long.
        s.run(RunRequest::for_cycles(trs80_core::CPU_HZ / 4).paced())
            .unwrap();
        let elapsed = start.elapsed();
        assert!(
            elapsed > Duration::from_millis(180) && elapsed < Duration::from_millis(600),
            "expected ~250 ms of wall clock, got {elapsed:?}"
        );
        s.shutdown();
    }

    #[test]
    fn turbo_ignores_the_speed_setting_and_restores_it_afterwards() {
        let s = session(Speed::AUTHENTIC);
        let start = Instant::now();
        // One whole emulated second, but paced as turbo.
        s.run(RunRequest::for_cycles(trs80_core::CPU_HZ)).unwrap();
        assert!(
            start.elapsed() < Duration::from_millis(300),
            "turbo took {:?}",
            start.elapsed()
        );
        assert_eq!(s.with(|c| c.speed()), Speed::AUTHENTIC, "speed restored");
        s.shutdown();
    }

    #[test]
    fn a_paused_machine_does_not_advance_but_still_answers() {
        let s = session(Speed::AUTHENTIC);
        s.pause();
        let before = s.with(|c| c.machine.cycles());
        std::thread::sleep(Duration::from_millis(60));
        let after = s.with(|c| c.machine.cycles());
        assert_eq!(before, after, "a paused machine must not run");

        s.resume();
        std::thread::sleep(Duration::from_millis(60));
        assert!(s.with(|c| c.machine.cycles()) > after);
        s.shutdown();
    }

    #[test]
    fn commands_are_serviced_while_a_long_run_is_in_flight() {
        let s = session(Speed::AUTHENTIC);
        let bg = s.clone();
        // Two seconds of paced emulated time on another thread.
        let handle = std::thread::spawn(move || {
            bg.run(RunRequest::for_cycles(trs80_core::CPU_HZ * 2).paced())
        });
        std::thread::sleep(Duration::from_millis(50));

        // Meanwhile this handle gets an answer promptly rather than waiting.
        let start = Instant::now();
        s.with(|c| c.machine.cpu.pc);
        assert!(
            start.elapsed() < Duration::from_millis(80),
            "a query waited {:?} behind a running job",
            start.elapsed()
        );

        // Cancelling by pausing releases the run early.
        s.set_speed(Speed::Unthrottled);
        let out = handle.join().unwrap().unwrap();
        assert!(out.cycles_run > 0);
        s.shutdown();
    }

    /// `run_with` exists so a setup and the run that observes it cannot be separated
    /// by a slice.
    ///
    /// Measured honestly: posting the setup and then running separately was *also*
    /// atomic on 200 of 200 attempts, because both envelopes are normally queued
    /// before the runner next drains the mailbox. That near-certainty is exactly what
    /// made relying on it a bad idea — a rare separation would produce a lost
    /// keystroke with no error, and nothing would reproduce it. So this test does not
    /// discriminate against the old client pattern; it pins the *runner's* guarantee,
    /// and would fail if the drain loop were ever changed to service one envelope per
    /// iteration.
    #[test]
    fn a_setup_and_its_run_happen_in_the_same_mailbox_turn() {
        let s = session(Speed::Unthrottled);
        // Let the machine get well underway, so it is definitely mid-slice.
        s.run(RunRequest::for_cycles(500_000)).unwrap();

        for _ in 0..200 {
            // The setup records the cycle it ran at; if a slice had executed between
            // the setup and the run, the run would start from a later cycle.
            let observed = Arc::new(Mutex::new(0u64));
            let seen = Arc::clone(&observed);
            let out = s
                .run_with(
                    move |ctx| *seen.lock().unwrap() = ctx.machine.cycles(),
                    RunRequest::for_cycles(1_000),
                )
                .unwrap();
            let at_setup = *observed.lock().unwrap();
            assert_eq!(
                out.cycles - out.cycles_run,
                at_setup,
                "a slice executed between the setup and the run it was paired with"
            );
        }
        s.shutdown();
    }

    /// A run in progress, started on its own thread, and the handle that waits for it.
    fn running(s: &Session, pace: Pace) -> std::thread::JoinHandle<RunOutcome> {
        let s = s.clone();
        std::thread::spawn(move || {
            s.run(RunRequest {
                stops: StopSet::new(),
                max_cycles: Machine::ms_to_cycles(600_000.0),
                pace,
            })
            .unwrap()
        })
    }

    /// Pausing while a run is in progress ends the run then and there, says so, and leaves
    /// the machine still.
    ///
    /// The loop blocked only when paused with *no* run pending. With one pending it ran slices
    /// of one cycle, publishing after each, so a paused machine crept on and kept a core busy,
    /// and the run's caller waited on a run that could never reach its end. Android pauses in
    /// `onStop`, which is exactly when that happens.
    #[test]
    fn pausing_ends_a_run_in_progress_and_the_machine_stays_still() {
        let s = session(Speed::AUTHENTIC);
        let run = running(&s, Pace::AsConfigured);
        std::thread::sleep(std::time::Duration::from_millis(50));
        s.pause();
        let out = run.join().unwrap();
        assert!(matches!(out.reason, StopReason::Paused), "{:?}", out.reason);

        let at = s.with(|c| c.machine.cycles());
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(
            s.with(|c| c.machine.cycles()),
            at,
            "a paused machine does not move"
        );
        assert!(s.view().paused);
        s.shutdown();
    }

    /// A machine slowed far down still answers its mailbox within a few milliseconds.
    ///
    /// A slice is at least 512 cycles, and the pacer slept the whole of one before reading the
    /// mailbox again: at 0.0005x that is over half a second, and at the 1e-6x the parser
    /// accepts, nearly five minutes, during which every frame, button and shutdown waited.
    #[test]
    fn a_machine_slowed_far_down_still_answers_promptly() {
        let s = session(Speed::Ratio(0.0005));
        std::thread::sleep(std::time::Duration::from_millis(50));
        let slowest = (0..6)
            .map(|_| {
                let asked = std::time::Instant::now();
                s.with(|c| c.machine.cpu.pc);
                let took = asked.elapsed();
                std::thread::sleep(std::time::Duration::from_millis(37));
                took
            })
            .max()
            .unwrap();
        assert!(
            slowest < std::time::Duration::from_millis(100),
            "the mailbox waited {slowest:?}"
        );
        // And it still runs as slowly as it was asked to: 0.0005x is 887 cycles a second.
        let at = s.with(|c| c.machine.cycles());
        std::thread::sleep(std::time::Duration::from_millis(400));
        let ran = s.with(|c| c.machine.cycles()) - at;
        assert!(ran < 3_000, "ran {ran} cycles in 0.4 s");
        s.shutdown();
    }

    /// Resume steps off a breakpoint under the program counter however the machine came to be
    /// paused there. Only a stop on the breakpoint itself did: paused there by hand, or with a
    /// breakpoint set where it stood, Resume stopped on it again at once.
    #[test]
    fn resume_steps_off_a_breakpoint_the_machine_was_paused_on() {
        let s = session(Speed::AUTHENTIC);
        s.pause();
        s.with(|c| {
            // NOP, then JR $: a loop that never comes back to 7D00.
            c.machine.write_bytes(0x7D00, &[0x00, 0x18, 0xFE]);
            c.machine.cpu.pc = 0x7D00;
            c.machine.cpu.halted = false;
            c.machine.breakpoints.add(0x7D00);
        });
        s.resume();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let (pc, paused) = s.with(|c| (c.machine.cpu.pc, c.pacer.is_paused()));
        assert_eq!(pc, 0x7D01, "Resume stopped on the breakpoint again");
        assert!(!paused);
        s.shutdown();
    }

    /// A run that another caller's run cancels is told so, not told it ran out of time.
    ///
    /// One run goes at a time, and a second cancels the first. The first was ended with
    /// `Deadline`, the same as a real timeout, so with the chat, an agent and the browser
    /// sharing one machine, a call another caller cut short after a moment read as "did NOT
    /// return within" however long it had been given.
    #[test]
    fn a_run_another_caller_cancels_is_told_so() {
        let s = session(Speed::AUTHENTIC);
        let first = running(&s, Pace::AsConfigured);
        std::thread::sleep(std::time::Duration::from_millis(50));
        let second = s
            .run(RunRequest {
                stops: StopSet::new(),
                max_cycles: Machine::ms_to_cycles(10.0),
                pace: Pace::AsConfigured,
            })
            .unwrap();
        let out = first.join().unwrap();
        assert_eq!(out.reason, StopReason::Cancelled);
        assert_eq!(
            second.reason,
            StopReason::Deadline,
            "the second ran its course"
        );
        s.shutdown();
    }

    /// A turbo run puts the speed back when it ends, but not over a choice made meanwhile.
    ///
    /// It restored the speed it found, which threw away a Pause, a Resume or a new speed that
    /// arrived while it ran: the machine came back running at the old speed.
    #[test]
    fn a_speed_chosen_during_a_turbo_run_is_the_one_kept_afterwards() {
        let s = session(Speed::AUTHENTIC);
        let run = running(&s, Pace::Turbo);
        std::thread::sleep(std::time::Duration::from_millis(50));
        s.set_speed(Speed::Ratio(2.0));
        assert_eq!(
            s.with(|c| c.pacer.speed()),
            Speed::Unthrottled,
            "the run goes on flat out"
        );
        s.pause();
        let out = run.join().unwrap();
        assert!(matches!(out.reason, StopReason::Paused), "{:?}", out.reason);
        assert_eq!(s.with(|c| c.pacer.speed()), Speed::Paused, "the pause held");
        s.resume();
        assert_eq!(
            s.with(|c| c.pacer.speed()),
            Speed::Ratio(2.0),
            "and Resume goes to the speed chosen during the run, not flat out"
        );
        s.shutdown();
    }
    /// The speed the person chose shows through a pause and a turbo run, which is what a front
    /// end saves: saving the speed running at that moment wrote "pause" or "max" to the settings
    /// file, and the next start lost the ratio chosen.
    #[test]
    fn the_chosen_speed_outlasts_a_pause_and_a_turbo_run() {
        let s = session(Speed::Ratio(4.0));
        assert_eq!(s.with(|c| c.chosen_speed()), Speed::Ratio(4.0));
        s.pause();
        assert_eq!(s.with(|c| c.chosen_speed()), Speed::Ratio(4.0), "paused");
        s.resume();
        let run = running(&s, Pace::Turbo);
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(
            s.with(|c| (c.pacer.speed(), c.chosen_speed())),
            (Speed::Unthrottled, Speed::Ratio(4.0)),
            "under a turbo run"
        );
        s.pause();
        run.join().unwrap();
        assert_eq!(
            s.with(|c| c.chosen_speed()),
            Speed::Ratio(4.0),
            "a pause ends it"
        );

        // A machine started paused has chosen nothing but to wait, and resumes at the
        // authentic speed, so that is what it chose.
        let s2 = session(Speed::Paused);
        assert_eq!(s2.with(|c| c.chosen_speed()), Speed::AUTHENTIC);
        s.shutdown();
        s2.shutdown();
    }
}
