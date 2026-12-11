//! A running machine, from the outside: the handle every front end holds, and the mailbox it
//! talks to the machine's thread through.

use super::*;

/// How a run should be paced while it is in flight.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Pace {
    /// Ignore the speed setting and run flat out, restoring it afterwards. The
    /// default for agent-driven runs: two emulated seconds finish in a couple of
    /// milliseconds instead of two seconds.
    #[default]
    Turbo,
    /// Honour the current speed setting, so a human can watch it happen.
    AsConfigured,
}

#[derive(Clone, Debug)]
pub struct RunRequest {
    pub stops: StopSet,
    /// Hard ceiling in emulated cycles. Always present, so no request can wedge the
    /// machine thread.
    pub max_cycles: u64,
    pub pace: Pace,
}

impl RunRequest {
    pub fn for_cycles(n: u64) -> Self {
        RunRequest {
            stops: StopSet::new(),
            max_cycles: n,
            pace: Pace::Turbo,
        }
    }

    pub fn until(stops: StopSet, max_cycles: u64) -> Self {
        RunRequest {
            stops,
            max_cycles,
            pace: Pace::Turbo,
        }
    }

    pub fn paced(mut self) -> Self {
        self.pace = Pace::AsConfigured;
        self
    }
}

pub(crate) type Job = Box<dyn FnOnce(&mut Ctx) + Send>;

/// Work bracketing a run, each half optional.
#[derive(Default)]
pub(crate) struct Around {
    pub before: Option<Job>,
    pub after: Option<Job>,
}

pub(crate) enum Envelope {
    Job(Job),
    /// A run, optionally bracketed by jobs that happen in the same mailbox turn.
    ///
    /// The pairing matters. Sending the setup separately leaves a window in which the
    /// machine executes a free-running slice between the two, and an unthrottled
    /// machine covers a video frame every 65 µs — so anything the setup scheduled
    /// relative to "now" can be overtaken before the run that was meant to observe it
    /// even begins. Carrying both in one envelope removes the window rather than
    /// making it small. The teardown closes the same window on the other side.
    Run(Around, RunRequest, Sender<RunOutcome>),
    Shutdown,
}

/// A handle to a running machine. Clone it to attach another front-end.
#[derive(Clone)]
pub struct Session {
    tx: Sender<Envelope>,
    view: Arc<ArcSwap<MachineView>>,
    join: Arc<Mutex<Option<JoinHandle<()>>>>,
    /// What the machine thread's panic said, once it has panicked.
    why: Arc<Mutex<Option<String>>>,
}

impl Session {
    pub fn spawn(cfg: MachineConfig, roms: Roms, speed: Speed) -> Result<Session, HostError> {
        Session::spawn_with(cfg, roms, speed, |_| Ok(()))
    }

    /// Spawn a machine with work done before it executes a single instruction.
    ///
    /// This exists for things that must already be true at power-on. A disk is the
    /// clear case: the ROM's boot loader probes the controller about 151,000 T-states
    /// in, which an unthrottled machine reaches in well under a millisecond, so posting
    /// the disk as an ordinary job after spawning is a race — one that would be won
    /// almost every time, which is worse than one that is lost every time.
    ///
    /// The setup runs on the machine thread, and this blocks until it has, so an error
    /// in it is an error from `spawn_with` rather than something discovered later.
    pub fn spawn_with<F>(
        cfg: MachineConfig,
        roms: Roms,
        speed: Speed,
        setup: F,
    ) -> Result<Session, HostError>
    where
        F: FnOnce(&mut Ctx) -> Result<(), HostError> + Send + 'static,
    {
        let machine = Machine::new(cfg, roms)?;
        let view = Arc::new(ArcSwap::from_pointee(view::build_view(
            &machine,
            &Pacer::new(speed, 0),
            false,
            None,
        )));
        // Bounded, so a runaway producer applies backpressure instead of growing the
        // queue without limit.
        let (tx, rx) = bounded(1024);
        let view2 = Arc::clone(&view);
        let (done_tx, done_rx) = bounded(1);
        let first: Box<dyn FnOnce(&mut Ctx) + Send> = Box::new(move |ctx| {
            let _ = done_tx.send(setup(ctx));
        });
        // A panic on the machine thread ends it, and its channels with it. What the panic said
        // is kept, so the next caller is told why rather than only that it stopped.
        let why = Arc::new(Mutex::new(None));
        let why2 = Arc::clone(&why);
        let join = std::thread::Builder::new()
            .name("trs80-machine".into())
            .spawn(move || {
                let run = || runner::run(machine, speed, rx, view2, Some(first));
                if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
                    if let Ok(mut slot) = why2.lock() {
                        *slot = Some(panic_message(payload.as_ref()));
                    }
                }
            })
            .expect("spawn emulator thread");

        let session = Session {
            tx,
            view,
            join: Arc::new(Mutex::new(Some(join))),
            why,
        };
        match done_rx.recv() {
            Ok(Ok(())) => Ok(session),
            Ok(Err(e)) => {
                session.shutdown();
                Err(e)
            }
            Err(_) => Err(session.ended()),
        }
    }

    /// The error for a machine thread that has ended, with what its panic said if it panicked.
    ///
    /// A caller learns the thread has gone when its channels drop, which is while it is still
    /// unwinding, before it has kept its reason; so this waits for the thread to finish, for at
    /// most half a second, first.
    fn ended(&self) -> HostError {
        let finished = || {
            self.join
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(JoinHandle::is_finished))
                .unwrap_or(true)
        };
        for _ in 0..50 {
            if finished() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        HostError::Disconnected(self.why.lock().ok().and_then(|w| w.clone()))
    }

    /// Read the most recently published view. Lock-free; never blocks the machine.
    pub fn view(&self) -> arc_swap::Guard<Arc<MachineView>> {
        self.view.load()
    }

    /// Run a closure on the machine thread and wait for its result.
    ///
    /// This is the general-purpose door into the machine. It is deliberately the only
    /// one: every front-end goes through it, so there is exactly one place where
    /// state is mutated and no possibility of two of them racing.
    pub fn with<R, F>(&self, f: F) -> R
    where
        F: FnOnce(&mut Ctx) -> R + Send + 'static,
        R: Send + 'static,
    {
        self.try_with(f).unwrap_or_else(|e| panic!("{e}"))
    }

    pub fn try_with<R, F>(&self, f: F) -> Result<R, HostError>
    where
        F: FnOnce(&mut Ctx) -> R + Send + 'static,
        R: Send + 'static,
    {
        let (tx, rx) = bounded(1);
        self.tx
            .send(Envelope::Job(Box::new(move |ctx| {
                let _ = tx.send(f(ctx));
            })))
            .map_err(|_| self.ended())?;
        rx.recv().map_err(|_| self.ended())
    }

    /// Fire-and-forget variant, for input events that must not block the caller.
    pub fn post<F>(&self, f: F)
    where
        F: FnOnce(&mut Ctx) + Send + 'static,
    {
        let _ = self.tx.send(Envelope::Job(Box::new(f)));
    }

    /// Advance emulated time. Blocks until the run finishes, but the machine thread
    /// keeps servicing other commands in between slices, so a human can type into the
    /// window while an agent's run is in flight.
    pub fn run(&self, req: RunRequest) -> Result<RunOutcome, HostError> {
        self.run_with_inner(Around::default(), req)
    }

    /// Do something on the machine thread and then run, with nothing in between.
    ///
    /// Use this whenever the run is meant to observe what the setup did — scheduling
    /// keystrokes, arming a recorder, inserting a tape. Posting the setup separately
    /// and then calling [`run`](Self::run) leaves a window in which the machine
    /// executes a free-running slice, and at unthrottled speed that slice can be
    /// millions of cycles. The two arrive as one envelope and are handled in one
    /// mailbox turn, so there is no window at all.
    pub fn run_with<F>(&self, setup: F, req: RunRequest) -> Result<RunOutcome, HostError>
    where
        F: FnOnce(&mut Ctx) + Send + 'static,
    {
        self.run_with_inner(
            Around {
                before: Some(Box::new(setup)),
                after: None,
            },
            req,
        )
    }

    /// Do something, run, then do something else — with no slice between any of them.
    ///
    /// The teardown is the half [`run_with`](Self::run_with) is missing, and it exists
    /// for the same reason. A run that leaves the machine somewhere it must not be left
    /// — mid-routine, or parked on a sentinel return address — cannot be repaired by a
    /// following [`with`](Self::with): the loop resumes slicing the moment the run
    /// completes, and an unthrottled machine will have executed millions of cycles of
    /// whatever happens to be at the program counter before the repair arrives. The
    /// teardown runs in the same mailbox turn the run finishes in, before any of that.
    pub fn run_around<S, T>(
        &self,
        setup: S,
        teardown: T,
        req: RunRequest,
    ) -> Result<RunOutcome, HostError>
    where
        S: FnOnce(&mut Ctx) + Send + 'static,
        T: FnOnce(&mut Ctx) + Send + 'static,
    {
        self.run_with_inner(
            Around {
                before: Some(Box::new(setup)),
                after: Some(Box::new(teardown)),
            },
            req,
        )
    }

    /// End the run under way, if there is one, without waiting for anything.
    ///
    /// A run supersedes the one before it, so this posts an empty one: whoever was waiting on
    /// the cut-short run gets its outcome back as though its deadline had come, after its
    /// teardown has run. For a conversation the person stopped, whose call on the machine
    /// could otherwise run on for as long as it had asked.
    pub fn cancel_run(&self) {
        let (tx, _unheard) = bounded(1);
        let _ = self.tx.send(Envelope::Run(
            Around::default(),
            RunRequest::for_cycles(0),
            tx,
        ));
    }

    fn run_with_inner(&self, jobs: Around, req: RunRequest) -> Result<RunOutcome, HostError> {
        let (tx, rx) = bounded(1);
        self.tx
            .send(Envelope::Run(jobs, req, tx))
            .map_err(|_| self.ended())?;
        rx.recv().map_err(|_| self.ended())
    }

    pub fn set_speed(&self, s: Speed) {
        self.post(move |ctx| ctx.set_speed(s));
    }

    pub fn pause(&self) {
        self.post(|ctx| ctx.pause());
    }

    pub fn resume(&self) {
        self.post(|ctx| ctx.resume());
    }

    /// Whether the machine is stopped, and why, when it decided that for itself.
    ///
    /// Read from the published view, so it costs nothing and never interrupts the machine.
    pub fn stopped(&self) -> Option<trs80_core::debug::Stopped> {
        self.view().stopped
    }

    /// Arm a breakpoint if it is not armed, disarm it if it is; posts, so it does not block.
    pub fn toggle_break(&self, addr: u16) {
        self.post(move |ctx| {
            ctx.machine.breakpoints.toggle(addr);
        });
    }

    /// Watch a range for reads or writes, or stop watching it.
    pub fn watch(&self, lo: u16, hi: u16, write: bool, on: bool) {
        self.post(move |ctx| {
            if on {
                if write {
                    ctx.machine.watchpoints_mut().watch_write(lo, hi);
                } else {
                    ctx.machine.watchpoints_mut().watch_read(lo, hi);
                }
                // A hit recorded while nothing was listening is not news about this watch.
                ctx.machine.forget_watch_hit();
            } else {
                ctx.machine.watchpoints_mut().remove(lo, hi, write);
            }
        });
    }

    /// One instruction — or, if it is a call, the whole call — and stay stopped.
    ///
    /// Without this, stepping a program that calls a ROM routine to print a character or read a
    /// key dives into the ROM and stays there for thousands of instructions, far from any line of
    /// the source — which is indistinguishable, from the editor, from stepping not following the
    /// code at all.
    ///
    /// A call, a restart, or a repeating block instruction (`LDIR` and its family) is run to the
    /// instruction after it by arming a breakpoint there for one hit and letting the machine go.
    /// Not a blocking run, which is how the agent steps over: a front end calls this from inside a
    /// frame, and a subroutine that takes a second would freeze the window for that second.
    /// Anything else is an ordinary step.
    pub fn step_over(&self) {
        self.post(|ctx| {
            ctx.pause();
            ctx.last_stop = None;
            ctx.cancel_once();
            let pc = ctx.machine.cpu.pc;
            match step_over_returns(&ctx.machine, pc) {
                Some(backs) => {
                    for back in backs {
                        let was = !ctx.machine.breakpoints.add(back);
                        ctx.once.push((back, was));
                    }
                    // Resume, and the runner's own step-off handles the case where the call is
                    // itself sitting on a breakpoint.
                    ctx.resume();
                }
                None => {
                    ctx.machine.step();
                }
            }
        });
    }

    /// One instruction, and stay stopped.
    ///
    /// Pauses first, so the tooltip the debugger window has always shown — "run one instruction
    /// and stop again" — is true even when the machine was running when it was pressed.
    pub fn step(&self) {
        self.post(|ctx| {
            ctx.pause();
            ctx.last_stop = None;
            ctx.cancel_once();
            ctx.machine.step();
        });
    }

    /// Power-on reset, or the front-panel RESET button (which is an NMI, and warm
    /// starts BASIC with the program in memory intact).
    pub fn reset(&self, hard: bool) {
        self.post(move |ctx| {
            if hard {
                ctx.machine.reset();
            } else {
                ctx.machine.reset_button();
            }
        });
    }

    pub fn screen_text(&self, rect: CellRect, enc: trs80_core::TextEncoding, trim: bool) -> String {
        self.with(move |ctx| ctx.machine.text(rect, enc, trim))
    }

    pub fn take_events(&self) -> Vec<MachineEvent> {
        self.with(|ctx| ctx.take_events())
    }

    /// Stop the machine thread and wait for it. Other clones of this handle become
    /// unusable, which is intended: shutting down is a whole-session operation.
    pub fn shutdown(&self) {
        let _ = self.tx.send(Envelope::Shutdown);
        if let Some(h) = self.join.lock().ok().and_then(|mut g| g.take()) {
            let _ = h.join();
        }
    }
}

/// Where a step over the instruction at `pc` comes back to, or `None` when it is one plain step.
///
/// A call or a restart goes somewhere and comes back; a repeating block instruction runs until
/// a counter reaches zero and would otherwise take one step per byte moved. Decided from the
/// opcode bytes alone, through `peek`, which touches no hardware.
///
/// Two places for `RST 08h`: Level II's SYNCHR checks the next character of a statement
/// against the byte behind the restart and returns past that byte, so it comes back two bytes
/// on, where any other restart comes back one. The window's step over and the agent's both ask
/// here, so they step the same code the same way.
pub fn step_over_returns(m: &trs80_core::Machine, pc: u16) -> Option<Vec<u16>> {
    let on = |n: u16| pc.wrapping_add(n);
    match m.peek(pc) {
        // CALL nn, and CALL cc,nn for every condition.
        0xCD | 0xC4 | 0xCC | 0xD4 | 0xDC | 0xE4 | 0xEC | 0xF4 | 0xFC => Some(vec![on(3)]),
        // RST 08h, which may skip the byte behind it.
        0xCF => Some(vec![on(1), on(2)]),
        // Every other RST n.
        0xC7 | 0xD7 | 0xDF | 0xE7 | 0xEF | 0xF7 | 0xFF => Some(vec![on(1)]),
        // LDIR LDDR CPIR CPDR INIR INDR OTIR OTDR.
        0xED => match m.peek(on(1)) {
            0xB0 | 0xB8 | 0xB1 | 0xB9 | 0xB2 | 0xBA | 0xB3 | 0xBB => Some(vec![on(2)]),
            _ => None,
        },
        _ => None,
    }
}
