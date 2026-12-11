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
    use super::*;
    use std::time::{Duration, Instant};
    use trs80_core::{CellRect, Stop, StopReason, TextEncoding};

    fn session(speed: Speed) -> Session {
        Session::spawn(MachineConfig::base_16k(), Roms::embedded(), speed).unwrap()
    }

    /// The published view carries the registers, the breakpoints and the watches.
    ///
    /// This is what lets a front end draw a register panel and a gutter full of breakpoint marks
    /// without a mailbox round trip per frame. The desktop debugger window made three of those
    /// per frame before, each blocking the window until the machine thread finished its slice.
    /// A machine thread that panics says why when the session is next used. Its channels
    /// dropped, and every caller got "the emulator thread has stopped" with no cause; the join
    /// at shutdown threw the panic away.
    #[test]
    fn a_machine_thread_that_panics_says_why_it_stopped() {
        let s = Session::spawn(MachineConfig::base_16k(), Roms::embedded(), Speed::Paused).unwrap();
        let first = s
            .try_with(|_| -> u8 { panic!("a mistake, on purpose") })
            .unwrap_err()
            .to_string();
        assert!(first.contains("a mistake, on purpose"), "{first}");
        let later = s.try_with(|_| 1).unwrap_err().to_string();
        assert!(later.starts_with(crate::MACHINE_STOPPED), "{later}");
        assert!(later.contains("a mistake, on purpose"), "{later}");
    }

    #[test]
    fn the_view_carries_enough_to_draw_a_debugger() {
        let s = session(Speed::Paused);
        s.with(|c| {
            c.machine.cpu.pc = 0x7D00;
            c.machine.cpu.sp = 0x7FF0;
            c.machine.breakpoints.add(0x7D10);
            c.machine.breakpoints.add(0x7D04);
            c.machine.hw.watch.watch_write(0x3C00, 0x3FFF);
        });
        // One publish happens per slice; a paused machine publishes before it blocks.
        s.step();
        std::thread::sleep(Duration::from_millis(50));

        let v = s.view();
        assert_eq!(v.regs.sp, 0x7FF0, "the registers ride in the view");
        assert_eq!(
            v.breaks.as_ref(),
            &[0x7D04, 0x7D10],
            "every armed breakpoint, ascending"
        );
        assert_eq!(v.watches.as_ref(), &[(0x3C00, 0x3FFF, true)]);
    }

    /// A breakpoint reached inside a run that puts the machine back afterwards, as an agent's
    /// call does, leaves the machine running and records no stop.
    ///
    /// The teardown restores the processor before the runner looked at where it had stopped,
    /// so the stop was recorded at the address the machine had been put back to, a breakpoint
    /// nobody set, and the machine was paused there, while the call's reply said it was back
    /// as it was.
    #[test]
    fn a_breakpoint_inside_a_call_leaves_the_machine_as_it_was() {
        let s = session(Speed::Unthrottled);
        s.with(|c| {
            // 7D00  CALL 7D10 / RET     7D10  RET
            c.machine.write_bytes(0x7D00, &[0xCD, 0x10, 0x7D, 0xC9]);
            c.machine.poke(0x7D10, 0xC9);
            c.machine.breakpoints.add(0x7D10);
        });
        let saved = std::sync::Arc::new(std::sync::Mutex::new(None));
        let (keep, back) = (saved.clone(), saved);
        let out = s
            .run_around(
                move |ctx| {
                    *keep.lock().unwrap() = Some(ctx.machine.cpu.clone());
                    ctx.machine.cpu.pc = 0x7D00;
                },
                move |ctx| {
                    let cycles = ctx.machine.cpu.cycles;
                    ctx.machine.cpu = back.lock().unwrap().take().unwrap();
                    ctx.machine.cpu.cycles = cycles;
                },
                RunRequest::for_cycles(100_000),
            )
            .unwrap();
        assert_eq!(out.reason, StopReason::Breakpoint(0x7D10));
        let (paused, stop) = s.with(|c| (c.pacer.is_paused(), c.last_stop));
        assert!(!paused, "the machine was parked");
        assert_eq!(stop, None, "a stop was recorded");
        s.shutdown();
    }

    /// Printed output is kept whatever else the machine reports.
    ///
    /// Printer bytes travelled only as events, in queues bounded at both ends and shared with
    /// an event for every write to a port nothing answers. A program that printed and then
    /// wrote to such a port pushed its printout off the front, uncounted, and only the
    /// agent's `events` read, which empties the queue, ever saw it.
    #[test]
    fn printed_bytes_survive_a_flood_of_other_events() {
        let cfg = MachineConfig {
            printer: trs80_core::PrinterConfig::Capture,
            ..MachineConfig::ei_32k()
        };
        let s = Session::spawn(cfg, Roms::embedded(), Speed::Paused).unwrap();
        // 7D00  LD   A,'X'
        // 7D02  LD   (37E8h),A    ; the printer
        // 7D05  LD   BC,10000
        // 7D08  OUT  (0),A        ; a port nothing answers
        // 7D0A  DEC  BC
        // 7D0B  LD   A,B
        // 7D0C  OR   C
        // 7D0D  JR   NZ,7D08
        // 7D0F  HALT
        s.with(|c| {
            c.machine.write_bytes(
                0x7D00,
                &[
                    0x3E, b'X', 0x32, 0xE8, 0x37, 0x01, 0x10, 0x27, 0xD3, 0x00, 0x0B, 0x78, 0xB1,
                    0x20, 0xF9, 0x76,
                ],
            );
            c.machine.cpu.pc = 0x7D00;
        });
        s.run(RunRequest::for_cycles(2_000_000)).unwrap();

        let (printed, dropped) = s.with(|c| (c.printer.transcript().to_vec(), c.events_dropped));
        assert_eq!(printed, b"X", "the printout was lost");
        assert!(
            dropped > 0,
            "the flood pushed events out without counting them"
        );
        // A paused machine publishes before it blocks on the mailbox again.
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(s.view().printer.held, 1, "the view says how much is held");
        s.shutdown();
    }

    /// Wait until the machine is at rest, up to five seconds.
    fn settle(s: &Session) {
        std::thread::sleep(Duration::from_millis(20));
        wait_view(s, |v| v.paused);
    }

    /// Wait until what the machine publishes says `done`, up to five seconds.
    fn wait_view(s: &Session, done: impl Fn(&MachineView) -> bool) {
        let mut waited = Duration::ZERO;
        while !done(&s.view()) && waited < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
            waited += Duration::from_millis(10);
        }
    }

    /// Step over a call runs the whole subroutine and stops on the instruction after it.
    ///
    /// The case that makes stepping through a program usable at all: a program that calls a
    /// routine, stepped with a plain Step, dives into it and stays there. And the stop it comes to
    /// is reported as an ordinary pause, not as a breakpoint nobody placed.
    #[test]
    fn step_over_runs_a_call_and_stops_after_it() {
        let s = session(Speed::Paused);
        // 7D00  CALL 7D10     ; the call to step over
        // 7D03  INC  A        ; where step over must stop
        // 7D10  LD   A,42h
        // 7D12  RET
        s.with(|c| {
            c.machine.write_bytes(0x7D00, &[0xCD, 0x10, 0x7D, 0x3C]);
            c.machine.write_bytes(0x7D10, &[0x3E, 0x42, 0xC9]);
            c.machine.cpu.pc = 0x7D00;
            c.machine.cpu.sp = 0x7F00;
        });

        s.step_over();
        settle(&s);

        let v = s.view();
        assert_eq!(v.pc, 0x7D03, "stopped on the instruction after the call");
        assert_eq!(v.regs.af >> 8, 0x42, "and the subroutine did run");
        assert!(
            v.stopped.is_none(),
            "the end of a step is not a breakpoint stop"
        );
        assert!(
            !s.with(|c| c.machine.breakpoints.contains(0x7D03)),
            "the one-shot is gone once it has done its job"
        );
    }

    /// Step over `RST 08h` comes back after the byte Level II puts behind it.
    ///
    /// The ROM's `RST 08h` (SYNCHR) checks the next character of a statement against the byte
    /// that follows the restart and returns past that byte. The one-shot went one byte on,
    /// where nothing ever returns, so the machine ran on past the step.
    #[test]
    fn step_over_rst_08_stops_after_the_inline_byte() {
        let s = session(Speed::Paused);
        s.with(|c| {
            // 0008 is `JP 4000h`; the relay there skips the byte behind the restart and
            // returns, as SYNCHR does when the character matches.
            c.machine.write_bytes(0x4000, &[0xE3, 0x23, 0xE3, 0xC9]); // EX (SP),HL; INC HL; EX (SP),HL; RET
            c.machine.write_bytes(0x7D00, &[0xCF, 0x41, 0x00, 0x00]); // RST 08h; DEFB 'A'; NOP; NOP
            c.machine.cpu.pc = 0x7D00;
            c.machine.cpu.sp = 0x7F00;
        });
        s.step_over();
        settle(&s);
        let v = s.view();
        assert!(v.paused, "the step came to rest");
        assert_eq!(v.pc, 0x7D02, "after the inline byte");
        assert!(
            !s.with(|c| c.machine.breakpoints.contains(0x7D01)
                || c.machine.breakpoints.contains(0x7D02)),
            "both one-shots are gone"
        );
    }

    /// A step over on an ordinary instruction is a step.
    #[test]
    fn step_over_on_anything_else_is_a_step() {
        let s = session(Speed::Paused);
        s.with(|c| {
            c.machine.write_bytes(0x7D00, &[0x3C, 0x3C]); // INC A, INC A
            c.machine.cpu.pc = 0x7D00;
        });
        s.step_over();
        settle(&s);
        assert_eq!(s.view().pc, 0x7D01, "one instruction, no more");
    }

    /// A step over leaves a breakpoint somebody already had at the return address where it was.
    #[test]
    fn step_over_keeps_a_breakpoint_that_was_already_there() {
        let s = session(Speed::Paused);
        s.with(|c| {
            c.machine.write_bytes(0x7D00, &[0xCD, 0x10, 0x7D, 0x3C]);
            c.machine.write_bytes(0x7D10, &[0xC9]);
            c.machine.cpu.pc = 0x7D00;
            c.machine.cpu.sp = 0x7F00;
            c.machine.breakpoints.add(0x7D03);
        });
        s.step_over();
        settle(&s);
        assert_eq!(s.view().pc, 0x7D03);
        assert!(
            s.with(|c| c.machine.breakpoints.contains(0x7D03)),
            "the user's own breakpoint must survive the step over that passed through it"
        );
    }

    /// A breakpoint the machine reaches parks it, instead of spinning a core for ever.
    ///
    /// This is the defect, stated as work *not* done rather than as CPU time, which a test
    /// cannot measure portably. Before: `run_to_cycle` returned `Breakpoint` after zero cycles,
    /// the outcome was discarded, the pacer found its deadline already behind it and never
    /// slept, and the loop ran flat out with `paused` false and nothing saying why.
    #[test]
    fn a_breakpoint_reached_while_free_running_parks_the_machine() {
        let s = session(Speed::Unthrottled);
        // 03E3 is the ROM's keyboard driver — the boot sequence reaches it almost at once.
        s.with(|c| {
            c.machine.breakpoints.add(0x03E3);
        });

        wait_view(&s, |v| v.stopped.is_some());

        let view = s.view();
        let stop = view
            .stopped
            .expect("the machine should have stopped at the breakpoint");
        assert_eq!(stop.at, 0x03E3, "it stopped somewhere else");
        assert!(
            matches!(stop.cause, trs80_core::debug::Cause::Breakpoint),
            "the cause should be the breakpoint, not {:?}",
            stop.cause
        );
        assert!(
            view.paused,
            "a machine held at a breakpoint is paused, and must say so"
        );
        assert_eq!(
            view.pc, 0x03E3,
            "stopped before the instruction, not after it"
        );

        // And it is genuinely at rest: no cycles go by while it is held. That is the half of
        // the bug a reader cannot see — it used to hold *by running as fast as it could*.
        let before = s.view().cycles;
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(
            before,
            s.view().cycles,
            "a parked machine must not be executing"
        );
    }

    /// Letting a held machine go makes progress, rather than stopping on the same address.
    ///
    /// The reason this needs a test at all: a breakpoint is tested *before* the instruction at
    /// the program counter, and nothing suppresses the one already under it — so a plain resume
    /// returned `Breakpoint` again after zero cycles. Every Resume button in the project would
    /// have appeared to do nothing.
    #[test]
    fn letting_a_held_machine_go_gets_past_the_breakpoint() {
        let s = session(Speed::Unthrottled);
        s.with(|c| {
            c.machine.breakpoints.add(0x03E3);
        });
        wait_view(&s, |v| v.stopped.is_some());
        assert!(s.view().stopped.is_some(), "never reached the breakpoint");
        let held_at = s.view().cycles;

        s.resume();
        std::thread::sleep(Duration::from_millis(100));

        assert!(
            s.view().cycles > held_at,
            "resuming from a breakpoint must execute something"
        );
        // Still armed: continuing past a breakpoint does not disarm it, so a loop stops again.
        assert!(
            s.with(|c| c.machine.breakpoints.contains(0x03E3)),
            "continuing must not disarm the breakpoint"
        );
    }

    /// A stop is withdrawn once the program counter is moved away from it.
    ///
    /// Pausing keeps the record, since a stop is a pause — so moving a paused machine's program
    /// counter (a program loaded to stop at its entry, a reset, a restored state) used to leave
    /// "stopped at breakpoint 03E3" published over a machine standing somewhere else.
    #[test]
    fn a_stop_is_withdrawn_once_the_machine_is_moved_away_from_it() {
        let s = session(Speed::Unthrottled);
        s.with(|c| {
            c.machine.breakpoints.add(0x03E3);
        });
        wait_view(&s, |v| v.stopped.is_some());
        assert!(s.view().stopped.is_some(), "never reached the breakpoint");

        s.with(|c| c.machine.cpu.pc = 0x7D00);
        wait_view(&s, |v| v.pc == 0x7D00);
        let view = s.view();
        assert_eq!(view.pc, 0x7D00, "the move was published");
        assert!(view.paused, "and the machine is still paused");
        assert_eq!(
            view.stopped, None,
            "but no longer stopped at a breakpoint it has been taken away from"
        );
    }

    /// A turbo run taken while the machine is paused does not change what Resume does.
    ///
    /// The trap: the turbo override used to go through `set_speed`, which remembers the speed
    /// to resume at. Putting `Speed::Paused` back afterwards does not update that memory, so the
    /// override stuck and the next Resume ran the machine flat out instead of at 1.77 MHz.
    #[test]
    fn a_turbo_run_leaves_the_speed_a_resume_will_choose_alone() {
        let s = session(Speed::AUTHENTIC);
        s.pause();
        std::thread::sleep(Duration::from_millis(20));

        let _ = s.run(RunRequest::for_cycles(10_000).paced());
        s.resume();
        std::thread::sleep(Duration::from_millis(20));

        assert_eq!(
            s.view().speed,
            Speed::AUTHENTIC,
            "Resume should restore the speed that was chosen, not a run's override"
        );
    }

    #[test]
    fn a_session_boots_and_can_be_inspected_from_another_handle() {
        let s = session(Speed::Unthrottled);
        let out = s
            .run(RunRequest::until(
                StopSet::new().with(Stop::ScreenContains {
                    rect: CellRect::FULL,
                    needle: "MEM SIZE".into(),
                }),
                Machine::ms_to_cycles(3000.0),
            ))
            .unwrap();
        assert!(matches!(out.reason, StopReason::Condition(_)));

        // A second handle — this is what hybrid mode is.
        let other = s.clone();
        let text = other.screen_text(CellRect::FULL, TextEncoding::Ascii, true);
        assert!(text.contains("MEM SIZE"), "{text}");

        // And the published view agrees without touching the machine thread.
        assert!(other.view().cycles > 0);
        s.shutdown();
    }

    /// `cycles_run` is the difference between where the machine ended and where the
    /// run started — and a teardown can move the end backwards. Restoring a snapshot
    /// rewinds `cpu.cycles` (the recorder in cassette.rs:167 guards against exactly
    /// this), and the teardown runs *before* the subtraction, so the plain `-` here
    /// panicked in a debug build and wrapped to something near `u64::MAX` in a release
    /// one — a number that then went out over the wire as a cycle count.
    /// `Stop::Idle` asks for six frames of quiet. A slice is at most one frame — and
    /// only 14,192 cycles at authentic speed — so while every slice re-dated the run to
    /// its own start, the condition could not match at any speed, however long the
    /// caller waited. Every `until:"idle"` through this crate reported a timeout and
    /// burned its whole budget.
    ///
    /// This is the test the repository did not have: `Stop::Idle` is used by four files,
    /// and all four drive `Machine` directly with one long deadline, which is the case
    /// that always worked.
    #[test]
    fn an_idle_machine_is_noticed_through_a_session() {
        let s = session(Speed::Unthrottled);
        s.run(RunRequest::until(
            StopSet::new().with(Stop::ScreenContains {
                rect: CellRect::FULL,
                needle: "MEM SIZE".into(),
            }),
            Machine::ms_to_cycles(3000.0),
        ))
        .unwrap();

        let budget = Machine::ms_to_cycles(20_000.0);
        let out = s
            .run(RunRequest::until(
                StopSet::new().with(Stop::Idle {
                    quiet_cycles: trs80_core::CYCLES_PER_FRAME * 6,
                }),
                budget,
            ))
            .unwrap();
        assert!(
            matches!(out.reason, StopReason::Condition(_)),
            "a machine waiting at the prompt is idle, but the run reported {:?}",
            out.reason
        );
        // And it stopped when it noticed, rather than running to the deadline — which
        // is what "reported a timeout" cost every caller in emulated time.
        assert!(
            out.cycles_run < budget / 2,
            "took {} of a {budget}-cycle budget",
            out.cycles_run
        );
        s.shutdown();
    }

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
