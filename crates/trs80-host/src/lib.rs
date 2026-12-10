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
pub mod settings;
pub mod setup;

pub use runner::{cassette_view, disk_view};

pub use audio::{AudioBridge, AudioSink};
pub use cassette::{format_of as tape_format_of, Format as TapeFormat, TapeError, TapeHost};
pub use disk::{DiskError, DiskHost, DriveState};
pub use dos::{DosError, DosLibrary};
pub use media::{Crawl, Media, MediaItem, MediaLibrary, Scan};
pub use settings::{Settings, SettingsError, SETTINGS_FILE};
// The window needs to name a container and a layout to make a blank disk, and does not
// depend on `trs80-disk`. Re-exported here for the same reason `TapeFormat` is.
pub use serial::{Endpoint, EndpointKind, SerialError, SerialHost};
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

/// A cheap, lock-free snapshot of what the machine looks like right now.
///
/// Republished once per slice. Front-ends read this to draw; they do not need to
/// interrupt the machine thread to do it.
#[derive(Clone, Debug)]
pub struct MachineView {
    pub cycles: u64,
    pub millis: f64,
    pub vram: [u8; VRAM_LEN],
    pub vram_version: u64,
    pub cursor: (u8, u8),
    pub wide: bool,
    /// Port `FF` bit 7: the second character generator is selected. Always false on a
    /// machine with only one fitted.
    pub alt_charset: bool,
    pub pc: u16,
    pub sp: u16,
    pub halted: bool,
    pub speed: Speed,
    pub paused: bool,
    /// Emulated megahertz actually achieved, for a status readout.
    pub measured_mhz: f64,
    pub config: MachineConfig,
    /// Every register, the flags decoded, the shadow set and the top of the stack.
    ///
    /// In the view rather than fetched on demand, which is the opposite of what it looks like it
    /// should be. It is about 48 bytes against the kilobyte of video RAM this view already copies
    /// on every publish — and putting it here removes three blocking mailbox round trips *per
    /// frame* from the desktop debugger window, and a freshly built agent plus a round trip per
    /// frame from both phones. A paused machine publishes its view before it blocks waiting for
    /// work, so a stopped machine's registers here are exact, which is the only case where
    /// exactness matters.
    pub regs: trs80_core::Registers,
    /// Every armed breakpoint, ascending.
    ///
    /// An `Arc` rather than a `Vec` because every reader clones this view every frame. Rebuilt on
    /// each publish, which is 1,024 word tests and one small allocation — cheap enough not to
    /// warrant a generation counter, and it is what lets an editor draw a gutter full of
    /// breakpoint marks without asking the machine thread anything.
    pub breaks: std::sync::Arc<[u16]>,
    /// Every watched range: `(low, high, watches_writes)`, reads first.
    pub watches: std::sync::Arc<[(u16, u16, bool)]>,
    /// Why the machine is stopped, when it decided that for itself rather than being asked.
    ///
    /// `None` covers both "running" and "paused because somebody pressed Pause": this is the
    /// record of a *breakpoint or watchpoint*, and it is what lets a front end tell the two
    /// apart without interrupting the machine thread to ask. It is withdrawn once the program
    /// counter moves away from where the machine stopped, so it never describes a stop the
    /// machine has since been taken away from.
    pub stopped: Option<trs80_core::debug::Stopped>,
    /// Set while a long agent-driven run is in flight.
    pub running_job: bool,
    pub cassette: CassetteView,
    pub disk: DiskView,
    /// How much printout the host is holding. The bytes themselves are read through the
    /// mailbox, from [`Ctx::printer`]: a megabyte is too much to copy into every view.
    pub printer: PrinterView,
    /// What the RS-232 card is plugged into, and how much has gone each way.
    pub serial: SerialView,
    /// When the CPU last touched each device, for an activity lamp.
    ///
    /// Stamps rather than flags, and that is the reason they can travel through this view
    /// at all. A view is published once per slice — 8 ms of wall clock — while a window
    /// repaints every 16, so a front-end reading booleans would miss every other edge with
    /// no way to notice. A cycle count is still true whenever it is read; the reader
    /// compares it against [`cycles`](Self::cycles) to decide how long a lamp stays lit.
    pub activity: Activity,
}

/// The printout the host is holding, counted.
#[derive(Clone, Copy, Debug, Default)]
pub struct PrinterView {
    /// Bytes held.
    pub held: usize,
    /// Bytes that fell off the front of what is held.
    pub dropped: u64,
}

/// What the RS-232 card is plugged into, counted. The bytes themselves are read through the
/// mailbox, from [`Ctx::serial`], as the printout is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SerialView {
    pub endpoint: serial::EndpointKind,
    /// Every byte the machine has sent, including those that rolled off the transcript.
    pub sent: u64,
    /// Every byte that came back from a socket, likewise.
    pub received: u64,
}

/// What is in each drive, for a front-end that wants to show a head position.
#[derive(Clone, Debug, Default)]
pub struct DiskView {
    /// Whether a controller card is fitted at all.
    pub fitted: bool,
    pub drives: [Option<DiskSlot>; 4],
    /// `Z47`'s outputs — which drives are selected right now, and so whether the motor
    /// is turning. Both go away together when the one-shot expires.
    pub select: u8,
    pub motor: bool,
    /// Which chip a doubler has switched in, and which side it has selected.
    pub double_density: bool,
    pub side: u8,
}

/// One drive's contents.
#[derive(Clone, Debug)]
pub struct DiskSlot {
    pub label: String,
    /// Where the head is, which is a drive's most useful single number.
    pub track: u8,
    pub write_protect: bool,
    /// Written to since the disk went in, and so not yet on disk.
    pub dirty: bool,
}

/// Deck status, for a front-end that wants to show a tape counter.
#[derive(Clone, Debug, Default)]
pub struct CassetteView {
    /// Per deck: the loaded tape's name, and its position in seconds.
    pub decks: [Option<(String, f64)>; 2],
    pub motor: bool,
    /// Which deck `37E4` currently selects.
    pub unit: u8,
    pub recording: Option<usize>,
    /// Transitions lost from an armed recording. Non-zero means the tape would be
    /// silently short, so committing it is refused.
    pub dropped: u64,
    /// A device is installed and unmuted.
    pub audio_on: bool,
    /// A recording running, or a stopped take not yet written to a file: arming the recorder
    /// again would throw it away.
    pub unsaved: bool,
}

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

/// Everything the machine thread owns.
pub struct Ctx {
    pub machine: Machine,
    pub pacer: Pacer,
    pub checkpoints: BTreeMap<String, Snapshot>,
    /// Drained into here each slice so a front-end can collect them without racing.
    pub events: Vec<MachineEvent>,
    /// Decks, the record arm, and the rolling capture of cassette-port output.
    pub tape: TapeHost,
    /// The four drives: which file is in each, and what happens to what is written.
    pub disk: DiskHost,
    /// What the RS-232 card is plugged into, and the record of what went over it.
    pub serial: SerialHost,
    /// Everything printed, kept apart from the event queue so other events cannot push it out.
    pub printer: printer::PrinterHost,
    /// Events lost before anything read them, in the core's queue or in [`Ctx::events`].
    pub events_dropped: u64,
    /// Live sound, if a front-end installed a device. Absent means silent — the
    /// capture above still runs, so an agent can ask what was played either way.
    pub audio: Option<AudioBridge>,
    resume_speed: Speed,
    /// While a turbo run has the machine flat out, the speed it took over from, which is the
    /// one it goes back to afterwards. A speed chosen during the run replaces it, so the end of
    /// the run cannot throw that choice away.
    overriding: Option<Speed>,
    /// The stop the machine decided on for itself, held until something lets it go.
    ///
    /// Not cleared by [`pause`](Self::pause) — the auto-pause *is* what sets it, so clearing
    /// it there would erase the news as it arrived. The rule is: a stop is news until the
    /// machine is let go again.
    pub(crate) last_stop: Option<trs80_core::debug::Stopped>,
    /// The breakpoints armed for one hit by a step over: each address, and whether somebody had
    /// already put one there — so taking it away afterwards does not take theirs. Usually one;
    /// two for an `RST 08h`, which can come back to either.
    pub(crate) once: Vec<(u16, bool)>,
}

impl Ctx {
    pub fn speed(&self) -> Speed {
        self.pacer.speed()
    }

    /// The speed the person chose, which is what a front end should save: through a pause, a
    /// stop or a turbo run's override, the speed the machine goes back to, where
    /// [`speed`](Self::speed) is the one running now.
    pub fn chosen_speed(&self) -> Speed {
        match self.overriding {
            Some(setting) if setting != Speed::Paused => setting,
            Some(_) => self.resume_speed,
            None if self.pacer.speed() == Speed::Paused => self.resume_speed,
            None => self.pacer.speed(),
        }
    }

    pub fn set_speed(&mut self, s: Speed) {
        // A turbo run in progress keeps the machine flat out; a speed chosen meanwhile is
        // where it goes when the run ends. A pause is not deferred: it ends the run.
        if s != Speed::Paused && self.overriding.is_some() {
            self.overriding = Some(s);
            self.resume_speed = s;
            self.last_stop = None;
            return;
        }
        if s == Speed::Paused {
            if let Some(setting) = self.overriding.take() {
                // A run that began on a paused machine took over from `Paused`, which is no
                // speed to resume at; Resume keeps what it had.
                if setting != Speed::Paused {
                    self.resume_speed = setting;
                }
            }
        }
        let c = self.machine.cycles();
        self.pacer.set_speed(s, c);
        if s != Speed::Paused {
            self.resume_speed = s;
            // Letting the machine go is what makes a stop old news. Anything that stopped it
            // has been read by now or never will be, and leaving the record in place would
            // have a front end still reporting a breakpoint while the program ran on.
            self.last_stop = None;
        }
    }

    /// Take back a step-over's one-shot breakpoints, except where somebody had already put one.
    pub(crate) fn cancel_once(&mut self) {
        for (at, was) in std::mem::take(&mut self.once) {
            if !was {
                self.machine.breakpoints.remove(at);
            }
        }
    }

    /// Change speed for the duration of one run, without changing what Resume will do.
    ///
    /// A turbo run overrides the speed and puts it back afterwards. Going through
    /// [`set_speed`](Self::set_speed) for that made the override the speed to resume at — and
    /// since putting `Speed::Paused` back does not update it, a run taken while the machine
    /// was paused left `resume_speed` at `Unthrottled`, so the next Resume ran the machine
    /// flat out instead of at the speed the person had chosen.
    pub(crate) fn override_speed(&mut self, s: Speed) {
        self.overriding = Some(self.pacer.speed());
        let c = self.machine.cycles();
        self.pacer.set_speed(s, c);
    }

    /// End a run's override: back to the speed it took over from, or to the one chosen while
    /// it ran. Nothing to do if a pause ended the override first.
    pub(crate) fn end_override(&mut self) {
        if let Some(s) = self.overriding.take() {
            let c = self.machine.cycles();
            self.pacer.set_speed(s, c);
        }
    }

    pub fn pause(&mut self) {
        if self.pacer.speed() != Speed::Paused {
            // Under a turbo run's override the speed to come back to is the setting, not the
            // flat out the run asked for.
            match self.overriding {
                Some(Speed::Paused) => {}
                Some(setting) => self.resume_speed = setting,
                None => self.resume_speed = self.pacer.speed(),
            }
            self.set_speed(Speed::Paused);
        }
    }

    pub fn resume(&mut self) {
        // A turbo run that began on a paused machine would pause it again when it ends; a
        // Resume meanwhile means it should not.
        if self.overriding == Some(Speed::Paused) {
            self.overriding = Some(self.resume_speed);
            self.last_stop = None;
            return;
        }
        if self.pacer.speed() == Speed::Paused {
            let s = self.resume_speed;
            self.set_speed(s);
        }
    }

    pub fn take_events(&mut self) -> Vec<MachineEvent> {
        std::mem::take(&mut self.events)
    }

    /// Install (or replace) a live audio device. `None` silences playback; the
    /// capture buffer keeps running either way, so a summary is always available.
    pub fn set_audio(&mut self, sink: Option<Box<dyn AudioSink>>) {
        self.audio = sink.map(AudioBridge::new);
    }

    pub fn set_muted(&mut self, muted: bool) {
        if let Some(a) = &mut self.audio {
            a.muted = muted;
        }
    }

    pub fn muted(&self) -> bool {
        self.audio.as_ref().is_none_or(|a| a.muted)
    }
}

type Job = Box<dyn FnOnce(&mut Ctx) + Send>;

/// Work bracketing a run, each half optional.
#[derive(Default)]
pub(crate) struct Around {
    pub before: Option<Job>,
    pub after: Option<Job>,
}

enum Envelope {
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
        let view = Arc::new(ArcSwap::from_pointee(runner::build_view(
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

    /// Disarm every breakpoint.
    ///
    /// Takes them all, including any an agent set — which is why a caller that owns a set of
    /// them should remove its own rather than reach for this.
    pub fn clear_breaks(&self) {
        self.post(|ctx| ctx.machine.breakpoints.clear());
    }

    /// Watch a range for reads or writes, or stop watching it.
    pub fn watch(&self, lo: u16, hi: u16, write: bool, on: bool) {
        self.post(move |ctx| {
            if on {
                if write {
                    ctx.machine.hw.watch.watch_write(lo, hi);
                } else {
                    ctx.machine.hw.watch.watch_read(lo, hi);
                }
                // A hit recorded while nothing was listening is not news about this watch.
                ctx.machine.hw.watch_hit = None;
            } else {
                ctx.machine.hw.watch.remove(lo, hi, write);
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
        let mut waited = Duration::ZERO;
        std::thread::sleep(Duration::from_millis(20));
        while !s.view().paused && waited < Duration::from_secs(5) {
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

        let mut waited = Duration::ZERO;
        while s.view().stopped.is_none() && waited < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
            waited += Duration::from_millis(10);
        }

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
        let mut waited = Duration::ZERO;
        while s.view().stopped.is_none() && waited < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
            waited += Duration::from_millis(10);
        }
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
        let mut waited = Duration::ZERO;
        while s.view().stopped.is_none() && waited < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
            waited += Duration::from_millis(10);
        }
        assert!(s.view().stopped.is_some(), "never reached the breakpoint");

        s.with(|c| c.machine.cpu.pc = 0x7D00);
        let mut waited = Duration::ZERO;
        while s.view().pc != 0x7D00 && waited < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
            waited += Duration::from_millis(10);
        }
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
        let pc = s.with(|c| c.machine.cpu.pc);
        assert!(
            start.elapsed() < Duration::from_millis(80),
            "a query waited {:?} behind a running job",
            start.elapsed()
        );
        let _ = pc;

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
