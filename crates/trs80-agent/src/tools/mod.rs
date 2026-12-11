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
use trs80_core::InputSource;
use trs80_core::ROWS;
use trs80_core::{
    CellRect, CharGen, Cpu, Key, Machine, Roms, Stop, StopReason, StopSet, TextEncoding,
    TypingTiming, CYCLES_PER_FRAME,
};
use trs80_host::{RunRequest, Session, Speed};

mod check;
mod debug;
mod file;
mod key;
mod mem;
mod request;
mod run;
mod screen;
mod state;
use check::{check_container, check_deck, check_drive, disk_format_of, parse_reg, parse_reg8};
pub use file::snapshot_from;
pub use request::*;
// `bad` is part of the contract, not of the dispatcher, but every handler here reaches for it.
use request::{bad, Waited, CANCELLED_NOTE, TIMEOUT_NOTE};

/// How long a run, call or key wait may take when the request names no limit, in emulated
/// milliseconds. Nothing may wedge the machine thread.
const DEFAULT_TIMEOUT_MS: f64 = 10_000.0;

/// How long the keyboard must go unread for the machine to count as idle: six frames, a tenth
/// of a second, past any key-repeat or cursor-blink poll.
const IDLE_QUIET: u64 = CYCLES_PER_FRAME * 6;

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
    /// A reply with its header and no typed values, which is most of them.
    fn reply(&self, note: &str, body: Body) -> Response {
        Response {
            data: None,
            header: self.header(note),
            body,
        }
    }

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

        self.key(KeyReq::typing("NEW\n".into()))?;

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
