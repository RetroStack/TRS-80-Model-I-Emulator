//! The seven tools an agent drives the machine with, and the dispatcher behind them.
//!
//! # Why seven
//!
//! Tool schemas are re-sent on every request, so each one is a permanent tax on the
//! whole conversation: seven terse tools cost roughly 550 tokens per request, twenty
//! verbose ones about 3,200. Over a long session that difference is comparable to
//! everything else put together. So the surface is small and each tool is polymorphic
//! over an operation field, and the long reference material — character set, memory
//! map, block-graphics bit layout — lives in a resource that is fetched once rather
//! than in descriptions that are resent forever.
//!
//! # The status header
//!
//! Every response opens with one line:
//!
//! ```text
//! ok t=5610ms v=94 cur=14,1 idle
//! ```
//!
//! Emulated milliseconds, screen version, cursor position, and state. It costs about
//! fourteen tokens and removes the need for a follow-up query after almost every
//! call, which is the single cheapest saving in the design.

use crate::encode::{self, PixelStyle};
use crate::root::Root;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use trs80_core::keyboard::InputSource;
use trs80_core::video::ROWS;
use trs80_core::{
    CellRect, CharGen, Cpu, Key, Machine, Roms, Stop, StopReason, StopSet, TextEncoding,
    TypingTiming, CYCLES_PER_FRAME,
};
use trs80_host::{RunRequest, Session, Speed};

/// Where a called routine returns to.
///
/// The address is in the memory-mapped I/O hole, which decodes to `FF` and which no
/// real code ever executes from, so stopping on it cannot collide with the ROM, with
/// BASIC, or with the routine under test. Nothing is ever fetched from it either: the
/// stop is evaluated at the instruction boundary *before* execution, so what the
/// address reads as does not matter.
const CALL_RETURN: u16 = 0x3000;

mod file;
mod request;
pub use file::snapshot_from;
pub use request::*;
// `bad` and the small validators are part of the contract, not of the dispatcher,
// but every handler here reaches for them.
use request::{
    bad, check_container, check_deck, check_drive, disk_format_of, parse_reg, parse_reg8, Waited,
    CANCELLED_NOTE, TIMEOUT_NOTE,
};

/// How long a run, call or key wait may take when the request names no limit, in emulated
/// milliseconds. Nothing may wedge the machine thread.
const DEFAULT_TIMEOUT_MS: f64 = 10_000.0;

/// The budget for a run or call: the tighter of `ms` and `timeout_ms`, either alone, or the
/// default. `timeout_ms` is documented as always applied, so `ms` never lifts it.
fn budget_ms(ms: Option<f64>, timeout_ms: Option<f64>) -> f64 {
    match (ms, timeout_ms) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) | (None, Some(a)) => a,
        (None, None) => DEFAULT_TIMEOUT_MS,
    }
}

// ---------------------------------------------------------------------------
// The agent
// ---------------------------------------------------------------------------

/// What a `call`'s setup saves for its teardown and its report, on the machine thread.
#[derive(Default)]
struct Called {
    /// The CPU before anything was touched: what the teardown puts back.
    untouched: Option<Cpu>,
    /// The CPU the routine was entered with, `sp` override applied: what the stack-balance
    /// check compares against.
    entry: Option<Cpu>,
    /// The CPU as the routine left it.
    after: Option<Cpu>,
}

/// Holds the session plus the small amount of per-client state that makes delta reads
/// possible.
pub struct Agent {
    pub session: Session,
    /// Row hashes as of the last screen this agent served, so a `since` that names
    /// that version can be answered as a delta rather than a full read.
    seen: Option<(u64, [u32; ROWS])>,
    chargen: CharGen,
    /// Labels from the last `load asm`, so a disassembly of the caller's own code
    /// reads the way the ROM around it already does.
    symbols: crate::symbols::Overlay,
    /// The only directory `trs80_file` may name paths inside. See [`crate::root`] for
    /// why the tool has one at all.
    root: Root,
    /// A folder of media this agent may load *by name*, when one was configured.
    ///
    /// `None` unless an operator explicitly pointed at one — see
    /// `MediaLibrary::from_env_explicit`. Selection is by a label the library's own scan
    /// produced, never by a path, so this adds no way to name a file.
    media: Option<trs80_host::MediaLibrary>,
    /// The last program `load asm` or `load cmd` put in memory, as it was loaded, for
    /// `save cmd` to write out.
    program: Option<trs80_asm::Image>,
}

/// [`Agent::file_at`] for a caller with no agent of its own to lend: one is made for the call,
/// rooted at the file's folder.
pub fn file_at(
    session: Session,
    roms: &Roms,
    path: &Path,
    mut req: FileReq,
) -> Result<Response, ToolError> {
    let (root, name) = rooted_at(path)?;
    req.path = Some(name);
    Agent::with_root(session, roms, root)?.file(req)
}

/// A file's folder and its name. A bare name is in the working folder, `.`: its parent is "",
/// which cannot be opened as a folder. `None` for a path that names no file, such as `/`.
pub fn folder_and_name(path: &Path) -> Option<(&Path, &OsStr)> {
    let file = path.file_name()?;
    let dir = path.parent()?;
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    Some((dir, file))
}

/// A root at `path`'s folder, and the name to ask it for.
fn rooted_at(path: &Path) -> Result<(Root, PathBuf), ToolError> {
    let Some((dir, name)) = folder_and_name(path) else {
        return Err(bad(format!("{} does not name a file", path.display())));
    };
    let root = Root::new(dir).map_err(|e| bad(format!("{}: {e}", dir.display())))?;
    Ok((root, PathBuf::from(name)))
}

impl Agent {
    /// An agent whose file tool reaches the directory the process started in.
    pub fn new(session: Session, roms: &Roms) -> Result<Self, ToolError> {
        let root = Root::current_dir()
            .map_err(|e| bad(format!("cannot resolve the working directory: {e}")))?;
        Agent::with_root(session, roms, root)
    }

    /// An agent whose file tool reaches `root` and nothing outside it.
    pub fn with_root(session: Session, roms: &Roms, root: Root) -> Result<Self, ToolError> {
        Ok(Agent {
            session,
            seen: None,
            symbols: crate::symbols::Overlay::default(),
            chargen: CharGen::new(roms).map_err(|e| bad(e.to_string()))?,
            root,
            media: None,
            program: None,
        })
    }

    /// Let `trs80_file kind:"media"` list and load from this library.
    ///
    /// Deliberately opt-in and deliberately separate from [`Self::set_root`]: the root
    /// is one directory a model may name paths inside, and this is a set of files a
    /// model may name *by label*. Neither grants the other.
    pub fn with_media(mut self, library: trs80_host::MediaLibrary) -> Self {
        self.media = Some(library);
        self
    }

    /// The media library, if one was configured.
    pub fn media(&self) -> Option<&trs80_host::MediaLibrary> {
        self.media.as_ref()
    }

    /// Where the file tool is confined to.
    pub fn root(&self) -> &Root {
        &self.root
    }

    /// Move the confinement, returning where it was.
    ///
    /// Not a widening: the root stays exactly one directory, and this swaps which one.
    /// It exists because [`crate::root::Root`] refuses absolute paths, so opening a file
    /// the *user* named on a command line or picked in a dialog means moving the root to
    /// that file's own directory and passing the bare name. Callers restore the old root
    /// when they are done, so a model's reach is unchanged by anyone else's use of it.
    pub fn set_root(&mut self, root: Root) -> Root {
        std::mem::replace(&mut self.root, root)
    }

    /// Carry out `req` on the file at `path`, with the root moved to the file's own folder for
    /// the call and put back afterwards, whichever way the call went.
    ///
    /// The way to open a file a *person* named, on a command line or in a dialog: `Root`
    /// refuses an absolute path, so the root goes to the file rather than the file coming to the
    /// root. `req.path` becomes the bare name. The CLI's `--load`, the media library's load and
    /// the desktop's and the phones' dialogs each wrote this out, and worded its failures their
    /// own ways.
    pub fn file_at(&mut self, path: &Path, mut req: FileReq) -> Result<Response, ToolError> {
        let (root, name) = rooted_at(path)?;
        req.path = Some(name);
        let was = self.set_root(root);
        let out = self.file(req);
        self.set_root(was);
        out
    }

    /// The screen as pixels, for a caller that wants the bitmap rather than a reply.
    ///
    /// `Body::Image` carries base64, so a route serving a raw PNG cannot go through
    /// `dispatch` without decoding what it has just encoded. This is the seam that lets
    /// it use the agent's character generator instead of carrying a second one — and a
    /// second `Session` to go with it.
    pub fn screen_bitmap(&self, rect: trs80_core::CellRect) -> trs80_core::video::Bitmap {
        let gen = self.chargen.clone();
        self.session
            .with(move |ctx| ctx.machine.hw.video.render(&gen, rect))
    }

    /// `ok t=5610ms v=94 cur=14,1 idle`
    ///
    /// Read through the mailbox, not off the published view. The view is republished at
    /// the *end* of a slice and a mailbox job runs at the *start* of one, so a header
    /// built from it describes the machine as it was before whatever this reply is
    /// about. Measured: a header reported `t=2967ms` where the very next call reported
    /// `t=934ms` — it was quoting a timeline the machine had already left.
    ///
    /// That matters more here than anywhere else, because `v=` is what a caller passes
    /// back as `since:`. A stale version silently corrupts every delta read that follows.
    fn header(&self, extra: &str) -> String {
        // `running_job` is the one field the machine does not know: it lives in the
        // runner's own bookkeeping, not in `Ctx`. It changes at run boundaries rather
        // than continuously, so the published copy is not subject to the same drift.
        let (millis, version, cursor, halted, paused, waiting) = self.session.with(|ctx| {
            (
                ctx.machine.millis(),
                ctx.machine.hw.video.version(),
                ctx.machine.cursor(),
                ctx.machine.cpu.halted,
                ctx.pacer.is_paused(),
                ctx.machine.waiting_for_a_key(),
            )
        });
        // Read from the published view rather than through another mailbox turn: it is the
        // runner that records a stop, and the view is republished the moment it does.
        let stopped = self.session.stopped();
        // What the *machine* is doing. This used to read `running_job` — whether an
        // agent run was in flight — and call everything else `idle`, so a BASIC program
        // executing flat out between two tool calls was reported as idle. That is not a
        // stale reading but a different question: `running_job` describes the caller,
        // and a caller deciding whether to wait needs to know about the machine.
        // A machine held on a breakpoint used to report `running`, which was the least useful
        // thing it could have said: it was neither running nor paused by anyone's request.
        let state = if let Some(s) = &stopped {
            match s.cause {
                trs80_core::debug::Cause::Breakpoint => "breakpoint",
                trs80_core::debug::Cause::Watchpoint(_) => "watch",
            }
        } else if halted {
            "halted"
        } else if paused {
            "paused"
        } else if waiting {
            "idle"
        } else {
            "running"
        };
        let mut h = format!(
            "ok t={millis:.0}ms v={version} cur={},{} {state}",
            cursor.0, cursor.1
        );
        if !extra.is_empty() {
            h.push(' ');
            h.push_str(extra);
        }
        h
    }

    pub fn dispatch(&mut self, req: Request) -> Result<Response, ToolError> {
        match req {
            Request::Trs80Run(r) => self.run(*r),
            Request::Trs80Key(r) => self.key(r),
            Request::Trs80Screen(r) => self.screen(r),
            Request::Trs80Mem(r) => self.mem(r),
            Request::Trs80State(r) => self.state(r),
            Request::Trs80Debug(r) => self.debug(r),
            Request::Trs80File(r) => self.file(r),
        }
    }

    /// Parse JSON and dispatch. The transports are thin wrappers over this.
    pub fn dispatch_json(&mut self, json: &str) -> Result<Response, ToolError> {
        let req: Request =
            serde_json::from_str(json).map_err(|e| bad(format!("bad request: {e}")))?;
        self.dispatch(req)
    }

    fn cursor(&self) -> (u8, u8) {
        self.session.view().cursor
    }

    // ---- trs80_run ----------------------------------------------------------

    fn run(&mut self, r: RunReq) -> Result<Response, ToolError> {
        if r.start.is_some() {
            // Checked before anything below acts: `reset` is posted the moment it is
            // seen and `pause` returns early, so either would leave `start` half done
            // — or silently dropped — while reporting success.
            if r.call.is_some() || r.reset.is_some() || r.pause == Some(true) {
                return Err(bad(
                    "start cannot be combined with call, reset or pause; reset in a call \
                     of its own first, then start",
                ));
            }
            if [&r.a, &r.bc, &r.de, &r.hl, &r.ix, &r.iy]
                .iter()
                .any(|v| v.is_some())
            {
                return Err(bad(
                    "register arguments belong to call; start takes only sp",
                ));
            }
        }
        if let Some(kind) = &r.reset {
            // Named explicitly, in both directions. This used to be the negation of
            // the soft set, so anything unrecognised — a typo like "sof", or a value
            // from a client written against a later spelling — meant a power cycle,
            // silently destroying the program the caller was working on. Of the ways
            // to guess wrong at an unknown token, that is the worst one.
            let hard = match kind.as_str() {
                "hard" | "power" | "cold" => true,
                "soft" | "button" | "nmi" => false,
                other => {
                    return Err(bad(format!(
                        "unknown reset {other:?}; use \"hard\" (power cycle) or \
                         \"soft\" (the RESET button)"
                    )))
                }
            };
            self.session.reset(hard);
        }
        if let Some(s) = &r.speed {
            let speed = Speed::parse(s)
                .ok_or_else(|| bad(format!("unknown speed {s:?}; use {}", Speed::ACCEPTS)))?;
            self.session.set_speed(speed);
        }
        // `call` runs until the routine returns. Given a pause it paused and answered without
        // calling; given a condition or a screen version it ignored them.
        if r.call.is_some()
            && (r.pause == Some(true)
                || r.until.is_some()
                || r.until_text.is_some()
                || r.since.is_some())
        {
            return Err(bad(
                "call runs until the routine returns; it takes no pause, until, until_text or \
                 since — wait for the machine in a run of its own",
            ));
        }
        if r.pause == Some(true) {
            self.session.pause();
            return Ok(Response {
                data: None,
                header: self.header(""),
                body: Body::Empty,
            });
        }
        if r.pause == Some(false) {
            self.session.resume();
        }
        if r.call.is_some() {
            return self.call(&r);
        }
        let start = parse_reg(&r.start, "start")?;
        let sp = match start {
            Some(_) => parse_reg(&r.sp, "sp")?,
            None => None,
        };

        let spec = r.region.clone().unwrap_or_default();
        spec.validate()?;
        let region = spec.resolve(self.cursor());
        let mut stops = StopSet::new();
        if let Some(t) = &r.until_text {
            stops = stops.with(Stop::ScreenContains {
                rect: region,
                needle: t.clone(),
            });
        }
        match r.until.as_deref() {
            Some("change") => {
                let since = r.since.unwrap_or_else(|| self.session.view().vram_version);
                stops = stops.with(Stop::ScreenChanged { since });
            }
            Some("idle") => {
                stops = stops.with(Stop::Idle {
                    quiet_cycles: CYCLES_PER_FRAME * 6,
                })
            }
            Some("halt") => stops = stops.with(Stop::Halted),
            Some("input") => stops = stops.with(Stop::InputDrained),
            Some("pc") => {
                let pc =
                    r.pc.as_deref()
                        .ok_or_else(|| bad("until:\"pc\" needs a pc address"))?;
                stops = stops.with(Stop::Pc(encode::addr("pc", pc)?));
            }
            Some(other) => return Err(unknown("until", other, &UNTIL)),
            None => {}
        }
        // An armed watchpoint stops the run: the runner adds it to every run while one is
        // armed, so a caller never has to say the same thing twice.

        // Both, not either. `timeout_ms` is documented as "always applied", and `.or()`
        // discarded it whenever `ms` was given — so `{"ms":3000,"timeout_ms":100}` ran
        // for 3000. `call` used the opposite precedence for the same pair, so the same
        // request meant two different things depending on an unrelated field.
        // A run with no explicit budget still gets one: nothing may wedge the thread.
        let ms = budget_ms(r.ms, r.timeout_ms);
        let cut_short = r.ms.is_some_and(|want| ms < want);
        let mut req = RunRequest::until(stops, Machine::ms_to_cycles(ms));
        if r.watch {
            req = req.paced();
        }
        let outcome = match start {
            // Setting the program counter and running ride in one mailbox turn, the
            // way `call` does it — minus the teardown, because nothing is restored: a
            // started program is meant to still be running when this returns.
            Some(pc) => self.session.run_with(
                move |ctx| {
                    let m = &mut ctx.machine;
                    if let Some(v) = sp {
                        m.cpu.sp = v;
                    }
                    // A halted CPU never fetches, so a new PC alone would do nothing.
                    m.cpu.halted = false;
                    m.cpu.pc = pc;
                },
                req,
            )?,
            None => self.session.run(req)?,
        };

        let mut note = match &outcome.reason {
            // A deadline is the expected end of a run that asked for `ms`, and of a
            // started program: one that is still running is the success case.
            // ...unless `timeout_ms` was the tighter of the two, in which case the run
            // did not finish what it was asked to do and saying nothing reads as success.
            StopReason::Deadline if cut_short => TIMEOUT_NOTE.into(),
            StopReason::Deadline if r.ms.is_some() || start.is_some() => String::new(),
            StopReason::Deadline => TIMEOUT_NOTE.into(),
            StopReason::Condition(_) => "matched".into(),
            StopReason::Breakpoint(a) => format!("breakpoint={a:04X}"),
            StopReason::Watchpoint(w) => format!("watch={:04X}", w.addr),
            StopReason::Halted => "halted".into(),
            // Someone else paused the machine before the run ended: a person pressing Pause,
            // or a phone app going to the background. The header says `paused` too.
            StopReason::Paused => "paused before the run ended".into(),
            // The window, the chat or another agent started a run of its own.
            StopReason::Cancelled => CANCELLED_NOTE.into(),
        };
        if let Some(pc) = start {
            // In the header rather than the body, so `echo:"none"` stays free.
            let rest = std::mem::take(&mut note);
            note = format!("started={pc:04X}");
            if !rest.is_empty() {
                note.push(' ');
                note.push_str(&rest);
            }
        }
        let body = self.echo(r.echo.as_deref().unwrap_or("tail"))?;
        Ok(Response {
            data: None,
            header: self.header(&note),
            body,
        })
    }

    /// Call a machine-code routine and report what it did.
    ///
    /// The machine is put back exactly as it was afterwards — every register, and the
    /// program counter with it — so a routine can be tried on a machine sitting at the
    /// BASIC prompt without disturbing it, and tried again after an edit. The only
    /// trace left behind is the two bytes of return address written below the stack
    /// pointer, which is dead space by definition, plus whatever the routine itself
    /// wrote.
    ///
    /// The save and the restore both happen on the machine thread in the same mailbox
    /// turn as the run. Doing the restore in a later turn would be far too late: the
    /// loop resumes slicing the instant a run completes, so the program counter parked
    /// on the sentinel would execute `FF` — `RST 38h` — some millions of times first.
    fn call(&mut self, r: &RunReq) -> Result<Response, ToolError> {
        let entry = parse_reg(&r.call, "call")?.ok_or_else(|| bad("call needs an address"))?;
        let (a, bc, de) = (
            parse_reg8(&r.a, "a")?,
            parse_reg(&r.bc, "bc")?,
            parse_reg(&r.de, "de")?,
        );
        let (hl, ix, iy) = (
            parse_reg(&r.hl, "hl")?,
            parse_reg(&r.ix, "ix")?,
            parse_reg(&r.iy, "iy")?,
        );
        let sp = parse_reg(&r.sp, "sp")?;

        // Saved by the setup and read back by the teardown, both on the machine thread.
        let state: Arc<Mutex<Called>> = Arc::default();
        let setup = Arc::clone(&state);
        let finish = Arc::clone(&state);

        let stops = StopSet::new().with(Stop::Pc(CALL_RETURN));
        // The same rule as `run`: it used `timeout_ms.or(ms)`, so `{ms:1, timeout_ms:10000}`
        // ran ten seconds here and one millisecond there.
        let ms = budget_ms(r.ms, r.timeout_ms);
        let mut req = RunRequest::until(stops, Machine::ms_to_cycles(ms));
        if r.watch {
            req = req.paced();
        }

        let outcome = self.session.run_around(
            move |ctx| {
                let m = &mut ctx.machine;
                let mut saved = setup.lock().unwrap();
                // Before anything is touched: this is what the teardown puts back. It
                // used to be the entry state below, override included, so a call with
                // `sp` left the machine on the caller's stack.
                saved.untouched = Some(m.cpu.clone());
                if let Some(v) = sp {
                    m.cpu.sp = v;
                }
                // After the override, not before. The stack-balance check compares the SP
                // the routine came back with against this one, so recording the machine's
                // own SP while the routine ran on a caller-supplied one made every such
                // call report an unbalanced stack — a bare RET at `sp:0x7F00` was
                // reported as "SP is -191 from where it started".
                saved.entry = Some(m.cpu.clone());
                drop(saved);
                // Push the sentinel the routine's own RET will return to.
                let sp = m.cpu.sp.wrapping_sub(2);
                m.write_bytes(sp, &CALL_RETURN.to_le_bytes());
                m.cpu.sp = sp;
                if let Some(v) = a {
                    m.cpu.a = v;
                }
                if let Some(v) = bc {
                    (m.cpu.b, m.cpu.c) = ((v >> 8) as u8, v as u8);
                }
                if let Some(v) = de {
                    (m.cpu.d, m.cpu.e) = ((v >> 8) as u8, v as u8);
                }
                if let Some(v) = hl {
                    (m.cpu.h, m.cpu.l) = ((v >> 8) as u8, v as u8);
                }
                if let Some(v) = ix {
                    m.cpu.ix = v;
                }
                if let Some(v) = iy {
                    m.cpu.iy = v;
                }
                m.cpu.halted = false;
                m.cpu.pc = entry;
            },
            move |ctx| {
                let m = &mut ctx.machine;
                let mut st = finish.lock().unwrap();
                st.after = Some(m.cpu.clone());
                if let Some(saved) = st.untouched.take() {
                    // Everything architectural goes back; emulated time does not, or
                    // the tape timeline and the pacer would both be rewound.
                    let cycles = m.cpu.cycles;
                    m.cpu = saved;
                    m.cpu.cycles = cycles;
                }
            },
            req,
        )?;

        let (before, after) = {
            let st = state.lock().unwrap();
            (st.entry.clone(), st.after.clone())
        };
        let cpu = after.ok_or_else(|| bad("the call did not complete"))?;

        let returned = matches!(outcome.reason, StopReason::Condition(_));
        let ran = encode::commas(outcome.cycles_run);
        let mut text = match &outcome.reason {
            StopReason::Condition(_) => format!("called {entry:04X}, returned after {ran} cycles"),
            // A breakpoint is a deliberate stop, not a failure, and saying "did not
            // return within 10000ms" of something that stopped in 97 cycles sends the
            // reader looking for a hang that is not there. The registers below are the
            // state *at* the breakpoint, which is what it was set for.
            StopReason::Breakpoint(a) => format!(
                "called {entry:04X}, stopped at breakpoint {a:04X} after {ran} cycles \
                 (the call was abandoned there; the machine is back as it was)"
            ),
            StopReason::Watchpoint(w) => format!(
                "called {entry:04X}, stopped on the watchpoint at {:04X} after {ran} cycles \
                 (the call was abandoned there; the machine is back as it was)",
                w.addr
            ),
            StopReason::Halted => {
                format!("called {entry:04X}, executed HALT after {ran} cycles")
            }
            StopReason::Deadline => format!(
                "called {entry:04X}, did NOT return within {ms:.0}ms of emulated time \
                 (stopped at PC={:04X})",
                cpu.pc
            ),
            StopReason::Paused => format!(
                "called {entry:04X}, but the machine was paused after {ran} cycles, before it \
                 returned (the call was abandoned there; the machine is back as it was)"
            ),
            StopReason::Cancelled => format!(
                "called {entry:04X}, but another caller started a run after {ran} cycles, \
                 before it returned (the call was abandoned there; the machine is back as it was)"
            ),
        };
        text.push('\n');
        // Deliberately one compact line rather than the three `Registers::text` gives: this is a
        // result line, not a readout. The flags come from the shared decoder, so the one thing
        // that could disagree with the rest of the program about what `F` means cannot.
        text.push_str(&format!(
            "AF={:04X} BC={:04X} DE={:04X} HL={:04X} \
             IX={:04X} IY={:04X} SP={:04X} F={}",
            cpu.af(),
            cpu.bc(),
            cpu.de(),
            cpu.hl(),
            cpu.ix,
            cpu.iy,
            cpu.sp,
            trs80_core::Flags::of(cpu.f).text()
        ));

        // An unbalanced stack is the commonest bug in hand-written Z80 and is otherwise
        // invisible: the routine returns, to the wrong place, and the symptom appears
        // somewhere else entirely. The entry SP is the pushed sentinel's, so a balanced
        // routine comes back two higher than that.
        if let Some(b) = &before {
            let want = b.sp;
            if returned && cpu.sp != want {
                let d = cpu.sp.wrapping_sub(want) as i16;
                text.push_str(&format!(
                    "\nWARNING unbalanced stack: SP is {d:+} from where it started"
                ));
            }
        }
        self.seen = None;
        let note = match &outcome.reason {
            StopReason::Condition(_) => "returned",
            StopReason::Breakpoint(_) => "breakpoint",
            StopReason::Watchpoint(_) => "watch",
            StopReason::Halted => "halted",
            StopReason::Deadline => "no-return",
            StopReason::Paused => "paused",
            StopReason::Cancelled => CANCELLED_NOTE,
        };
        Ok(Response {
            data: None,
            header: self.header(note),
            body: Body::Text(text),
        })
    }

    // ---- trs80_key ----------------------------------------------------------

    fn key(&mut self, r: KeyReq) -> Result<Response, ToolError> {
        let mut timing = TypingTiming::FAST;
        if let Some(ms) = r.hold_ms {
            timing.hold = Machine::ms_to_cycles(ms);
        }
        if let Some(ms) = r.gap_ms {
            timing.gap = Machine::ms_to_cycles(ms);
        }

        let keys: Option<Vec<Key>> = match &r.keys {
            Some(names) => Some(
                names
                    .iter()
                    .map(|n| {
                        Key::from_name(n).ok_or_else(|| {
                            bad(format!(
                                "unknown key {n:?}; use a single character, or one of: {}",
                                Key::NAMES.join(", ")
                            ))
                        })
                    })
                    .collect::<Result<_, _>>()?,
            ),
            None => None,
        };
        let text = r.text.clone();
        if keys.is_none() && text.is_none() {
            return Err(bad("trs80_key needs text or keys"));
        }

        // How long the keystrokes will take is a pure function of the text and the
        // timing, so work it out here instead of asking the machine.
        //
        // That matters more than it looks. Asking would mean waiting for a reply and
        // *then* sending the run — two messages with a gap between them, and in that
        // gap the machine keeps running. At unthrottled speed it covers a video frame
        // every 65 microseconds, so a few milliseconds of scheduler delay carries it
        // clean past the scheduled typing window. Every key-down and key-up would
        // then be applied in the same instant when the run finally began, the ROM's
        // edge-triggered debounce would see nothing at all, and the whole string
        // would vanish without an error.
        let lowercase = self.session.view().config.lowercase_mod;
        let mut duration = 0;
        if let Some(t) = &text {
            duration = trs80_core::keyboard::expand_text(t, 0, &timing, lowercase).1;
        }
        if keys.is_some() {
            duration = duration.max(timing.hold);
        }

        let timeout = Machine::ms_to_cycles(r.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS));
        // Schedule the keystrokes and run for them in a single mailbox turn, so no
        // slice can execute in between and the run provably covers the window the
        // schedule just claimed.
        self.session.run_with(
            move |ctx| {
                if let Some(t) = &text {
                    ctx.machine.type_text(t, &timing, InputSource::Agent);
                }
                if let Some(k) = &keys {
                    ctx.machine.press_keys(k, &timing, InputSource::Agent);
                }
            },
            RunRequest::for_cycles(duration + CYCLES_PER_FRAME),
        )?;

        // ...then wait for the machine to react, if asked. A wait that ran out of time
        // says so in the header, as `trs80_run`'s does: it used to come back the same way
        // as one that found what it was waiting for.
        let waited = match r.settle.as_deref().unwrap_or("idle") {
            "none" => Waited::Found,
            // The literal reading: stop the moment the text is anywhere on screen.
            // Rarely what you want after typing, because the text you are waiting for
            // is usually already up there from last time.
            "text" => {
                let needle = r
                    .until_text
                    .clone()
                    .ok_or_else(|| bad("settle:\"text\" needs until_text"))?;
                let out = self.session.run(RunRequest::until(
                    StopSet::new().with(Stop::ScreenContains {
                        rect: CellRect::FULL,
                        needle,
                    }),
                    timeout,
                ))?;
                Waited::of(&out.reason)
            }
            // The default: wait until the machine is back at its input loop, and if
            // `until_text` was given, until the text is showing *as well*.
            //
            // The two conditions have to be ANDed, not raced. `RUN` with
            // until_text "READY" is the motivating case: BASIC's sign-on READY is
            // still on screen from the boot, so an OR would match instantly and
            // report a program that had barely started.
            "idle" => self.settle_idle(r.until_text.as_deref(), timeout)?,
            other => return Err(unknown("settle", other, &SETTLE)),
        };

        let body = self.echo(r.echo.as_deref().unwrap_or("tail"))?;
        Ok(Response {
            data: None,
            header: self.header(waited.note()),
            body,
        })
    }

    /// Run until the machine is idle, and — if a needle was given — until that text
    /// is on screen too. Retries because "idle" can be reached more than once: BASIC
    /// pauses at the input loop between the lines of a multi-statement command.
    ///
    /// Says whether it got there, ran out of `timeout` first, or was cut short by another
    /// caller's run.
    fn settle_idle(&mut self, needle: Option<&str>, timeout: u64) -> Result<Waited, ToolError> {
        let idle = StopSet::new().with(Stop::Idle {
            quiet_cycles: CYCLES_PER_FRAME * 6,
        });
        let mut budget = timeout;
        loop {
            let out = self.session.run(RunRequest::until(idle.clone(), budget))?;
            let waited = Waited::of(&out.reason);
            let Some(text) = needle else {
                return Ok(waited);
            };
            if let Waited::Cancelled = waited {
                return Ok(waited);
            }
            let found = self.session.with({
                let text = text.to_string();
                move |ctx| {
                    ctx.machine
                        .text(CellRect::FULL, TextEncoding::Ascii, false)
                        .contains(&text)
                }
            });
            if found {
                return Ok(Waited::Found);
            }
            budget = budget.saturating_sub(out.cycles_run.max(1));
            if budget == 0 {
                return Ok(Waited::OutOfTime);
            }
        }
    }

    /// The screen fragment returned alongside a mutating call.
    fn echo(&mut self, mode: &str) -> Result<Body, ToolError> {
        match mode {
            "none" => Ok(Body::Empty),
            "full" => Ok(Body::Text(self.read_text(
                CellRect::FULL,
                true,
                None,
                false,
            ))),
            "delta" => {
                let since = self.seen.map(|(v, _)| v);
                // Trimmed, as a screen read is by default: the derived `Default` says false,
                // where the wire's default says true.
                self.screen(ScreenReq {
                    since,
                    trim: true,
                    ..Default::default()
                })
                .map(|r| r.body)
            }
            // The last few non-blank lines: enough to see a prompt or an error,
            // rarely more than thirty tokens.
            "tail" => {
                let full = self.read_text(CellRect::FULL, true, None, false);
                let tail: Vec<&str> = full
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .rev()
                    .take(3)
                    .collect();
                Ok(Body::Text(
                    tail.into_iter().rev().collect::<Vec<_>>().join("\n"),
                ))
            }
            other => Err(unknown("echo", other, &ECHO)),
        }
    }

    fn read_text(&mut self, rect: CellRect, trim: bool, since: Option<u64>, ascii: bool) -> String {
        let enc = if ascii {
            TextEncoding::Ascii
        } else {
            TextEncoding::Unicode
        };
        let prev = match (since, self.seen) {
            (Some(v), Some((seen_v, hashes))) if v == seen_v => Some(hashes),
            _ => None,
        };
        let (text, version, hashes) = self.session.with(move |ctx| {
            let v = &ctx.machine.hw.video;
            let out = crate::encode::screen_text(v, rect, enc, trim, prev.as_ref());
            (out.text, v.version(), *v.row_hashes())
        });
        self.seen = Some((version, hashes));
        text
    }

    // ---- trs80_screen -------------------------------------------------------

    fn screen(&mut self, r: ScreenReq) -> Result<Response, ToolError> {
        let spec = r.region.clone().unwrap_or_default();
        spec.validate()?;
        let rect = spec.resolve(self.cursor());
        let note = format!("region={},{},{},{}", rect.col, rect.row, rect.w, rect.h);

        let body = match r.mode.as_deref().unwrap_or("text") {
            "text" => Body::Text(self.read_text(rect, r.trim, r.since, r.ascii)),
            "raw" => {
                let bytes = self.session.with(move |ctx| {
                    rect.cells()
                        .map(|(c, rw)| ctx.machine.hw.video.ram()[rw as usize * 64 + c as usize])
                        .collect::<Vec<u8>>()
                });
                Body::Text(encode::base64(&bytes))
            }
            "blocks" => {
                let bmp = self
                    .session
                    .with(move |ctx| ctx.machine.hw.video.render_blocks(rect));
                match r.style.unwrap_or(PixelStyle::Ascii) {
                    PixelStyle::Braille => Body::Text(encode::braille(&bmp)),
                    PixelStyle::Png => Body::Image {
                        mime: "image/png",
                        base64: encode::base64(
                            &encode::png(&bmp, r.scale.unwrap_or(4))
                                .map_err(|e| bad(e.to_string()))?,
                        ),
                    },
                    PixelStyle::Ascii => Body::Text(bmp.to_ascii('#', '.')),
                }
            }
            "pixels" => {
                let gen = self.chargen.clone();
                let bmp = self
                    .session
                    .with(move |ctx| ctx.machine.hw.video.render(&gen, rect));
                match r.style.unwrap_or(PixelStyle::Png) {
                    PixelStyle::Png => Body::Image {
                        mime: "image/png",
                        base64: encode::base64(
                            &encode::png(&bmp, r.scale.unwrap_or(2))
                                .map_err(|e| bad(e.to_string()))?,
                        ),
                    },
                    PixelStyle::Ascii => Body::Text(bmp.to_ascii('#', ' ')),
                    PixelStyle::Braille => Body::Text(encode::braille(&bmp)),
                }
            }
            other => return Err(unknown("mode", other, &MODES)),
        };

        Ok(Response {
            data: None,
            header: self.header(&note),
            body,
        })
    }

    // ---- trs80_mem ----------------------------------------------------------

    fn mem(&mut self, r: MemReq) -> Result<Response, ToolError> {
        let addr = encode::addr("addr", &r.addr)?;

        // A search from `addr`, through `len` bytes or the whole space, in the syntax the
        // window's and the phones' Find boxes take. The search existed; no tool reached it.
        if let Some(what) = &r.find {
            let needle = crate::browse::Needle::parse(what).ok_or_else(|| {
                bad("find takes \"TEXT\" in quotes, =WORD for a 16-bit value, or hex bytes")
            })?;
            let to = match r.len {
                Some(0) => return Err(bad("len 0 searches nothing")),
                Some(n) => addr.wrapping_add(n - 1),
                None => addr.wrapping_sub(1),
            };
            const MOST: usize = 32;
            let hits = self.session.with(move |ctx| {
                crate::browse::find(&needle, addr, to, MOST + 1, |a| ctx.machine.peek(a))
            });
            let shown: Vec<String> = hits.iter().take(MOST).map(|a| format!("{a:04X}")).collect();
            let text = if shown.is_empty() {
                format!("not found in {addr:04X}-{to:04X}")
            } else if hits.len() > MOST {
                format!("found at {} and more; narrow addr and len", shown.join(" "))
            } else {
                format!("found at {}", shown.join(" "))
            };
            return Ok(Response {
                data: None,
                header: self.header(""),
                body: Body::Text(text),
            });
        }

        if let Some(hex) = &r.data {
            let bytes = encode::parse_hex(hex)
                .ok_or_else(|| bad("data must be an even number of hex digits"))?;
            let n = bytes.len();
            // Read back in the same turn: ROM, and RAM the machine does not have, keep nothing
            // of a write, and `wrote=N` alone read as success.
            let lost = self.session.with(move |ctx| {
                ctx.machine.write_bytes(addr, &bytes);
                let back = ctx.machine.read_bytes(addr, bytes.len());
                encode::differing_ranges(addr, &bytes, &back)
            });
            let note = if lost.is_empty() {
                format!("wrote={n}")
            } else {
                format!("wrote={n} not_stored={lost}")
            };
            return Ok(Response {
                data: None,
                header: self.header(&note),
                body: Body::Empty,
            });
        }

        // Capped so one call cannot return the whole address space by accident.
        let len = r.len.unwrap_or(16).min(4096);
        let data = self
            .session
            .with(move |ctx| ctx.machine.read_bytes(addr, len as usize));

        let text = match r.format.as_deref().unwrap_or("hex") {
            "hex" => encode::hex_dump(addr, &data),
            "rle" => encode::hex_rle(addr, &data),
            "b64" | "base64" => encode::base64(&data),
            "u16" => data
                .chunks(2)
                .map(|c| {
                    format!(
                        "{:04X}",
                        u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)])
                    )
                })
                .collect::<Vec<_>>()
                .join(" "),
            "text" => data
                .iter()
                .map(|&b| {
                    if (0x20..0x7F).contains(&b) {
                        b as char
                    } else {
                        '.'
                    }
                })
                .collect(),
            "disasm" | "dis" => {
                // Three bytes past the range as well: an instruction that starts inside
                // it can run to four bytes, and decoding its last operands from zeros
                // turned `JP 0674h` into a plausible, wrong `JP 0074h`.
                let d = self
                    .session
                    .with(move |ctx| ctx.machine.read_bytes(addr, len as usize + 3));
                encode::disassemble(
                    addr,
                    len,
                    move |a| d.get(a.wrapping_sub(addr) as usize).copied().unwrap_or(0),
                    Some(&self.symbols),
                )
            }
            other => return Err(unknown("format", other, &MEM_FORMATS)),
        };

        let note = self
            .symbols
            .lookup(addr)
            .map(|n| format!("({n})"))
            .unwrap_or_default();
        Ok(Response {
            data: None,
            header: self.header(&note),
            body: Body::Text(text),
        })
    }

    // ---- trs80_state --------------------------------------------------------

    fn state(&mut self, r: StateReq) -> Result<Response, ToolError> {
        /// Everything `what` accepts — one entry per `want(..)` below, plus `"all"`.
        /// A key outside this set used to produce an empty body and a success header,
        /// so a caller asking for the wrong thing was told nothing at all rather than
        /// that they had asked for the wrong thing.
        const KEYS: [&str; 11] = [
            "all", "cpu", "basic", "screen", "kbd", "config", "audio", "tape", "disk", "serial",
            "events",
        ];

        let what = r.what.unwrap_or_else(|| vec!["cpu".into()]);
        if let Some(bad_key) = what.iter().find(|w| !KEYS.contains(&w.as_str())) {
            return Err(bad(format!(
                "unknown state {bad_key:?}; use one of {}",
                KEYS.join(", ")
            )));
        }
        let all = what.iter().any(|w| w == "all");
        let want = |k: &str| all || what.iter().any(|w| w == k);

        let mut out = String::new();
        if want("cpu") {
            // The registers and the program counter come back from one mailbox turn.
            // Asking for the PC separately took a second, and the machine runs between
            // the two — so the symbol annotation regularly named a different routine
            // than the PC printed directly above it.
            let (s, pc) = self.session.with(|ctx| {
                // One formatter, in `trs80-core::regs`, shared with the desktop debugger and both
                // phones. Its first line is byte-for-byte what this readout has always printed;
                // the flags, the shadow set and the top of the stack are new lines below it.
                let r = trs80_core::Registers::of(&ctx.machine);
                (r.text(), r.pc)
            });
            out.push_str(&s);
            // The same PC the registers above were read with. Asking again took a
            // second mailbox turn, and the machine runs between the two — so the
            // annotation regularly named a different routine than the PC it sat under.
            if let Some((base, name, off)) = self.symbols.nearest(pc) {
                if off < 0x200 {
                    out.push_str(&format!("\n  at {base:04X}+{off:X}  {name}"));
                }
            }
            out.push('\n');
        }
        if want("basic") {
            let s = self.session.with(|ctx| {
                let m = &ctx.machine;
                format!(
                    "TXTTAB={:04X} VARTAB={:04X} ARYTAB={:04X} STREND={:04X} \
                     FRETOP={:04X} MEMSIZ={:04X} CURLIN={:04X}",
                    m.read_u16(trs80_basic::TXTTAB),
                    m.read_u16(trs80_basic::VARTAB),
                    m.read_u16(trs80_basic::ARYTAB),
                    m.read_u16(trs80_basic::STREND),
                    m.read_u16(0x40D6),
                    m.read_u16(trs80_basic::MEMSIZ),
                    m.read_u16(0x40A7)
                )
            });
            out.push_str(&s);
            out.push('\n');
        }
        if want("screen") {
            // The sharpest of the four: `version=` is exactly what a caller passes back
            // as `since:`, so reading it off the lagging published view means the next
            // delta silently starts from the wrong place.
            let (version, cursor, wide) = self.session.with(|ctx| {
                (
                    ctx.machine.hw.video.version(),
                    ctx.machine.cursor(),
                    ctx.machine.hw.video.wide,
                )
            });
            out.push_str(&format!(
                "version={version} cursor={},{} width={}\n",
                cursor.0,
                cursor.1,
                if wide { 32 } else { 64 }
            ));
        }
        if want("kbd") {
            let s = self.session.with(|ctx| {
                let kb = &ctx.machine.hw.keyboard;
                let rows: Vec<String> = (0..8)
                    .map(|r| format!("{:02X}", kb.read(0x3800 | (1 << r))))
                    .collect();
                format!(
                    "rows={} polls={}",
                    rows.join(" "),
                    ctx.machine.hw.keyboard_polls
                )
            });
            out.push_str(&s);
            out.push('\n');
        }
        if want("config") {
            let (c, speed, alt) = self.session.with(|ctx| {
                (
                    ctx.machine.config().clone(),
                    ctx.pacer.speed(),
                    ctx.machine.hw.video.alt_charset,
                )
            });
            out.push_str(&format!(
                "ram={} ei={} lowercase={} speed={}",
                c.ram.name(),
                c.has_ei(),
                c.lowercase_mod,
                speed.label()
            ));
            // Only worth a column on a machine that has a second generator fitted.
            if self.chargen.has_alt() {
                out.push_str(if alt { " charset=b" } else { " charset=a" });
            }
            out.push('\n');
        }
        if want("audio") {
            out.push_str(&self.audio_summary(r.ms.unwrap_or(4000.0)));
            // The device's side, when there is one: frames it could not take, which is what
            // crackling is, and the last thing that went wrong with it. Both were kept and
            // never read.
            let device = self
                .session
                .with(|ctx| ctx.audio.as_ref().map(|a| (a.xruns, a.trouble(), a.muted)));
            if let Some((xruns, trouble, muted)) = device {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str(&format!(
                    "{xruns} frames the sound device could not take{}\n",
                    if muted { ", muted" } else { "" }
                ));
                if let Some(t) = trouble {
                    out.push_str(&format!("sound device: {t}\n"));
                }
            }
        }
        // Everything the core reports about itself that is not a register or a pixel:
        // printer output, drive selects, width and character-generator switches, and
        // writes to ports nothing answers. The core has always pushed these into a
        // bounded queue; until now nothing ever read it, so they were produced,
        // discarded, and invisible.
        if want("events") {
            let (events, dropped) = self
                .session
                .with(|ctx| (ctx.take_events(), std::mem::take(&mut ctx.events_dropped)));
            // Said first: what follows is then known to be the newest part, not all of it.
            // The printout itself is never among what is lost; the host keeps it apart.
            if dropped > 0 {
                out.push_str(&format!(
                    "events dropped {dropped} (the oldest, before anything read them)\n"
                ));
            }
            if events.is_empty() {
                if dropped == 0 {
                    out.push_str("events none\n");
                }
            } else {
                // Printer bytes are the common case and are worth reading as text.
                let printed: String = events
                    .iter()
                    .filter_map(|e| match e {
                        trs80_core::MachineEvent::PrinterByte(b) => Some(*b as char),
                        _ => None,
                    })
                    .collect();
                if !printed.is_empty() {
                    out.push_str(&format!("printer {:?}\n", printed));
                }
                for e in events
                    .iter()
                    .filter(|e| !matches!(e, trs80_core::MachineEvent::PrinterByte(_)))
                {
                    out.push_str(&format!("event {}\n", event_said(e)));
                }
            }
        }

        if want("serial") {
            // Bytes could go out over `--serial tcp:…` with nothing outside the emulated
            // machine able to read them back: the host recorded a transcript and there
            // was no way to ask for it.
            let line = self.session.with(|ctx| {
                let card = ctx.machine.hw.serial.as_ref();
                let Some(card) = card else {
                    return "no RS-232 card fitted\n".to_string();
                };
                let (rx, tx) = card.baud();
                let sent = ctx.serial.transcript();
                let got = ctx.serial.received();
                let lost = ctx.serial.lost();
                let off = |n: u64| match n {
                    0 => String::new(),
                    n => format!(" (+{n} dropped off the front)"),
                };
                let mut said = format!(
                    "serial {} {rx}/{tx} baud, sent {} byte(s){}, received {} byte(s){}{}\n",
                    ctx.serial.endpoint().label(),
                    sent.len(),
                    off(ctx.serial.dropped()),
                    got.len(),
                    off(ctx.serial.received_dropped()),
                    if lost > 0 {
                        format!(", {lost} byte(s) no peer got")
                    } else {
                        String::new()
                    },
                );
                // The bytes themselves, the last few of each way, quoted as printer output is:
                // the counts alone could not say what went over a socket.
                said.push_str(&serial_tail("sent", sent));
                said.push_str(&serial_tail("got", got));
                said
            });
            out.push_str(&line);
        }
        if want("disk") {
            // Through the mailbox rather than off the published view: a machine idling
            // at a prompt may not run a slice for milliseconds, and a caller that has
            // just put a disk in should not be told the drive is empty.
            let (d, cfg) = self
                .session
                .with(|ctx| (trs80_host::disk_view(ctx), ctx.machine.config().clone()));
            let d = &d;
            if !d.fitted {
                out.push_str("no floppy controller fitted\n");
            } else {
                for (i, slot) in d.drives.iter().enumerate() {
                    match slot {
                        Some(s) => out.push_str(&format!(
                            "drive{i} {} track {}{}{}{}\n",
                            s.label,
                            s.track,
                            if d.select & (1 << i) != 0 {
                                " SELECTED"
                            } else {
                                ""
                            },
                            if s.write_protect { " protected" } else { "" },
                            if s.dirty { " modified" } else { "" },
                        )),
                        // A drive not on the cable is not empty, it is not there.
                        None if cfg.has_drive(i) => out.push_str(&format!("drive{i} empty\n")),
                        None => {}
                    }
                }
                out.push_str(&format!(
                    "motor={} density={}{}\n",
                    if d.motor { "on" } else { "off" },
                    if d.double_density { "double" } else { "single" },
                    if d.side != 0 { " side 1" } else { "" }
                ));
            }
        }

        if want("tape") {
            // Like the drive arm above, and for the same reason: a deck that has just
            // been loaded is not in the published view yet.
            let (c, cfg) = self
                .session
                .with(|ctx| (trs80_host::cassette_view(ctx), ctx.machine.config().clone()));
            let c = &c;
            for (i, deck) in c.decks.iter().enumerate() {
                match deck {
                    Some((name, pos)) => out.push_str(&format!(
                        "deck{} {} at {:.1}s{}\n",
                        i,
                        name,
                        pos,
                        if c.recording == Some(i) { " REC" } else { "" }
                    )),
                    // Deck 1 is the Expansion Interface's: without one it is not there.
                    // Recording into an empty deck is the usual case, and said nothing.
                    None if cfg.has_deck(i) => out.push_str(&format!(
                        "deck{i} empty{}\n",
                        if c.recording == Some(i) { " REC" } else { "" }
                    )),
                    None => {}
                }
            }
            out.push_str(&format!(
                "motor={} unit=deck{}{}\n",
                if c.motor { "on" } else { "off" },
                // Named as the deck lines above name it: it was 1 or 2 beside deck0 and deck1.
                c.unit,
                if c.dropped > 0 { " INCOMPLETE" } else { "" }
            ));
        }

        Ok(Response {
            data: None,
            header: self.header(""),
            body: Body::Text(out),
        })
    }

    /// Tokenise a BASIC program and write it straight into memory.
    ///
    /// `NEW` is typed first rather than replicating what it does. BASIC's own edit
    /// path runs `CLEAR` at `1B5Dh`, which touches ten locations including the `DATA`
    /// pointer, the 26 default variable types, `FRETOP` and the stack pointer; two of
    /// those are easy to get subtly wrong in ways that surface hours later as a
    /// corrupted string heap. Four keystrokes is a small price against 65 ms of
    /// emulated debounce for every character of the program.
    fn inject_basic(&mut self, src: &str) -> Result<String, ToolError> {
        let tokens = self
            .session
            .with(|ctx| trs80_basic::Tokens::from_rom_or_level2(&ctx.machine.roms().system));
        let program = trs80_basic::tokenize(src, &tokens).map_err(|e| {
            let lines = e.iter().map(|d| d.to_string()).collect();
            bad(cut_list(lines, 20, 0).trim_end().to_string())
        })?;

        self.key(KeyReq {
            text: Some("NEW\n".into()),
            settle: Some("idle".into()),
            echo: Some("none".into()),
            ..Default::default()
        })?;

        let (txttab, memsiz, first) = self.session.with(|ctx| {
            let txttab = ctx.machine.read_u16(trs80_basic::TXTTAB);
            (
                txttab,
                ctx.machine.read_u16(trs80_basic::MEMSIZ),
                ctx.machine.read_u16(txttab),
            )
        });
        // Did `NEW` actually run? It is typed above with `settle:"idle"`, and
        // `settle_idle` returned when its budget ran out as readily as when the
        // machine went quiet — so on a machine that is *running* a program the
        // keystrokes are swallowed, the settle times out, and everything below used to
        // carry on: writing a tokenised program over the running one's text area and
        // moving VARTAB, ARYTAB and STREND underneath the interpreter. `prepare` only
        // checks that it fits under MEMSIZ, so nothing downstream could tell either.
        // The result was a crash or garbage with no error anywhere.
        //
        // An empty program is two zero bytes at TXTTAB — the end-of-program marker —
        // so this asks the machine whether `NEW` took, rather than trusting that it
        // was delivered.
        if first != 0 {
            return Err(ToolError::NotAtPrompt);
        }
        let inj = trs80_basic::Injection::prepare(&program, txttab, memsiz, 512)
            .map_err(|e| bad(e.to_string()))?;
        let vartab = inj.vartab();
        let size = inj.image.len();
        let image = inj.image;
        let lines = program.lines.len();

        self.session.with(move |ctx| {
            let m = &mut ctx.machine;
            m.write_bytes(txttab, &image);
            // VARTAB, ARYTAB and STREND are the only pointers that move with the size
            // of the program; CLEAR derives the latter two from the first (1B83).
            for addr in [
                trs80_basic::VARTAB,
                trs80_basic::ARYTAB,
                trs80_basic::STREND,
            ] {
                m.write_bytes(addr, &vartab.to_le_bytes());
            }
        });
        self.seen = None;
        Ok(format!(
            "injected {lines} line(s), {size} bytes at {txttab:04X}"
        ))
    }

    /// What the machine has been playing, as a handful of lines.
    ///
    /// The Model I has no sound hardware; games make noise by toggling the cassette
    /// DAC. An agent cannot listen to a waveform and PCM would cost thousands of
    /// tokens, so the transition log is segmented into tones instead — about thirty
    /// tokens for a complete answer to "did it beep, and at what pitch".
    ///
    /// This works whether or not a speaker is attached: capture always runs, only
    /// playback is optional.
    fn audio_summary(&mut self, ms: f64) -> String {
        let cycles = Machine::ms_to_cycles(ms);
        let segments = self.session.with(move |ctx| {
            let now = ctx.machine.cycles();
            trs80_tape::tone::segment(ctx.tape.recent(now, cycles), 8)
        });
        trs80_tape::tone::describe(&segments)
    }

    // ---- trs80_debug --------------------------------------------------------

    fn debug(&mut self, r: DebugReq) -> Result<Response, ToolError> {
        // An address that was given but could not be read is a different mistake from one that was
        // not given, and saying "break needs an address" to somebody who wrote `03E3` sends them
        // looking for a missing argument. `parse_addr` ends by trying decimal, so a bare hex string
        // is not an address at all — which is exactly the mistake worth naming.
        let addr = parse_reg(&r.addr, "addr")?;
        let end = parse_reg(&r.end, "end")?;

        let text = match r.op.as_str() {
            "break" => {
                let a = addr.ok_or_else(|| bad("break needs an address"))?;
                // Said either way, still as a success: arming one already there is no fault.
                match self.session.with(move |ctx| ctx.machine.breakpoints.add(a)) {
                    true => format!("breakpoint at {a:04X}"),
                    false => format!("breakpoint at {a:04X} was already set"),
                }
            }
            "unbreak" => {
                let a = addr.ok_or_else(|| bad("unbreak needs an address"))?;
                // It said "removed" with nothing there.
                match self
                    .session
                    .with(move |ctx| ctx.machine.breakpoints.remove(a))
                {
                    true => format!("removed breakpoint at {a:04X}"),
                    false => format!("no breakpoint at {a:04X}"),
                }
            }
            "breaks" => self.session.with(|ctx| {
                let list = ctx.machine.breakpoints.list();
                let mut out = if list.is_empty() {
                    String::from("no breakpoints")
                } else {
                    list.iter()
                        .map(|a| format!("{a:04X}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                // The watches too, a line each: nothing listed them, so a watch armed and
                // forgotten stopped runs with no way to see why.
                for (lo, hi, write) in ctx.machine.hw.watch.list() {
                    let rw = if write { "w" } else { "r" };
                    out.push_str(&format!("\nwatch {lo:04X}-{hi:04X} {rw}"));
                }
                out
            }),
            "clear" => {
                self.session.with(|ctx| {
                    ctx.machine.breakpoints.clear();
                    ctx.machine.hw.watch.clear();
                });
                "cleared".into()
            }
            "step" => {
                let n = r.count.unwrap_or(1).min(10_000);
                self.session.with(move |ctx| {
                    let mut out = String::new();
                    for _ in 0..n {
                        let pc = ctx.machine.cpu.pc;
                        let insn = trs80_core::disasm::disassemble(pc, |a| ctx.machine.peek(a));
                        out.push_str(&format!("{pc:04X}  {}\n", insn.text));
                        ctx.machine.step();
                    }
                    out
                })
            }
            "over" => {
                // Step one instruction, but run a call, a restart or a repeating block
                // instruction through to where it comes back, by the same rule as the
                // window's step over: matching the text `CALL` or `RST` left LDIR to be
                // stepped one byte at a time, and sent `RST 08h` to a byte it skips.
                // The step and the program counter it produced come back together. Two
                // turns would let the machine run between them, and this reply is
                // entirely about where the machine now is.
                let (targets, stepped_to) = self.session.with(|ctx| {
                    let pc = ctx.machine.cpu.pc;
                    match trs80_host::step_over_returns(&ctx.machine, pc) {
                        Some(backs) => (Some(backs), pc),
                        None => {
                            ctx.machine.step();
                            (None, ctx.machine.cpu.pc)
                        }
                    }
                });
                match targets {
                    Some(backs) => {
                        let t = backs[0];
                        // The outcome was discarded, so a run that hit its deadline — or
                        // a breakpoint sitting on the very PC being stepped from — still
                        // reported "stepped over to", naming an address never reached.
                        let stops = backs
                            .iter()
                            .fold(StopSet::new(), |set, &b| set.with(Stop::Pc(b)));
                        let out = self
                            .session
                            .run(RunRequest::until(stops, Machine::ms_to_cycles(5_000.0)))?;
                        let now = self.session.with(|ctx| ctx.machine.cpu.pc);
                        match out.reason {
                            StopReason::Condition(_) => format!("stepped over to {now:04X}"),
                            StopReason::Breakpoint(a) => {
                                format!("did not step over {t:04X}: stopped at breakpoint {a:04X}")
                            }
                            other => format!(
                                "did not step over {t:04X}: {} at PC={now:04X}",
                                match other {
                                    StopReason::Deadline => "ran out of time",
                                    StopReason::Halted => "executed HALT",
                                    StopReason::Paused => "the machine was paused",
                                    StopReason::Cancelled => "another caller started a run",
                                    _ => "stopped",
                                }
                            ),
                        }
                    }
                    // `step` reports the instruction it ran; this said only "stepped",
                    // so a caller lost the PC on every non-CALL.
                    None => format!("stepped to {stepped_to:04X}"),
                }
            }
            "trace" => {
                // Capped, like `step` and `mem` above: this reaches Vec::with_capacity
                // directly, and an allocation failure is an abort no caller can catch.
                let n = r.count.unwrap_or(0).min(100_000) as usize;
                if n == 0 {
                    self.session.with(|ctx| {
                        let out = ctx
                            .machine
                            .trace
                            .iter()
                            .map(|e| {
                                format!(
                                    "{:>10} {:04X} AF={:04X} BC={:04X} DE={:04X} HL={:04X}",
                                    e.cycle, e.pc, e.af, e.bc, e.de, e.hl
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        ctx.machine.trace.disable();
                        if out.is_empty() {
                            "trace off".into()
                        } else {
                            out
                        }
                    })
                } else {
                    self.session
                        .with(move |ctx| ctx.machine.trace = trs80_core::Trace::with_capacity(n));
                    format!("tracing the last {n} instructions")
                }
            }
            "watch" => {
                let a = addr.ok_or_else(|| bad("watch needs an address"))?;
                let b = end.unwrap_or(a);
                // A range that ends before it starts never fires, and "watching 7D10-7D00"
                // read as though it would.
                if b < a {
                    return Err(bad(format!(
                        "end {b:04X} comes before addr {a:04X}; give the lower address as addr"
                    )));
                }
                let write = r.write.unwrap_or(true);
                self.session.with(move |ctx| {
                    let w = &mut ctx.machine.hw.watch;
                    if write {
                        w.watch_write(a, b);
                    } else {
                        w.watch_read(a, b);
                    }
                });
                format!(
                    "watching {a:04X}-{b:04X} for {}",
                    if write { "writes" } else { "reads" }
                )
            }
            // One range, as it was armed, when an address is given; every range when not. It
            // cleared every range whatever it was given.
            "unwatch" => match addr {
                Some(a) => {
                    let b = end.unwrap_or(a);
                    let write = r.write.unwrap_or(true);
                    let was = self
                        .session
                        .with(move |ctx| ctx.machine.hw.watch.remove(a, b, write));
                    let what = if write { "writes" } else { "reads" };
                    if !was {
                        return Err(bad(format!(
                            "nothing watches {a:04X}-{b:04X} for {what}; `breaks` lists what does"
                        )));
                    }
                    format!("stopped watching {a:04X}-{b:04X} for {what}")
                }
                None => {
                    self.session.with(|ctx| ctx.machine.hw.watch.clear());
                    "watchpoints cleared".into()
                }
            },
            other => return Err(unknown("debug op", other, &DEBUG_OPS)),
        };

        Ok(Response {
            data: None,
            header: self.header(""),
            body: Body::Text(text),
        })
    }

    // ---- trs80_file ---------------------------------------------------------
}

/// How many of the last bytes each way `trs80_state` serial shows.
const SERIAL_TAIL: usize = 256;

/// `sent "HELLO"`, or `sent (the last 256) "..."` for a longer conversation: the tail of one
/// direction, quoted as printer output is. Nothing when nothing went that way.
fn serial_tail(what: &str, bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let from = bytes.len().saturating_sub(SERIAL_TAIL);
    let text: String = bytes[from..].iter().map(|&b| b as char).collect();
    let cut = if from > 0 {
        format!(" (the last {SERIAL_TAIL})")
    } else {
        String::new()
    };
    format!("{what}{cut} {text:?}\n")
}

/// One event in words, with ports and values in hex as every other readout has them. It was
/// the Debug form, `UnknownPortWrite { port: 255, value: 0 }`, in decimal.
pub(crate) fn event_said(e: &trs80_core::MachineEvent) -> String {
    use trs80_core::MachineEvent as E;
    match *e {
        E::PrinterByte(b) => format!("printer {b:02X}"),
        E::CassetteMotor { cycle, on } => {
            format!(
                "cassette motor {} at cycle {cycle}",
                if on { "on" } else { "off" }
            )
        }
        E::CassetteUnit(unit) => format!("cassette deck {unit} selected"),
        E::DiskSelect(select) => {
            let drives: Vec<String> = (0..4)
                .filter(|d| (select >> d) & 1 == 1)
                .map(|d| d.to_string())
                .collect();
            match drives.as_slice() {
                [] => "no drive selected".to_string(),
                [one] => format!("drive {one} selected"),
                [rest @ .., last] => format!("drives {} and {last} selected", rest.join(", ")),
            }
        }
        E::WidthChanged { wide } => format!("screen {} columns", if wide { 32 } else { 64 }),
        E::CharGenChanged { alt } => {
            format!(
                "{} character generator",
                if alt { "second" } else { "first" }
            )
        }
        E::UnknownPortWrite { port, value } => {
            format!("out {port:02X}={value:02X}, no device answers")
        }
    }
}

/// A list for a reply: the first `shown` lines, then how many more there were, counting
/// `beyond` that were never collected. The assembler's errors, its warnings and BASIC's errors
/// each cut their own way, and two never said what they left out.
pub(crate) fn cut_list(lines: Vec<String>, shown: usize, beyond: u32) -> String {
    let hidden = lines.len().saturating_sub(shown) as u32 + beyond;
    let mut out: String = lines.into_iter().take(shown).map(|l| l + "\n").collect();
    if hidden > 0 {
        out.push_str(&format!("... and {hidden} more\n"));
    }
    out
}

#[cfg(test)]
mod tests;
