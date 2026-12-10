//! The machine thread's main loop.
//!
//! One loop serves every mode: paced for a human at the window, unthrottled for an
//! agent, paused for the debugger, and a long predicate-driven run in the middle of
//! any of them. There is deliberately no second run loop for headless operation —
//! that is how the two would drift apart.

use crate::cassette::TapeHost;
use crate::disk::DiskHost;
use crate::pacer::{Pacer, Speed};
use crate::serial::SerialHost;
use crate::{
    Around, CassetteView, Ctx, DiskSlot, DiskView, Envelope, Job, MachineView, Pace, RunRequest,
};
use arc_swap::ArcSwap;
use crossbeam_channel::{Receiver, Sender};
use std::collections::BTreeMap;
use std::sync::Arc;
use trs80_core::{Machine, RunOutcome, StopReason, StopSet};

/// A run the loop is working through, sliced so that other commands still get served.
struct PendingRun {
    stops: StopSet,
    deadline: u64,
    reply: Sender<RunOutcome>,
    started_at: u64,
    /// Keyboard polls at the moment the run began. Carried for the same reason
    /// `started_at` is: `Stop::KeyboardPolled` counts from the start of the *run*, and
    /// this loop hands the machine one slice at a time.
    polls_at_start: u64,
    /// Whether the run overrode the speed, which `Ctx::end_override` puts back when it ends.
    overrides: bool,
    /// Work to do the moment the run finishes, before another slice can execute.
    after: Option<Job>,
}

impl PendingRun {
    /// Keep the run's dates true to the clock across a job that moved it from `before` to
    /// `after`, each a cycle count and a keyboard-poll count. A restore can put the clock back
    /// past the run's start, which left the run beginning in the future; its dates go back by
    /// as much, so what it has run and what it has left stay what they were. A job that runs
    /// the machine forward is part of the run, as it always was.
    fn clock_moved(&mut self, before: (u64, u64), after: (u64, u64)) {
        let back = before.0.saturating_sub(after.0);
        if back == 0 {
            return;
        }
        self.started_at = self.started_at.saturating_sub(back);
        self.deadline = self.deadline.saturating_sub(back);
        self.polls_at_start = self
            .polls_at_start
            .saturating_sub(before.1.saturating_sub(after.1));
    }
}

/// Run a mailbox job, keeping a pending run's dates true if it puts the clock back.
fn serve(ctx: &mut Ctx, pending: &mut Option<PendingRun>, job: Job) {
    let clock = |ctx: &Ctx| (ctx.machine.cycles(), ctx.machine.hw.keyboard_polls);
    let before = clock(ctx);
    job(ctx);
    if let Some(p) = pending {
        p.clock_moved(before, clock(ctx));
    }
}

pub(crate) fn run(
    machine: Machine,
    speed: Speed,
    rx: Receiver<Envelope>,
    view: Arc<ArcSwap<MachineView>>,
    setup: Option<Job>,
) {
    let cycles = machine.cycles();
    let mut ctx = Ctx {
        machine,
        pacer: Pacer::new(speed, cycles),
        checkpoints: BTreeMap::new(),
        events: Vec::new(),
        tape: TapeHost::default(),
        disk: DiskHost::default(),
        serial: SerialHost::default(),
        printer: crate::printer::PrinterHost::default(),
        events_dropped: 0,
        audio: None,
        resume_speed: if speed == Speed::Paused {
            Speed::AUTHENTIC
        } else {
            speed
        },
        overriding: None,
        last_stop: None,
        once: Vec::new(),
    };
    // Before the first slice, not merely before the first message: anything that has
    // to be true at power-on cannot be posted through the mailbox.
    if let Some(job) = setup {
        job(&mut ctx);
    }
    let mut pending: Option<PendingRun> = None;
    // The address the machine is being held at, if it stopped on a breakpoint there.
    //
    // This is the whole of "continue means step off the breakpoint first", and it lives here
    // rather than in a front end because a breakpoint is tested *before* the instruction at the
    // program counter and nothing suppresses the one already under it. A bare resume would
    // return `Breakpoint` after zero cycles, for ever — so every Resume button, the play button
    // on both phones, an agent's run request and a freshly loaded program that starts on a
    // breakpoint would each appear to do nothing. One check here fixes all of them, and no
    // front end has to know.
    let mut hold_at: Option<u16> = None;
    // Built once: a `StopSet` owns a `Vec`, and this is per slice.
    //
    // The empty one is the ordinary case. The other exists because `run_slice` only takes a
    // watch hit when the stop set asked for watchpoints — and the free-running path passed an
    // empty set, so every watchpoint anyone set was ignored unless an agent run happened to be
    // in flight. Inferred from the armed ranges, the way the agent's own run infers it, rather
    // than made a setting nobody would find.
    //
    // Deliberately not `Stop::Halted`: a processor sitting in `HALT` waiting for the real-time
    // clock is a machine working correctly, and `halted` is already published.
    let nothing = StopSet::new();
    let watching = StopSet::new().with(trs80_core::Stop::Watchpoint);

    loop {
        // 1. Drain the mailbox without blocking.
        loop {
            match rx.try_recv() {
                Ok(Envelope::Job(job)) => serve(&mut ctx, &mut pending, job),
                Ok(Envelope::Run(jobs, req, reply)) => {
                    start_run(&mut ctx, &mut pending, jobs, req, reply)
                }
                Ok(Envelope::Shutdown) => return,
                Err(crossbeam_channel::TryRecvError::Empty) => break,
                Err(crossbeam_channel::TryRecvError::Disconnected) => return,
            }
        }

        // 2. Paused: a run in progress ends now, and the loop blocks on the mailbox rather
        //    than spin a core.
        //
        //    It used to block only with no run pending. With one, it ran slices of one cycle
        //    and published after each, so a paused machine crept on at full CPU while the
        //    run's caller waited on a run that could not reach its end.
        if ctx.pacer.is_paused() {
            if let Some(p) = pending.take() {
                finish(&mut ctx, p, StopReason::Paused);
            }
        }
        if ctx.pacer.is_paused() && pending.is_none() {
            // However it came to be paused, Resume steps off a breakpoint under the program
            // counter first, as it does after a stop on one. A breakpoint is tested before its
            // instruction, so paused there by hand, or with one set where it stood, the machine
            // stopped on it again the moment it was let go. Taken again after every job, so it
            // is the program counter as Resume finds it.
            hold_at = Some(ctx.machine.cpu.pc);
            publish(&ctx, &view, false);
            match rx.recv() {
                Ok(Envelope::Job(job)) => job(&mut ctx),
                Ok(Envelope::Run(jobs, req, reply)) => {
                    start_run(&mut ctx, &mut pending, jobs, req, reply)
                }
                Ok(Envelope::Shutdown) | Err(_) => return,
            }
            continue;
        }

        // 3. Ahead of real time, the machine waits, a slice's worth of sleep at a time with the
        //    mailbox read between, so it answers within milliseconds at any speed. Running on
        //    instead would run it faster than it was asked to go.
        if ctx.pacer.ahead(ctx.machine.cycles()) {
            ctx.pacer.sleep_until(ctx.machine.cycles());
            continue;
        }

        // 4. Run one slice, never past a pending run's deadline.
        let now = ctx.machine.cycles();
        let mut target = ctx.pacer.slice_target(now);
        if let Some(p) = &pending {
            target = target.min(p.deadline);
        }
        // `run_slice`, not `run_until`: the run began when the request arrived, and
        // this is one slice of it. `run_until` would re-date it to now, which makes
        // every "quiet for this long" condition measure against a single slice.
        // Step off a breakpoint the machine is being held on, before anything else can look
        // at it. Reached on every path that lets the machine go — a Resume button, an agent's
        // run request, a program loaded to start at an address that has a breakpoint on it —
        // because they all end up here.
        if let Some(at) = hold_at.take() {
            if ctx.machine.cpu.pc == at && ctx.machine.breakpoints.contains(at) {
                // `step` ignores breakpoints, which is exactly what makes it the right first
                // move. One instruction, then the slice below runs normally and will stop again
                // at the next breakpoint it reaches — including this one, next time round.
                ctx.machine.step();
            }
        }

        let outcome = match pending.as_ref() {
            Some(p) => {
                let (stops, from, polls) = (&p.stops, p.started_at, p.polls_at_start);
                ctx.machine.run_slice(stops, target, from, polls)
            }
            None => {
                let stops = if ctx.machine.hw.watch.is_empty() {
                    &nothing
                } else {
                    &watching
                };
                let polls = ctx.machine.hw.keyboard_polls;
                ctx.machine.run_slice(stops, target, now, polls)
            }
        };

        // 5. Finish the pending run if it is done.
        //
        // A run with a teardown, an agent's call, puts the machine back as it was, so a stop it
        // ran into is reported in its reply and nowhere else. Read after the teardown, the
        // program counter was the restored one: the stop was recorded at an address with no
        // breakpoint on it, and the machine was parked there.
        let mut put_back = false;
        if let Some(p) = &pending {
            let done = !matches!(outcome.reason, StopReason::Deadline)
                || ctx.machine.cycles() >= p.deadline;
            if done {
                let p = pending.take().unwrap();
                put_back = p.after.is_some();
                finish(&mut ctx, p, outcome.reason.clone());
            }
        }

        // 5b. A stop the machine decided on for itself is recorded, and the machine parked.
        //
        // Without this the loop spun a core flat out: a breakpoint is tested before the
        // instruction at the program counter, so the machine did not advance, nothing cleared
        // the condition, the next slice returned the same stop after zero cycles, and the pacer
        // — seeing an unchanged cycle count with a deadline already behind it — never slept.
        // `paused` stayed false, the measured speed collapsed, and no front end was told why.
        //
        // After the pending run's reply and its speed restore, not before: restoring a run's
        // speed would otherwise undo the pause taken here.
        if let Some(cause) = outcome.reason.cause().filter(|_| !put_back) {
            let at = ctx.machine.cpu.pc;
            // Reaching a step over's own one-shot is the end of a step, not a breakpoint anybody
            // set, so it is not reported as one: the machine simply comes to rest there, and a
            // front end following the program counter shows the line. Saying "stopped at
            // breakpoint" for a breakpoint the reader never placed would be a small lie.
            let stepped_over = matches!(cause, trs80_core::debug::Cause::Breakpoint)
                && ctx.once.iter().any(|&(o, was)| o == at && !was);
            // A step over's breakpoint has done its one job whether it was reached or something
            // else stopped the machine first — a breakpoint inside the subroutine, say. Either way
            // it goes, unless somebody had one there already; leaving it would stop a later
            // continue at the return address for no reason the reader could see.
            ctx.cancel_once();
            if !stepped_over {
                ctx.last_stop = Some(trs80_core::debug::Stopped {
                    cause,
                    at,
                    cycle: ctx.machine.cycles(),
                });
            }
            // Held only if a breakpoint is still there to step off; the one-shot has just gone.
            if ctx.machine.breakpoints.contains(at) {
                hold_at = Some(at);
            }
            ctx.pause();
        }

        // 6. Publish, collect side-channel output, then pace.
        //
        // The cassette log is drained straight from the machine rather than through
        // the MachineEvent ring, because that ring is lossy by design and audio and
        // tape recording cannot be built on a stream with holes in it.
        let (cas, dropped) = ctx.machine.cassette_mut().out.take();
        if !cas.is_empty() || dropped > 0 {
            let now = ctx.machine.cycles();
            let speed = ctx.pacer.speed();
            ctx.tape.feed(&cas, dropped);
            if let Some(a) = &mut ctx.audio {
                a.feed(&cas, now, speed);
            }
        } else if let Some(a) = &mut ctx.audio {
            // Still advance the audio clock through silence, or a quiet passage
            // becomes a gap that the device underruns on.
            let (now, speed) = (ctx.machine.cycles(), ctx.pacer.speed());
            a.feed(&[], now, speed);
        }

        // The serial line moves once a slice, in both directions. Nothing here is
        // paced by the host clock: the card decides when a byte has finished arriving.
        ctx.serial.pump(&mut ctx.machine);

        let drained = ctx.machine.drain_events();
        // The printout is kept apart, where the rest of the traffic cannot push it out.
        ctx.printer.capture(&drained);
        ctx.events_dropped += ctx.machine.take_events_dropped();
        ctx.events.extend(drained);
        // Keep the buffer bounded for front-ends that never collect, and count what goes.
        if ctx.events.len() > 8192 {
            let drop = ctx.events.len() - 8192;
            ctx.events.drain(..drop);
            ctx.events_dropped += drop as u64;
        }
        publish(&ctx, &view, pending.is_some());
        ctx.pacer.sleep_until(ctx.machine.cycles());
    }
}

/// End a run: its teardown, its speed, then its reply.
///
/// The teardown comes before anything else, and in particular before the next slice: it
/// exists precisely because the machine must not be left as the run left it.
fn finish(ctx: &mut Ctx, p: PendingRun, reason: StopReason) {
    if let Some(job) = p.after {
        job(ctx);
    }
    if p.overrides {
        ctx.end_override();
    }
    let _ = p.reply.send(RunOutcome {
        reason,
        cycles_run: ctx.machine.cycles().saturating_sub(p.started_at),
        cycles: ctx.machine.cycles(),
    });
}

fn start_run(
    ctx: &mut Ctx,
    pending: &mut Option<PendingRun>,
    jobs: Around,
    req: RunRequest,
    reply: Sender<RunOutcome>,
) {
    // One run at a time. A second request cancels the first rather than queueing
    // behind it, which is what a caller retrying after a timeout expects.
    if let Some(old) = pending.take() {
        // A cancelled run still has to be put back: its teardown is what undoes
        // whatever its setup did. It is told it was cancelled: told it ran out of time, a
        // caller another one cut short reported a timeout that never happened.
        finish(ctx, old, StopReason::Cancelled);
    }

    // The setup and the run happen together, with no slice between them; that is the
    // whole point of the pairing.
    if let Some(job) = jobs.before {
        job(ctx);
    }

    let started_at = ctx.machine.cycles();
    let polls_at_start = ctx.machine.hw.keyboard_polls;
    let overrides = match req.pace {
        Pace::Turbo if ctx.pacer.speed() != Speed::Unthrottled => {
            // `override_speed`, not `set_speed`: this is a speed for the duration of one run
            // and must not become the speed a later Resume chooses. See its doc comment.
            ctx.override_speed(Speed::Unthrottled);
            true
        }
        _ => {
            // A paced run on a paused machine would never finish; treat the request
            // as an implicit resume.
            if ctx.pacer.is_paused() {
                ctx.resume();
            }
            false
        }
    };

    // Every run stops on an armed watchpoint, after the setup that may have armed it. Only the
    // agent's `trs80_run` asked for it, so a call, typing, a settle or a step over ran past the
    // watched access, and the hit it left behind stopped a later run somewhere unrelated.
    let mut stops = req.stops;
    if !ctx.machine.hw.watch.is_empty() {
        stops = stops.with(trs80_core::Stop::Watchpoint);
    }

    *pending = Some(PendingRun {
        stops,
        // Saturating: max_cycles comes from a caller-supplied duration.
        deadline: started_at.saturating_add(req.max_cycles),
        reply,
        started_at,
        polls_at_start,
        overrides,
        after: jobs.after,
    });
}

fn publish(ctx: &Ctx, view: &ArcSwap<MachineView>, running_job: bool) {
    let mut v = build_view(&ctx.machine, &ctx.pacer, running_job, ctx.last_stop);
    v.cassette = cassette_view(ctx);
    v.disk = disk_view(ctx);
    v.printer = crate::PrinterView {
        held: ctx.printer.transcript().len(),
        dropped: ctx.printer.dropped(),
    };
    v.serial = crate::SerialView {
        endpoint: ctx.serial.endpoint().kind(),
        sent: ctx.serial.transcript().len() as u64 + ctx.serial.dropped(),
        received: ctx.serial.received().len() as u64 + ctx.serial.received_dropped(),
    };
    view.store(Arc::new(v));
}

/// What is in the decks right now.
///
/// Public for the same reason [`disk_view`] is, and it is worth stating twice: a
/// caller that has just changed something cannot use the published view to see it.
/// The publish happens at the end of a slice, and a `with` job runs at the start of
/// one — so a load followed by a read of `Session::view` sees the state from *before*
/// the load, every time, unless something else happens to run a slice in between.
pub fn cassette_view(ctx: &Ctx) -> CassetteView {
    let cas = ctx.machine.cassette();
    let now = ctx.machine.cycles();
    let deck = |i: usize| {
        cas.tape(i).map(|_| {
            (
                ctx.tape.decks[i].label.clone(),
                cas.decks[i].position(now) as f64 / trs80_core::CPU_HZ as f64,
            )
        })
    };
    CassetteView {
        decks: [deck(0), deck(1)],
        motor: cas.motor_on(),
        unit: cas.unit(),
        recording: ctx.tape.recording,
        dropped: ctx.tape.dropped(),
        audio_on: ctx.audio.as_ref().is_some_and(|a| !a.muted),
        unsaved: ctx.tape.unsaved(),
    }
}

/// What is in the drives right now.
///
/// Public because a caller that has just changed something cannot use the published
/// view to see it: that is republished once a slice, and a machine sitting idle at a
/// prompt may not run one for milliseconds. Asking through the mailbox is exact.
pub fn disk_view(ctx: &Ctx) -> DiskView {
    let m = &ctx.machine;
    let Some(fdc) = m.hw.fdc.as_ref() else {
        return DiskView::default();
    };
    let now = m.cycles();
    let select = m.hw.ei.as_ref().map_or(0, |ei| ei.drive_select(now));
    let slot = |i: usize| {
        fdc.drives[i].loaded().then(|| DiskSlot {
            label: ctx.disk.drives[i].label.clone(),
            track: fdc.drives[i].head(),
            write_protect: fdc.drives[i].write_protected(),
            dirty: fdc.drives[i].dirty(),
        })
    };
    DiskView {
        fitted: true,
        drives: [slot(0), slot(1), slot(2), slot(3)],
        select,
        motor: m.hw.ei.as_ref().is_some_and(|ei| ei.motor_on(now)),
        double_density: fdc.density() == trs80_core::Density::Double,
        side: fdc.side(),
    }
}

pub(crate) fn build_view(
    m: &Machine,
    pacer: &Pacer,
    running_job: bool,
    stopped: Option<trs80_core::debug::Stopped>,
) -> MachineView {
    MachineView {
        cycles: m.cycles(),
        millis: m.millis(),
        vram: *m.hw.video.ram(),
        vram_version: m.hw.video.version(),
        cursor: m.cursor(),
        wide: m.hw.video.wide,
        alt_charset: m.hw.video.alt_charset,
        pc: m.cpu.pc,
        sp: m.cpu.sp,
        halted: m.cpu.halted,
        speed: pacer.speed(),
        paused: pacer.is_paused(),
        measured_mhz: pacer.measured_mhz(),
        config: m.config().clone(),
        regs: trs80_core::Registers::of(m),
        breaks: m.breakpoints.iter().collect(),
        watches: m.hw.watch.list().into(),
        // Only while the machine is still where it stopped. Pausing does not clear the record —
        // it cannot, since a breakpoint stop *is* a pause — so a Load, a reset or a restored state
        // that moves the program counter of a paused machine would otherwise go on publishing
        // "stopped at breakpoint 7D03" over a machine sitting somewhere else entirely.
        stopped: stopped.filter(|stop| stop.at == m.cpu.pc),
        running_job,
        cassette: CassetteView::default(),
        disk: DiskView::default(),
        printer: crate::PrinterView::default(),
        serial: crate::SerialView::default(),
        // Copied wholesale rather than reduced to booleans here. Deciding *how long* a
        // lamp stays lit is the front-end's business — it knows its own repaint rate —
        // and `cycles` above is the other half of every one of these comparisons.
        activity: m.hw.activity,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trs80_core::{MachineConfig, Roms};

    /// A run whose dates are the only thing a test looks at.
    fn dated(started_at: u64, deadline: u64, polls_at_start: u64) -> PendingRun {
        let (reply, _) = crossbeam_channel::bounded(1);
        PendingRun {
            stops: StopSet::new(),
            deadline,
            reply,
            started_at,
            polls_at_start,
            overrides: false,
            after: None,
        }
    }

    /// A job that puts the clock back, as a restore does, takes a pending run's dates back
    /// with it, so what it has run and what it has left stay what they were. Left alone, the
    /// run began in the future: an idle stop could not come true until the clock caught up,
    /// and `cycles - started_at` underflowed.
    #[test]
    fn a_clock_put_back_under_a_pending_run_takes_its_dates_back_too() {
        let mut p = dated(5_000, 9_000, 40);
        p.clock_moved((7_000, 50), (6_000, 45));
        assert_eq!(
            (p.started_at, p.deadline, p.polls_at_start),
            (4_000, 8_000, 35)
        );

        // Back past its start: it began no earlier than power-on.
        let mut p = dated(5_000, 9_000, 40);
        p.clock_moved((7_000, 50), (1_000, 0));
        assert_eq!((p.started_at, p.deadline, p.polls_at_start), (0, 3_000, 0));

        // A job that runs the machine forward is part of the run, as it always was.
        let mut p = dated(5_000, 9_000, 40);
        p.clock_moved((7_000, 50), (8_000, 60));
        assert_eq!(
            (p.started_at, p.deadline, p.polls_at_start),
            (5_000, 9_000, 40)
        );
    }

    /// The activity stamps survive the trip from the CPU into the published view.
    ///
    /// The seam, not the field: `build_view` is the only constructor of a `MachineView`,
    /// and a stamp that the core records but nobody copies is a lamp that never lights.
    /// So this executes a real `OUT (FF),A` rather than assigning `hw.activity` — the path
    /// under test is CPU → `Hardware::activity` → view, and the middle of it is what the
    /// core's own tests pin.
    #[test]
    fn the_view_carries_what_the_cpu_last_touched() {
        let mut m = Machine::new(MachineConfig::base_16k(), Roms::embedded()).unwrap();
        m.reset();
        let pacer = Pacer::new(Speed::Unthrottled, 0);
        assert_eq!(
            build_view(&m, &pacer, false, None).activity.cassette,
            None,
            "a machine that has run nothing reported traffic"
        );

        // `LD A,MOTOR / OUT (FF),A` — the relay closed, which is a tape moving.
        for (i, byte) in [0x3E, 0x04, 0xD3, 0xFF].into_iter().enumerate() {
            m.poke(0x4000 + i as u16, byte);
        }
        m.cpu.pc = 0x4000;
        m.step(); // LD A,MOTOR
                  // `Machine::step` mirrors the clock into `Hardware` before running the
                  // instruction, so a stamp names the moment its `OUT` began rather than the moment
                  // it finished. Read it here rather than write the number down: 7 T-states for an
                  // `LD A,n` is true but has nothing to do with what this test is about.
        let at_out = m.cycles();
        m.step(); // OUT (FF),A

        let v = build_view(&m, &pacer, false, None);
        assert_eq!(
            v.activity.cassette,
            Some(at_out),
            "the view did not carry the stamp the OUT left behind"
        );
        assert!(v.cycles > at_out, "the OUT should have advanced the clock");
        // And nothing else was claimed. A view that lit every lamp on any access would
        // pass the assertion above and be useless.
        assert_eq!(
            (v.activity.sound, v.activity.floppy, v.activity.printer),
            (None, None, None)
        );
    }
}
