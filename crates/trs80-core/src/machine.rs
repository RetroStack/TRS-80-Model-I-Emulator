//! The machine: a CPU, a bus, a schedule, and a run loop.
//!
//! [`Machine`] never sleeps and never reads a clock. It advances to *absolute cycle
//! targets* and reports what happened; pacing against wall-clock time is the host's
//! job. That split is what makes a run reproducible, and it is enforced structurally
//! — this crate is `no_std`, so `Instant` and `sleep` are not even nameable here.

use crate::bus::{Hardware, MachineEvent};
use crate::cassette::{Cassette, TapeImage};
use crate::config::{ConfigError, MachineConfig};
use crate::debug::{Breakpoints, Trace, TraceEntry};
use crate::debug::{WatchHit, Watchpoints};
use crate::disk::Fdc;
use crate::keyboard::{expand_text, InputSource, Key, TypingTiming};
use crate::roms::Roms;
use crate::video::{code_to_char, CellRect, TextEncoding, Video, COLS, ROWS, VRAM_BASE};
use crate::{CPU_HZ, CYCLES_PER_FRAME, CYCLES_PER_RTC_TICK};
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};
use trs80_disk::DiskImage;
use trs80_z80::Cpu;

/// Longest stretch the run loop will execute without checking a periodic stop
/// condition or servicing scheduled work. One video frame keeps predicate latency
/// under 17 ms of emulated time while costing almost nothing.
const SLICE: u64 = CYCLES_PER_FRAME;

/// Something that happens to the machine at a known cycle.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum InputKind {
    Key { key: Key, down: bool },
    ReleaseAll,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ScheduledInput {
    pub at: u64,
    pub source: InputSource,
    pub kind: InputKind,
}

/// A condition that ends a run early.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Stop {
    /// Program counter reaches an address.
    Pc(u16),
    /// The CPU executes `HALT`.
    Halted,
    /// Video RAM differs from the given version.
    ScreenChanged { since: u64 },
    /// The decoded text of a region contains a substring.
    ScreenContains { rect: CellRect, needle: String },
    /// The machine has finished what it was doing and is waiting for a keystroke.
    ///
    /// Two signals together, because neither alone is reliable: video RAM has been
    /// untouched for `quiet_cycles`, *and* the ROM is polling the key matrix at the
    /// rate its tight input loop polls at. Measured on this ROM, the input loop reads
    /// the matrix once every ~112 T-states while a running BASIC program manages one
    /// read per ~850, so the two are eight times apart and easy to tell apart. The
    /// screen alone would call a long silent computation idle; the polling alone
    /// would be fooled by a program that prints while it waits.
    Idle { quiet_cycles: u64 },
    /// The key matrix has been read this many times since the run began.
    KeyboardPolled { times: u64 },
    /// A memory location holds a value.
    MemEquals { addr: u16, value: u8 },
    /// Any armed memory watchpoint fires.
    Watchpoint,
    /// Every scheduled input has been delivered.
    InputDrained,
}

#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct StopSet {
    pub stops: Vec<Stop>,
}

impl StopSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(mut self, s: Stop) -> Self {
        self.stops.push(s);
        self
    }

    fn wants_halt(&self) -> bool {
        self.stops.iter().any(|s| matches!(s, Stop::Halted))
    }

    fn wants_watchpoint(&self) -> bool {
        self.stops.iter().any(|s| matches!(s, Stop::Watchpoint))
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum StopReason {
    /// The cycle deadline was reached without any condition matching.
    Deadline,
    /// A [`Stop`] matched; the index is into the [`StopSet`].
    Condition(usize),
    Breakpoint(u16),
    Watchpoint(WatchHit),
    Halted,
    /// The machine was paused before the run reached its end: someone pressed Pause, or the
    /// app went to the background. Never returned by the machine itself; a host that runs it
    /// a slice at a time ends a run with it, rather than leave the run waiting on a machine
    /// that is not going anywhere.
    Paused,
    /// Another caller asked for a run before this one ended, and one run goes at a time. Never
    /// returned by the machine itself; a host that takes runs from more than one caller ends
    /// the earlier run with it, so its caller is not told it ran out of time.
    Cancelled,
}

impl StopReason {
    /// The durable record this reason deserves, if any.
    ///
    /// `Deadline` is a slice ending, and `Condition` belongs to whoever asked for it. `Halted`
    /// is deliberately not here either: a processor sitting in `HALT` waiting for the real-time
    /// clock is a machine working correctly, `halted` is already published, and holding the
    /// machine for it would change what `until:"halt"` means for every existing caller.
    pub fn cause(&self) -> Option<crate::debug::Cause> {
        match self {
            StopReason::Breakpoint(_) => Some(crate::debug::Cause::Breakpoint),
            StopReason::Watchpoint(h) => Some(crate::debug::Cause::Watchpoint(*h)),
            StopReason::Deadline
            | StopReason::Condition(_)
            | StopReason::Halted
            | StopReason::Paused
            | StopReason::Cancelled => None,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RunOutcome {
    pub reason: StopReason,
    pub cycles_run: u64,
    pub cycles: u64,
}

/// Emulated peripherals that need waking at a particular cycle.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
struct Schedule {
    /// Next real-time clock heartbeat, or `u64::MAX` when there is no clock.
    rtc_at: u64,
}

/// The rate below which keyboard polling means "running", not "waiting".
///
/// The ROM's input loop polls every ~112 T-states; a running BASIC program manages
/// one poll per ~850. Anything faster than one per 300 is the input loop.
const IDLE_POLL_PERIOD: u64 = 300;

pub struct Machine {
    pub cpu: Cpu,
    pub hw: Hardware,
    pub breakpoints: Breakpoints,
    pub trace: Trace,
    inputs: VecDeque<ScheduledInput>,
    sched: Schedule,
    /// Cycle and poll count at the previous slice boundary, so the polling rate over
    /// the slice just executed can be measured.
    poll_mark: (u64, u64),
    /// `polling_hard()` for the last slice that actually executed.
    ///
    /// The live computation measures from `poll_mark`, which is re-marked the instant a
    /// slice ends — so a caller asking between slices measures a zero-width window and
    /// gets `false` whatever the machine is doing. This is the answer from the last
    /// window that had any width.
    last_poll_verdict: bool,
    roms: Roms,
    /// Tape images, held here rather than in the snapshot for the same reason as the
    /// ROM: they are bulk immutable data and a checkpoint should stay cheap.
    tapes: [Option<Arc<TapeImage>>; 2],
    disks: [Option<Arc<DiskImage>>; 4],
    /// Distinguishes a machine that has never run from one that has, so a snapshot
    /// cannot be restored into an incompatible configuration.
    fingerprint: u64,
}

impl Machine {
    pub fn new(cfg: MachineConfig, roms: Roms) -> Result<Self, ConfigError> {
        cfg.validate()?;
        roms.validate()?;
        let fingerprint = fingerprint(&cfg, &roms);
        let mut m = Machine {
            cpu: Cpu::new(),
            hw: Hardware::new(cfg, &roms),
            breakpoints: Breakpoints::new(),
            trace: Trace::default(),
            inputs: VecDeque::new(),
            sched: Schedule { rtc_at: u64::MAX },
            poll_mark: (0, 0),
            last_poll_verdict: false,
            roms,
            tapes: [None, None],
            disks: [None, None, None, None],
            fingerprint,
        };
        m.reset();
        Ok(m)
    }

    /// The ROM images this machine was built with.
    ///
    /// Useful to anything that wants to read a table out of the ROM rather than
    /// hardcode it — the BASIC tokenizer takes its keyword table this way, so it
    /// cannot drift from the machine it is driving.
    pub fn roms(&self) -> &Roms {
        &self.roms
    }

    pub fn config(&self) -> &MachineConfig {
        &self.hw.cfg
    }

    #[inline]
    pub fn cycles(&self) -> u64 {
        self.cpu.cycles
    }

    /// Emulated milliseconds since power-on.
    pub fn millis(&self) -> f64 {
        self.cpu.cycles as f64 * 1000.0 / CPU_HZ as f64
    }

    /// The longest a single request may ask the machine to run for: one hour of
    /// emulated time, which is far past any real use and well short of overflowing a
    /// cycle count.
    pub const MAX_RUN_MS: f64 = 3_600_000.0;

    pub const fn ms_to_cycles(ms: f64) -> u64 {
        // `const fn` cannot use floating point arithmetic in a match, but a plain
        // cast is fine and keeps the conversion in one place.
        //
        // Clamped here rather than at each caller, because `ms` arrives unvalidated
        // from JSON at seven of them. An f64 -> u64 cast saturates, so 1e17 became
        // u64::MAX and the deadline arithmetic downstream overflowed — a panic on the
        // machine thread in debug, and in release a wrapped deadline in the *past*, so
        // a run asking for effectively forever returned instantly instead.
        //
        // NaN casts to 0 and would silently mean "do not run at all", so it is turned
        // into the maximum instead: a request that cannot be read as a duration should
        // not quietly become a no-op.
        if ms.is_nan() {
            return (Self::MAX_RUN_MS * (CPU_HZ as f64) / 1000.0) as u64;
        }
        let ms = if ms < 0.0 {
            0.0
        } else if ms > Self::MAX_RUN_MS {
            Self::MAX_RUN_MS
        } else {
            ms
        };
        (ms * (CPU_HZ as f64) / 1000.0) as u64
    }

    /// Power-on reset: memory comes up as it does at power-on and the CPU begins at
    /// `0000`, which runs `DI / XOR A / JP 0674h`.
    ///
    /// This is the power switch, not the RESET button — that is
    /// [`reset_button`](Self::reset_button), which is an NMI and leaves memory alone.
    ///
    /// Typing still queued ends here: keys not yet pressed never are, and a key that is down
    /// with its release still to come is let go.
    pub fn reset(&mut self) {
        self.cpu.reset();
        self.hw.power_on_memory();
        self.hw.port_ff = 0;
        self.hw.video.wide = false;
        // `video.alt_charset` is deliberately left alone. The character-generator
        // flip-flop is a 74LS74 whose set and reset inputs are both tied idle in the
        // switchable jumper position, so no reset line reaches it — only a port FF
        // write can move it. See `Video::alt_charset`.
        // The relay opens and the latch clears. Tapes stay in their decks, as they
        // would on a real machine, but stop moving.
        self.hw.cassette.reset(self.cpu.cycles);
        // On the Expansion Interface `/SYSRES` reaches exactly two places — the
        // FD1771's `/MR` and the internal expansion connector. So the controller
        // resets and restores its head, while the drive-motor one-shot (`Z33B`, whose
        // `/Clr` is tied high), the drive-select latch it clears, and the timer
        // flip-flops (`Z26A`/`Z26B`, resets tied high too) are all untouched: the
        // motors keep turning through a reset and a pending timer interrupt survives it.
        let select = self
            .hw
            .ei
            .as_ref()
            .map_or(0, |ei| ei.drive_select(self.hw.cycle));
        if let Some(fdc) = &mut self.hw.fdc {
            fdc.reset(select);
        }
        // Scripted typing ends with the power, but a key already down lets go: its release
        // was still in the queue, and dropping that with the rest left the key held in its
        // source's plane, seen at MEM SIZE? and swallowing every later press of it. A key
        // with no release queued is one a person is holding, and stays down until they let go.
        for ev in core::mem::take(&mut self.inputs) {
            match ev.kind {
                InputKind::Key { key, down: false } => self.hw.keyboard.set(ev.source, key, false),
                InputKind::ReleaseAll => self.hw.keyboard.release_all(ev.source),
                InputKind::Key { down: true, .. } => {}
            }
        }
        self.arm_rtc();
    }

    /// The front-panel RESET button, which is wired to the Z80's NMI rather than to
    /// the reset line. The handler at `0066` probes for a floppy controller and, on a
    /// cassette machine, warm-starts BASIC with memory intact.
    pub fn reset_button(&mut self) {
        self.cpu.nmi(&mut self.hw);
        self.hw.cycle = self.cpu.cycles;
    }

    fn arm_rtc(&mut self) {
        self.sched.rtc_at = if self.hw.cfg.ei.is_some_and(|e| e.rtc) {
            self.cpu.cycles + CYCLES_PER_RTC_TICK
        } else {
            u64::MAX
        };
    }

    // ---- input ------------------------------------------------------------------

    pub fn post_input(&mut self, source: InputSource, kind: InputKind) {
        let at = self.cpu.cycles;
        self.schedule_input(ScheduledInput { at, source, kind });
    }

    pub fn schedule_input(&mut self, ev: ScheduledInput) {
        // Kept sorted by cycle. Batches arrive in order, so this is almost always a
        // push to the back.
        let pos = self
            .inputs
            .iter()
            .rposition(|e| e.at <= ev.at)
            .map_or(0, |i| i + 1);
        self.inputs.insert(pos, ev);
    }

    /// Queue a string as keystrokes, returning the cycle at which the last key is
    /// released.
    ///
    /// The caller should run at least that far — see [`TypingTiming`] for why the
    /// gaps are as long as they are.
    pub fn type_text(&mut self, text: &str, timing: &TypingTiming, source: InputSource) -> u64 {
        let (events, end) = expand_text(text, self.cpu.cycles, timing, self.hw.cfg.lowercase_mod);
        for e in events {
            self.schedule_input(ScheduledInput {
                at: e.at,
                source,
                kind: InputKind::Key {
                    key: e.key,
                    down: e.down,
                },
            });
        }
        end
    }

    /// Press and release a chord of keys, returning the cycle of the last release.
    ///
    /// This is how the keys with no character to type are reached — BREAK to
    /// interrupt a running program, CLEAR to wipe the screen, the cursor arrows, or
    /// several keys at once for software that reads the matrix directly.
    pub fn press_keys(&mut self, keys: &[Key], timing: &TypingTiming, source: InputSource) -> u64 {
        let down = self.cpu.cycles;
        let up = down + timing.hold;
        for &key in keys {
            self.schedule_input(ScheduledInput {
                at: down,
                source,
                kind: InputKind::Key { key, down: true },
            });
            self.schedule_input(ScheduledInput {
                at: up,
                source,
                kind: InputKind::Key { key, down: false },
            });
        }
        up
    }

    pub fn press_key(&mut self, key: Key, timing: &TypingTiming, source: InputSource) -> u64 {
        self.press_keys(&[key], timing, source)
    }

    fn next_input_cycle(&self) -> u64 {
        self.inputs.front().map_or(u64::MAX, |e| e.at)
    }

    fn apply_due_inputs(&mut self) {
        while let Some(front) = self.inputs.front() {
            if front.at > self.cpu.cycles {
                break;
            }
            let ev = self.inputs.pop_front().unwrap();
            match ev.kind {
                InputKind::Key { key, down } => self.hw.keyboard.set(ev.source, key, down),
                InputKind::ReleaseAll => self.hw.keyboard.release_all(ev.source),
            }
        }
    }

    fn service_schedule(&mut self) {
        if self.cpu.cycles >= self.sched.rtc_at {
            self.hw.raise_timer_irq();
            // Advance in whole periods so a long slice cannot make the clock drift,
            // and so ticks stay on an exact multiple of the period.
            let period = CYCLES_PER_RTC_TICK;
            let missed = (self.cpu.cycles - self.sched.rtc_at) / period + 1;
            self.sched.rtc_at += missed * period;
        }
    }

    // ---- running ----------------------------------------------------------------

    /// Execute one instruction.
    pub fn step(&mut self) -> u32 {
        self.hw.cycle = self.cpu.cycles;
        self.record_trace();
        let n = self.cpu.step(&mut self.hw);
        self.hw.cycle = self.cpu.cycles;
        // Whatever this instruction touched, it is not news: a step is a deliberate act and
        // the caller watched it happen. Left in place, the hit would surface as a stop on the
        // next run that happens to be watching — minutes later, pointing at an instruction
        // that ran long ago. `run_slice` takes it in the same way, but only when the stop set
        // asked for watchpoints, so stepping is where it would otherwise accumulate.
        self.hw.watch_hit = None;
        self.apply_due_inputs();
        self.service_schedule();
        self.maybe_interrupt();
        n
    }

    fn maybe_interrupt(&mut self) {
        if self.hw.irq_asserted() && self.cpu.irq_accepted() {
            self.cpu.irq(&mut self.hw);
            self.hw.cycle = self.cpu.cycles;
        }
    }

    #[inline]
    fn record_trace(&mut self) {
        if self.trace.enabled() {
            self.trace.push(TraceEntry {
                cycle: self.cpu.cycles,
                pc: self.cpu.pc,
                af: self.cpu.af(),
                bc: self.cpu.bc(),
                de: self.cpu.de(),
                hl: self.cpu.hl(),
            });
        }
    }

    pub fn run_to_cycle(&mut self, target: u64) -> RunOutcome {
        self.run_until(&StopSet::new(), target)
    }

    pub fn run_cycles(&mut self, n: u64) -> RunOutcome {
        // Saturating, not wrapping: a deadline that has already passed would end the
        // run immediately and report Deadline, which reads as a real answer.
        self.run_to_cycle(self.cpu.cycles.saturating_add(n))
    }

    pub fn run_ms(&mut self, ms: f64) -> RunOutcome {
        self.run_cycles(Self::ms_to_cycles(ms))
    }

    /// Run until a stop condition matches or the cycle deadline is reached.
    ///
    /// Conditions that can be tested for free (breakpoints, `HALT`, watchpoints) are
    /// checked every instruction; the rest are checked at slice boundaries, so they
    /// are observed within one frame of emulated time.
    pub fn run_until(&mut self, stops: &StopSet, deadline: u64) -> RunOutcome {
        self.run_slice(stops, deadline, self.cpu.cycles, self.hw.keyboard_polls)
    }

    /// One slice of a longer run, measured from where that run began.
    ///
    /// [`run_until`](Self::run_until) is this with the origin taken as "now", which is
    /// right when a caller drives the machine straight through to a deadline. A host
    /// that slices — as `trs80-host`'s runner does, to stay responsive and to pace —
    /// calls `run_until` repeatedly, and each call would otherwise re-date the run to
    /// the start of the current slice.
    ///
    /// That is not a subtlety. Conditions phrased as "for this long" are then measured
    /// against a window one slice wide instead of the whole run, and a slice is at most
    /// `CYCLES_PER_FRAME` — 29,568 cycles, and 14,192 at authentic speed. `Stop::Idle`
    /// asks for six frames of quiet, so through a `Session` it could never match, at any
    /// speed, however long the caller waited. `Stop::KeyboardPolled` counted from the
    /// wrong place the same way.
    ///
    /// So the origin is a parameter. The runner remembers where its run began and hands
    /// the same pair to every slice.
    pub fn run_slice(
        &mut self,
        stops: &StopSet,
        deadline: u64,
        run_start: u64,
        polls_at_start: u64,
    ) -> RunOutcome {
        // A watched access is reported by the slice that made it or by nothing. One made by a
        // slice that was not watching was left behind, and the next slice that was stopped at
        // an unrelated program counter, the hazard `step` is careful about.
        let watching = stops.wants_watchpoint();
        if !watching {
            self.hw.watch_hit = None;
        }
        let out = self.slice(stops, deadline, run_start, polls_at_start);
        if !watching {
            self.hw.watch_hit = None;
        }
        out
    }

    /// [`run_slice`](Self::run_slice) itself.
    fn slice(
        &mut self,
        stops: &StopSet,
        deadline: u64,
        run_start: u64,
        polls_at_start: u64,
    ) -> RunOutcome {
        let start = run_start;
        self.poll_mark = (self.cpu.cycles, self.hw.keyboard_polls);
        let check_halt = stops.wants_halt();
        let check_watch = stops.wants_watchpoint();
        let has_bp = !self.breakpoints.is_empty();
        // A program counter passes through an address between two instructions, not at
        // the end of a slice, so this one condition has to be tested where breakpoints
        // are. Every other stop describes a state that persists — a screen, an idle
        // machine, a memory value — and is cheap to test once per slice.
        let has_pc = stops.stops.iter().any(|s| matches!(s, Stop::Pc(_)));
        let tracing = self.trace.enabled();

        loop {
            if self.cpu.cycles >= deadline {
                return self.outcome(start, StopReason::Deadline);
            }
            // Never run past the next thing that needs attention.
            let boundary = deadline
                .min(self.next_input_cycle())
                .min(self.sched.rtc_at)
                .min(self.hw.fdc_wake(self.cpu.cycles))
                .min(self.cpu.cycles + SLICE);

            while self.cpu.cycles < boundary {
                if has_bp && self.breakpoints.contains(self.cpu.pc) {
                    return self.outcome(start, StopReason::Breakpoint(self.cpu.pc));
                }
                if has_pc {
                    let pc = self.cpu.pc;
                    if let Some(i) = stops
                        .stops
                        .iter()
                        .position(|s| matches!(s, Stop::Pc(a) if *a == pc))
                    {
                        return self.outcome(start, StopReason::Condition(i));
                    }
                }
                self.hw.cycle = self.cpu.cycles;
                if tracing {
                    self.record_trace();
                }
                self.cpu.step(&mut self.hw);
                // The chip samples INT at the end of every instruction, and a request can
                // rise mid-slice (a Force Interrupt, the end of a transfer) or become
                // takeable mid-slice (the instruction after `EI`). Offered only at the
                // boundary, it waited up to a whole slice. Testing `iff1` first keeps code
                // running with interrupts off, the common case, to two loads.
                if self.cpu.irq_accepted() {
                    self.hw.cycle = self.cpu.cycles;
                    self.maybe_interrupt();
                }
                if check_watch {
                    if let Some(hit) = self.hw.watch_hit.take() {
                        return self.outcome(start, StopReason::Watchpoint(hit));
                    }
                }
                if check_halt && self.cpu.halted {
                    return self.outcome(start, StopReason::Halted);
                }
            }
            self.hw.cycle = self.cpu.cycles;

            self.apply_due_inputs();
            self.service_schedule();
            self.maybe_interrupt();

            if let Some(i) = self.check_stops(stops, start, polls_at_start) {
                return self.outcome(start, StopReason::Condition(i));
            }
            // Recorded before the mark moves: after it, the window is zero wide.
            self.last_poll_verdict = self.polling_hard();
            self.poll_mark = (self.cpu.cycles, self.hw.keyboard_polls);
        }
    }

    /// Whether the machine is sitting in a keyboard-wait loop rather than working.
    ///
    /// The same signal [`Stop::Idle`] uses, and public for the same reason it exists: a
    /// caller reporting what the machine is doing has no other way to tell a program
    /// running from a prompt waiting. Both leave the program counter somewhere in the
    /// ROM and both keep the clock advancing.
    ///
    /// It is a *rate*, so it stays meaningful even when the mark it measures from is
    /// several slices old: the ROM's input loop reads the key matrix roughly every 112
    /// T-states where a running BASIC program manages one read per 850, and the two are
    /// eight times apart. Note this is only half of `Stop::Idle`, which also requires
    /// the screen to have been quiet — that half is there to stop a run ending early
    /// mid-output, which is not a question a status word is answering.
    pub fn waiting_for_a_key(&self) -> bool {
        if self.cpu.cycles > self.poll_mark.0 {
            self.polling_hard()
        } else {
            self.last_poll_verdict
        }
    }

    /// Keyboard reads per cycle over the slice just executed.
    fn polling_hard(&self) -> bool {
        let cycles = self.cpu.cycles.saturating_sub(self.poll_mark.0);
        let polls = self.hw.keyboard_polls.saturating_sub(self.poll_mark.1);
        cycles > 0 && polls.saturating_mul(IDLE_POLL_PERIOD) >= cycles
    }

    fn check_stops(&self, stops: &StopSet, run_start: u64, polls_at_start: u64) -> Option<usize> {
        stops.stops.iter().position(|s| match s {
            Stop::Pc(a) => self.cpu.pc == *a,
            Stop::Halted => self.cpu.halted,
            Stop::ScreenChanged { since } => self.hw.video.version() != *since,
            Stop::ScreenContains { rect, needle } => self
                .text(*rect, TextEncoding::Ascii, false)
                .contains(needle.as_str()),
            Stop::Idle { quiet_cycles } => {
                // The quiet period is measured from the later of the run's start and
                // the last screen write. Measuring from the write alone would let a
                // run that began during an existing lull report "idle" before the
                // machine had done anything at all.
                let quiet_since = self.hw.video.last_write_cycle.max(run_start);
                self.cpu.cycles.saturating_sub(quiet_since) >= *quiet_cycles && self.polling_hard()
            }
            Stop::KeyboardPolled { times } => {
                self.hw.keyboard_polls.saturating_sub(polls_at_start) >= *times
            }
            Stop::MemEquals { addr, value } => self.hw.peek(*addr) == *value,
            Stop::Watchpoint => false, // handled per instruction
            Stop::InputDrained => self.inputs.is_empty(),
        })
    }

    fn outcome(&self, start: u64, reason: StopReason) -> RunOutcome {
        RunOutcome {
            reason,
            // A run dated after the clock has run nothing. The host re-dates a pending run
            // when a restore puts the clock back, but a caller that does not must not panic.
            cycles_run: self.cpu.cycles.saturating_sub(start),
            cycles: self.cpu.cycles,
        }
    }

    // ---- observation ------------------------------------------------------------

    pub fn peek(&self, addr: u16) -> u8 {
        self.hw.peek(addr)
    }

    pub fn poke(&mut self, addr: u16, value: u8) {
        self.hw.cycle = self.cpu.cycles;
        self.hw.poke(addr, value);
    }

    pub fn read_bytes(&self, addr: u16, len: usize) -> Vec<u8> {
        (0..len)
            .map(|i| self.hw.peek(addr.wrapping_add(i as u16)))
            .collect()
    }

    pub fn write_bytes(&mut self, addr: u16, data: &[u8]) {
        for (i, &b) in data.iter().enumerate() {
            self.poke(addr.wrapping_add(i as u16), b);
        }
    }

    pub fn read_u16(&self, addr: u16) -> u16 {
        u16::from_le_bytes([self.peek(addr), self.peek(addr.wrapping_add(1))])
    }

    /// Cursor position as `(column, row)`, read from the video driver's `CURSOR`
    /// pointer at `4020`. The ROM keeps this as an absolute address into video RAM.
    pub fn cursor(&self) -> (u8, u8) {
        let ptr = self.read_u16(0x4020);
        let off = (ptr.wrapping_sub(VRAM_BASE) as usize) % (COLS * ROWS);
        ((off % COLS) as u8, (off / COLS) as u8)
    }

    /// Decode a rectangle of the screen to text.
    ///
    /// With `trim`, trailing blanks are stripped from each line — worth doing for
    /// anything that pays by the token, since a mostly empty screen is mostly padding.
    /// In 32-column mode each character is read once, though it covers two columns
    /// ([`Video::text_codes`](crate::video::Video::text_codes)).
    pub fn text(&self, rect: CellRect, enc: TextEncoding, trim: bool) -> String {
        let mut out = String::with_capacity(rect.w as usize * rect.h as usize + rect.h as usize);
        for row in rect.row..rect.row + rect.h {
            let mut line = String::with_capacity(rect.w as usize);
            let cols = rect.col as usize..(rect.col + rect.w) as usize;
            for code in self.hw.video.text_codes(row as usize, cols) {
                line.push(code_to_char(code, enc));
            }
            if trim {
                line.truncate(line.trim_end().len());
            }
            out.push_str(&line);
            out.push('\n');
        }
        out
    }

    pub fn drain_events(&mut self) -> Vec<MachineEvent> {
        self.hw.events.drain(..).collect()
    }

    /// How many events fell off the front of the queue since this was last asked, because
    /// nothing drained it in time.
    pub fn take_events_dropped(&mut self) -> u64 {
        core::mem::take(&mut self.hw.events_dropped.0)
    }

    // ---- snapshots --------------------------------------------------------------

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            version: SNAPSHOT_VERSION,
            fingerprint: self.fingerprint,
            cpu: self.cpu.clone(),
            hw: self.hw.clone(),
            inputs: self.inputs.iter().copied().collect(),
            sched: self.sched,
        }
    }

    pub fn restore(&mut self, snap: &Snapshot) -> Result<(), SnapshotError> {
        if snap.version != SNAPSHOT_VERSION {
            return Err(SnapshotError::Version(snap.version));
        }
        if snap.fingerprint != self.fingerprint {
            return Err(SnapshotError::ConfigMismatch);
        }
        // The file's own fingerprint field is only a claim. The machine it carries has to be
        // the one it names, and has to hang together, before anything is replaced: a top of
        // RAM past the RAM, a short RAM or a clock at the end of time panicked the machine
        // thread at its first access, which on Android aborts the app.
        if fingerprint(&snap.hw.cfg, &self.roms) != self.fingerprint {
            return Err(SnapshotError::ConfigMismatch);
        }
        // Nor does the fingerprint cover the doubler, the drives, the printer or the video
        // options, and a restore replaces the configuration with the snapshot's: a Percom
        // machine's state file turned a machine without a doubler into one with. So the
        // whole configuration has to match, except how RAM was filled at power-on, which
        // the snapshot's own RAM overrides.
        let mut theirs = snap.hw.cfg.clone();
        theirs.ram_fill = self.hw.cfg.ram_fill;
        if theirs != self.hw.cfg {
            return Err(SnapshotError::ConfigMismatch);
        }
        snap.hw.check().map_err(SnapshotError::Invalid)?;
        if snap.cpu.cycles > CYCLE_CEILING {
            return Err(SnapshotError::Invalid("its clock is past any machine's"));
        }
        self.cpu = snap.cpu.clone();
        // What the debugger is watching for is the debugger's, not the machine's: it stays as
        // it is now, as the breakpoints on `self` do, and a hit the snapshot carried has
        // already been reported. Taken from the hardware wholesale, a restore dropped every
        // watch set since the checkpoint and brought back ones taken away.
        let watch = core::mem::take(&mut self.hw.watch);
        // Nor is the outbox the machine's. What was queued at the checkpoint has been
        // collected since, and restoring it handed it over a second time: a printed byte
        // printed twice. What is queued now happened, and still goes out.
        let events = core::mem::take(&mut self.hw.events);
        let dropped = core::mem::take(&mut self.hw.events_dropped);
        let fill = self.hw.cfg.ram_fill;
        self.hw = snap.hw.clone();
        self.hw.watch = watch;
        self.hw.events = events;
        self.hw.events_dropped = dropped;
        self.hw.cfg.ram_fill = fill;
        self.hw.watch_hit = None;
        // ROM is excluded from snapshots — it is identical for every machine with
        // this fingerprint, and 12K per checkpoint would make the agent's
        // save/try/restore loop needlessly expensive.
        self.hw.attach_rom(&self.roms);
        // Same reasoning for tapes, plus one extra guard: a deck records which tape
        // it was positioned on, so restoring a checkpoint taken before the tape was
        // swapped rewinds cleanly instead of seeking to a meaningless position.
        self.hw.cassette.attach(&self.tapes);
        // And the same again for the drives, whose write overlay *is* in the snapshot:
        // a drive records which disk its patches belong to, so restoring a checkpoint
        // taken before the disk was swapped drops them rather than replaying one disk's
        // writes onto another.
        if let Some(fdc) = &mut self.hw.fdc {
            for (d, image) in fdc.drives.iter_mut().zip(self.disks.iter()) {
                d.attach(image.as_ref());
            }
        }
        self.inputs = snap.inputs.iter().copied().collect();
        self.sched = snap.sched;
        Ok(())
    }

    // ---- cassette -----------------------------------------------------------------

    /// Load a tape into a deck (0 or 1), positioned at the start.
    pub fn insert_tape(&mut self, deck: usize, tape: Arc<TapeImage>) {
        if deck >= self.tapes.len() {
            return;
        }
        self.tapes[deck] = Some(tape.clone());
        let cycle = self.cpu.cycles;
        self.hw.cassette.insert(cycle, deck, tape);
    }

    pub fn eject_tape(&mut self, deck: usize) {
        if deck >= self.tapes.len() {
            return;
        }
        self.tapes[deck] = None;
        let cycle = self.cpu.cycles;
        self.hw.cassette.eject(cycle, deck);
    }

    // ---- floppy ---------------------------------------------------------------

    /// Load a disk into a drive. The head stays where it is, as it does when you swap
    /// disks on a running machine.
    pub fn insert_disk(&mut self, drive: usize, disk: Arc<DiskImage>) {
        if drive >= self.disks.len() {
            return;
        }
        self.disks[drive] = Some(disk.clone());
        if let Some(fdc) = &mut self.hw.fdc {
            fdc.drives[drive].insert(disk);
        }
    }

    pub fn eject_disk(&mut self, drive: usize) {
        if drive >= self.disks.len() {
            return;
        }
        self.disks[drive] = None;
        if let Some(fdc) = &mut self.hw.fdc {
            fdc.drives[drive].eject();
        }
    }

    /// The disk as it now stands: what was mounted, plus everything written to it.
    ///
    /// Built on demand rather than maintained, so the mounted image is never mutated
    /// and a checkpoint restore really does undo disk writes.
    pub fn disk_contents(&self, drive: usize) -> Option<DiskImage> {
        self.hw.fdc.as_ref()?.drives.get(drive)?.contents()
    }

    /// Record that a drive's contents have been written back to their file.
    ///
    /// Everything written folds into the mounted image, so the drive stops reporting
    /// itself dirty. Without this a host could save a disk and every readout would go
    /// on saying it was unsaved — which is how the window came to show an orange
    /// "modified" badge beside a disk it had just written, and how quitting printed a
    /// warning about work that was already on disk.
    pub fn mark_disk_saved(&mut self, drive: usize) {
        let Some(image) = self.disk_contents(drive) else {
            return;
        };
        let image = Arc::new(image);
        if let Some(slot) = self.disks.get_mut(drive) {
            *slot = Some(image.clone());
        }
        if let Some(fdc) = &mut self.hw.fdc {
            if let Some(d) = fdc.drives.get_mut(drive) {
                d.rebase(image);
            }
        }
    }

    /// Whether anything has been written to a drive since its disk went in.
    pub fn disk_dirty(&self, drive: usize) -> bool {
        self.hw
            .fdc
            .as_ref()
            .and_then(|f| f.drives.get(drive))
            .is_some_and(|d| d.dirty())
    }

    pub fn set_disk_write_protect(&mut self, drive: usize, on: bool) {
        if let Some(fdc) = &mut self.hw.fdc {
            if let Some(d) = fdc.drives.get_mut(drive) {
                d.set_write_protect(on);
            }
        }
    }

    pub fn rewind_tape(&mut self, deck: usize) {
        let cycle = self.cpu.cycles;
        self.hw.cassette.rewind(cycle, deck);
    }

    pub fn cassette(&self) -> &Cassette {
        &self.hw.cassette
    }

    pub fn cassette_mut(&mut self) -> &mut Cassette {
        &mut self.hw.cassette
    }

    pub fn video(&self) -> &Video {
        &self.hw.video
    }

    /// The floppy controller, when the Expansion Interface has one fitted.
    pub fn fdc(&self) -> Option<&Fdc> {
        self.hw.fdc.as_ref()
    }

    pub fn fdc_mut(&mut self) -> Option<&mut Fdc> {
        self.hw.fdc.as_mut()
    }

    /// The armed watch ranges. They sit beside the bus, which checks them on every access,
    /// where the [`breakpoints`](Self::breakpoints) sit beside the processor.
    pub fn watchpoints(&self) -> &Watchpoints {
        &self.hw.watch
    }

    pub fn watchpoints_mut(&mut self) -> &mut Watchpoints {
        &mut self.hw.watch
    }

    /// Forget a watch hit no run has taken yet: one recorded while nothing was listening is not
    /// news about a watch armed after it.
    pub fn forget_watch_hit(&mut self) {
        self.hw.watch_hit = None;
    }
}

pub const SNAPSHOT_VERSION: u16 = 3;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub version: u16,
    /// Hash of the configuration and ROM images, so a snapshot cannot be restored
    /// into a machine it does not describe.
    pub fingerprint: u64,
    pub cpu: Cpu,
    pub hw: Hardware,
    inputs: Vec<ScheduledInput>,
    sched: Schedule,
}

impl core::fmt::Debug for Snapshot {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "Snapshot(v{}, {} cycles, fp {:#018X})",
            self.version, self.cpu.cycles, self.fingerprint
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SnapshotError {
    Version(u16),
    ConfigMismatch,
    /// The snapshot does not hang together, and running it would fail at its first access:
    /// a damaged or crafted file. Says what is wrong.
    Invalid(&'static str),
}

impl core::fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            SnapshotError::Version(v) if *v < SNAPSHOT_VERSION => write!(
                f,
                "snapshot format v{v} is from an older build; this build reads \
                 v{SNAPSHOT_VERSION}"
            ),
            SnapshotError::Version(v) => write!(
                f,
                "snapshot format v{v} is from a newer build; this build reads \
                 v{SNAPSHOT_VERSION}, so update to restore it"
            ),
            SnapshotError::ConfigMismatch => f.write_str(
                "snapshot was taken on a machine with a different configuration or ROM set; \
                 restore it on one with the same RAM, interface, drives, doubler, printer and \
                 ROMs",
            ),
            SnapshotError::Invalid(why) => write!(f, "snapshot cannot be restored: {why}"),
        }
    }
}

impl core::error::Error for SnapshotError {}

/// Further than any real run can go: some 20,000 years of emulated time. A clock past it in a
/// snapshot is damage, and adding a slice to it would overflow.
pub(crate) const CYCLE_CEILING: u64 = 1 << 60;

fn fingerprint(cfg: &MachineConfig, roms: &Roms) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    let mut eat = |b: u8| {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    };
    eat(cfg.ram as u8);
    eat(cfg.lowercase_mod as u8);
    eat(cfg.ei.is_some() as u8);
    if let Some(ei) = cfg.ei {
        eat(ei.rtc as u8);
        eat(ei.disk.fitted as u8);
        eat(ei.printer_port as u8);
        eat(ei.rs232 as u8);
    }
    eat(cfg.video.chargen as u8);
    for b in roms
        .system
        .iter()
        .chain(roms.charset.iter())
        .chain(roms.charset_alt.iter().flatten())
    {
        eat(*b);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ms` reaches this from JSON at seven call sites in the agent surface, and an
    /// f64 -> u64 cast saturates rather than wrapping. Without a clamp, 1e17 became
    /// u64::MAX and the deadline arithmetic downstream overflowed: a panic on the
    /// machine thread in debug, and in release a deadline in the *past*, so a run
    /// asking for effectively forever returned instantly.
    #[test]
    fn a_run_length_cannot_overflow_the_cycle_count() {
        let max = Machine::ms_to_cycles(Machine::MAX_RUN_MS);
        for ms in [1e17, 1e300, f64::INFINITY, f64::MAX] {
            assert_eq!(Machine::ms_to_cycles(ms), max, "{ms}");
        }
        // A deadline built from the clamp still fits, from anywhere in a session.
        assert!(u64::MAX - max > CPU_HZ * 60 * 60 * 24);

        // Negative is nothing; NaN is not a duration, so it becomes the maximum
        // rather than silently meaning "do not run".
        assert_eq!(Machine::ms_to_cycles(-1.0), 0);
        assert_eq!(Machine::ms_to_cycles(f64::NAN), max);

        // Ordinary values are untouched.
        assert_eq!(Machine::ms_to_cycles(1000.0), CPU_HZ);
    }

    /// A machine at `0x7000` running `code`, with interrupts off and in mode 1, as the ROM
    /// leaves them, and nothing else going on.
    fn running(cfg: crate::MachineConfig, code: &[u8]) -> Machine {
        let mut m = Machine::new(cfg, crate::Roms::embedded()).expect("a valid machine");
        m.reset();
        for (i, &b) in code.iter().enumerate() {
            m.poke(0x7000 + i as u16, b);
        }
        m.cpu.pc = 0x7000;
        m.cpu.iff1 = false;
        m.cpu.iff2 = false;
        m.cpu.im = 1;
        m
    }

    /// T-states from now until the CPU reaches the mode-1 vector, or `None` within a frame.
    fn until_vector(m: &mut Machine) -> Option<u64> {
        let start = m.cpu.cycles;
        let stops = StopSet::new().with(Stop::Pc(0x0038));
        let out = m.run_until(&stops, start + 40_000);
        matches!(out.reason, StopReason::Condition(_)).then(|| m.cpu.cycles - start)
    }

    /// An interrupt that is waiting when `EI` runs is taken one instruction later, as the chip
    /// takes it, wherever in a slice that falls.
    ///
    /// The run loop offered interrupts only between slices, so a request that rose while
    /// interrupts were off waited for the next slice boundary once `EI` turned them on: up to
    /// 29,568 T-states, a sixtieth of a second, during which the program ran on as if no
    /// interrupt were pending. `Machine::step` has always checked after every instruction.
    #[test]
    fn a_pending_interrupt_is_taken_one_instruction_after_ei() {
        // EI; NOP; JR $.
        let mut m = running(crate::MachineConfig::ei_48k(), &[0xFB, 0x00, 0x18, 0xFE]);
        // The real-time clock ticked while interrupts were off.
        m.hw.ei
            .as_mut()
            .expect("an Expansion Interface")
            .timer_intrq = true;
        let took = until_vector(&mut m).expect("the interrupt was never taken");
        // EI (4) and the NOP after it (4), then the mode-1 acknowledge (13).
        assert!(took <= 21, "taken {took} T-states after EI");
    }

    /// The same for a request the program raises itself mid-slice: a Force Interrupt with
    /// "immediate" set raises INTRQ at once, and a `HALT` after `EI` waits for exactly that.
    #[test]
    fn an_interrupt_the_program_raises_is_taken_before_the_slice_ends() {
        // LD A,0D8h; LD (37ECh),A; EI; HALT.
        let code = [0x3E, 0xD8, 0x32, 0xEC, 0x37, 0xFB, 0x76];
        let mut m = running(crate::MachineConfig::ei_48k_disk(), &code);
        let took = until_vector(&mut m).expect("the interrupt was never taken");
        // 7 + 13 + 4, a HALT cycle or two, and the acknowledge.
        assert!(took <= 60, "taken {took} T-states after the command");
    }

    /// A watched access made by a run that was not watching is not reported by the next run
    /// that is, at whatever address that run happens to be.
    ///
    /// The hit was recorded on every watched access but taken only by a run watching for it,
    /// so one left behind by a call, a typing run or a step over stopped a later run at an
    /// unrelated program counter.
    #[test]
    fn a_hit_from_a_run_that_was_not_watching_does_not_stop_the_next() {
        // LD A,1; LD (7E00h),A; JR $.
        let code = [0x3E, 0x01, 0x32, 0x00, 0x7E, 0x18, 0xFE];
        let mut m = running(crate::MachineConfig::default(), &code);
        m.hw.watch.watch_write(0x7E00, 0x7E00);
        let start = m.cpu.cycles;
        m.run_until(&StopSet::new(), start + 1_000);
        assert_eq!(m.peek(0x7E00), 1, "the write happened");

        let watching = StopSet::new().with(Stop::Watchpoint);
        let out = m.run_until(&watching, m.cpu.cycles + 1_000);
        assert_eq!(
            out.reason,
            StopReason::Deadline,
            "stopped at {:04X}",
            m.cpu.pc
        );
    }

    /// A power cycle part-way through typed text lets go of the key that was down.
    ///
    /// Reset threw away the queue of scheduled key events, releases included, but not the
    /// matrix. A key already pressed lost the release that was coming, stayed down in its
    /// source's plane, was seen by the ROM at MEM SIZE? and swallowed every later press of
    /// the same key. Typing that has not happened yet ends with the power, as it would.
    #[test]
    fn a_reset_mid_typing_leaves_no_key_held() {
        let mut m = Machine::new(crate::MachineConfig::default(), crate::Roms::embedded())
            .expect("a valid machine");
        m.reset();
        let timing = TypingTiming::default();
        m.type_text("AB", &timing, InputSource::Agent);
        // Past the first press, short of its release.
        m.run_cycles(timing.hold / 2);
        assert!(m.hw.keyboard.any_down(), "the first key was never pressed");

        m.reset();
        assert!(
            !m.hw.keyboard.any_down(),
            "a key stayed down through the reset"
        );
        assert!(
            m.inputs.is_empty(),
            "the rest of the typing survived the reset"
        );

        // A key held by another source, with no release queued, is left as it is: a person
        // is still holding it, and their own key-up will come.
        m.hw.keyboard.set(InputSource::Human, Key::Space, true);
        m.type_text("A", &timing, InputSource::Agent);
        m.run_cycles(timing.hold / 2);
        m.reset();
        assert!(m.hw.keyboard.is_down(Key::Space));
        assert!(!m.hw.keyboard.is_down(Key::A));
    }

    /// Swapping the disk in a drive leaves the head where it is, as the documentation says
    /// and as a real drive does.
    ///
    /// `Drive::insert` put the head back on track zero, so after a swap mid-session the
    /// track register said one track and the head sat on another: TRACK ZERO was reported
    /// when it was not true, and the next relative step started from the wrong place.
    #[test]
    fn a_disk_swap_leaves_the_head_where_it_was() {
        let mut m = Machine::new(crate::MachineConfig::ei_48k_disk(), crate::Roms::embedded())
            .expect("a valid machine");
        m.reset();
        m.insert_disk(0, Arc::new(trs80_disk::jv1::blank(40)));
        let fdc = m.hw.fdc.as_mut().expect("a floppy controller");
        fdc.drives[0].seek_to(12);

        m.insert_disk(0, Arc::new(trs80_disk::jv1::blank(40)));
        let fdc = m.hw.fdc.as_ref().expect("a floppy controller");
        assert_eq!(fdc.drives[0].head(), 12);
        // After a Restore the chip shows type I status, which is where TRACK ZERO appears.
        let drive0 = 0x01;
        let status = fdc.status(m.cpu.cycles, drive0);
        assert_eq!(
            status & crate::disk::fdc::status::TRACK_ZERO,
            0,
            "status {status:02X}"
        );
    }

    /// A 32-column screen reads as the characters on it, once each.
    ///
    /// In 32-column mode each character fills two columns, and the text readout walked all
    /// 64, so `HELLO` read as `HHEELLLLOO`: a run waiting for `HELLO` after `CHR$(23)`
    /// never stopped, and an agent reading the screen saw every word doubled.
    #[test]
    fn a_wide_screen_reads_each_character_once() {
        let mut m = Machine::new(crate::MachineConfig::default(), crate::Roms::embedded())
            .expect("a valid machine");
        m.reset();
        for col in 0..COLS as u16 {
            m.poke(VRAM_BASE + col, b' ');
        }
        // The ROM's driver writes the even cells in this mode; the odd ones keep what they had.
        for (i, &c) in b"HELLO".iter().enumerate() {
            m.poke(VRAM_BASE + 2 * i as u16, c);
            m.poke(VRAM_BASE + 2 * i as u16 + 1, b'X');
        }
        let row = CellRect {
            col: 0,
            row: 0,
            w: 64,
            h: 1,
        };
        assert_eq!(m.text(row, TextEncoding::Ascii, true), "HXEXLXLXOX\n");

        m.hw.video.wide = true;
        assert_eq!(m.text(row, TextEncoding::Ascii, true), "HELLO\n");
        let stops = StopSet::new().with(Stop::ScreenContains {
            rect: CellRect::FULL,
            needle: "HELLO".into(),
        });
        let out = m.run_until(&stops, m.cpu.cycles + 1_000);
        assert!(
            matches!(out.reason, StopReason::Condition(_)),
            "{:?}",
            out.reason
        );

        // A rectangle that starts on the right half of a character still shows it.
        let from_odd = CellRect {
            col: 1,
            row: 0,
            w: 5,
            h: 1,
        };
        assert_eq!(m.text(from_odd, TextEncoding::Ascii, true), "HEL\n");
    }

    /// A snapshot restores only onto the machine it was taken on, doubler, drives and
    /// printer included.
    ///
    /// The fingerprint covers the RAM, the cards and the ROMs, not the doubler, the drive
    /// specs, the printer or the video options, and a restore replaced the configuration
    /// wholesale: a Percom machine's state file silently turned a machine without a doubler
    /// into one with.
    /// A snapshot from another build says whether that build was older or newer, and what to
    /// do; one from another machine says what has to match. Both said only "a different
    /// version" or "a different configuration".
    #[test]
    fn a_refused_snapshot_says_what_would_restore_it() {
        use alloc::string::ToString;
        let older = SnapshotError::Version(SNAPSHOT_VERSION - 1).to_string();
        let newer = SnapshotError::Version(SNAPSHOT_VERSION + 1).to_string();
        assert_ne!(older, newer);
        assert!(older.contains("older"), "{older}");
        assert!(newer.contains("newer"), "{newer}");
        let reads = alloc::format!("v{SNAPSHOT_VERSION}");
        assert!(
            older.contains(&reads) && newer.contains(&reads),
            "{older} / {newer}"
        );
        let mismatch = SnapshotError::ConfigMismatch.to_string();
        assert!(
            mismatch.contains("RAM") && mismatch.contains("ROM"),
            "{mismatch}"
        );
    }

    /// A restore brings back the machine, not its outbox. The events queued at the
    /// checkpoint were collected after it, so restoring them handed them over a second time:
    /// a byte the printer had already printed, printed again.
    #[test]
    fn a_restore_does_not_hand_over_collected_events_again() {
        let mut m = Machine::new(crate::MachineConfig::base_16k(), crate::Roms::embedded())
            .expect("a valid machine");
        m.reset();
        m.drain_events();
        m.hw.events.push_back(MachineEvent::PrinterByte(0x41));
        let snap = m.snapshot();
        let collected = m.drain_events();
        assert!(matches!(collected[..], [MachineEvent::PrinterByte(0x41)]));
        m.restore(&snap).expect("its own snapshot");
        assert!(m.drain_events().is_empty(), "the printed byte came back");
    }

    /// A run dated after the clock, as a pending run is when a restore puts the clock back
    /// past its start, has run nothing. Counting it as `cycles - start` underflowed.
    #[test]
    fn a_run_dated_after_the_clock_has_run_nothing() {
        let mut m = Machine::new(crate::MachineConfig::base_16k(), crate::Roms::embedded())
            .expect("a valid machine");
        m.reset();
        let now = m.cycles();
        let out = m.run_slice(&StopSet::new(), now + 1_000, now + 5_000_000, 0);
        assert_eq!(out.cycles_run, 0);
    }

    #[test]
    fn a_snapshot_from_a_machine_with_another_doubler_is_refused() {
        let roms = crate::Roms::embedded;
        let mut percom = crate::MachineConfig::ei_48k_disk();
        if let Some(ei) = percom.ei.as_mut() {
            ei.disk.doubler = crate::Doubler::Percom;
        }
        let mut from = Machine::new(percom.clone(), roms()).expect("a valid machine");
        from.reset();
        let snap = from.snapshot();

        let mut plain = Machine::new(crate::MachineConfig::ei_48k_disk(), roms()).expect("valid");
        plain.reset();
        assert_eq!(plain.restore(&snap), Err(SnapshotError::ConfigMismatch));
        assert_eq!(
            plain.config().ei.unwrap().disk.doubler,
            crate::Doubler::None
        );

        // The same machine restores, and so does one that differs only in how its RAM was
        // filled at power-on, which the snapshot's own RAM overrides anyway.
        let mut same = Machine::new(percom.clone(), roms()).expect("valid");
        assert_eq!(same.restore(&snap), Ok(()));
        let mut refilled = percom.clone();
        refilled.ram_fill = crate::RamFill::Pattern(0x5A);
        assert_ne!(refilled.ram_fill, percom.ram_fill);
        let mut other = Machine::new(refilled, roms()).expect("valid");
        assert_eq!(other.restore(&snap), Ok(()));
    }

    /// Restoring a snapshot keeps the watchpoints set now, as it keeps the breakpoints.
    ///
    /// Watch ranges and the last hit live on the hardware, which a restore replaced
    /// wholesale, so loading a checkpoint dropped every watch set since, brought back ones
    /// taken away, and could revive a hit already reported. Breakpoints live on the machine
    /// and were untouched, so the two halves of the debugger disagreed. What to stop on is
    /// the debugger's, not the machine's.
    #[test]
    fn a_restore_keeps_the_watchpoints_set_now() {
        let mut m = Machine::new(crate::MachineConfig::default(), crate::Roms::embedded())
            .expect("a valid machine");
        m.reset();
        m.hw.watch.watch_write(0x4000, 0x4001);
        m.hw.watch_hit = Some(crate::debug::WatchHit {
            addr: 0x4000,
            write: true,
            value: 1,
        });
        let snap = m.snapshot();

        m.hw.watch.clear();
        m.hw.watch.watch_write(0x5000, 0x5000);
        m.hw.watch_hit = None;
        m.restore(&snap).expect("the snapshot restores");

        assert_eq!(m.hw.watch.list(), [(0x5000, 0x5000, true)]);
        assert_eq!(m.hw.watch_hit, None, "a reported hit came back");
    }
}
