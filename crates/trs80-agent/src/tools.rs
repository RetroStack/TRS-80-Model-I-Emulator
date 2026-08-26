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
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use trs80_core::keyboard::InputSource;
use trs80_core::video::ROWS;
use trs80_core::{
    CellRect, CharGen, Cpu, Key, Machine, Roms, Stop, StopReason, StopSet, TextEncoding,
    TypingTiming, CYCLES_PER_FRAME,
};
use trs80_host::{Pace, RunRequest, Session, Speed};

/// Where a called routine returns to.
///
/// The address is in the memory-mapped I/O hole, which decodes to `FF` and which no
/// real code ever executes from, so stopping on it cannot collide with the ROM, with
/// BASIC, or with the routine under test. Nothing is ever fetched from it either: the
/// stop is evaluated at the instruction boundary *before* execution, so what the
/// address reads as does not matter.
const CALL_RETURN: u16 = 0x3000;

/// What a caller can ask for.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "tool", rename_all = "snake_case")]
pub enum Request {
    /// Reset, advance emulated time, call a routine, start a program, or run until
    /// something happens.
    ///
    /// Boxed only to keep the enum from being sized by its largest variant; `Box<T>`
    /// is transparent to serde, so the wire format is unaffected.
    Trs80Run(Box<RunReq>),
    /// Type text or press named keys.
    Trs80Key(KeyReq),
    /// Read the screen as text, block graphics, or pixels.
    Trs80Screen(ScreenReq),
    /// Read or write memory.
    Trs80Mem(MemReq),
    /// CPU registers, cursor, BASIC pointers, configuration.
    Trs80State(StateReq),
    /// Breakpoints, stepping, tracing.
    Trs80Debug(DebugReq),
    /// Programs, snapshots and checkpoints.
    Trs80File(FileReq),
}

// ---------------------------------------------------------------------------
// Regions
// ---------------------------------------------------------------------------

/// Where on the screen to look.
///
/// Character cells are the unit, because that is what the ROM, `PRINT @`, the cursor
/// and the user's mental model all speak in. Pixel rectangles are accepted and
/// snapped outward to whole cells; the resolved rectangle comes back in the header so
/// the caller knows what it got.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum RegionSpec {
    /// `"all"`, `"cursor"`, `"line"`, `"top"` or `"bottom"`.
    Named(String),
    /// `[col, row, width, height]` in character cells.
    Cells([i32; 4]),
    /// `{"px": [x, y, width, height]}` in pixels.
    Pixels { px: [i32; 4] },
}

impl Default for RegionSpec {
    fn default() -> Self {
        RegionSpec::Named("all".into())
    }
}

impl RegionSpec {
    /// The names [`RegionSpec::Named`] accepts.
    pub const NAMES: [&'static str; 5] = ["all", "cursor", "line", "top", "bottom"];

    /// `None` if this names a region that does not exist.
    ///
    /// `resolve` falls back to the whole screen for anything it does not recognise,
    /// which is the right behaviour once a region has been accepted but the wrong
    /// answer to give a caller who asked for something else — they get a screenful of
    /// text and no indication that the region they named was ignored.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            RegionSpec::Named(n) if !Self::NAMES.contains(&n.to_ascii_lowercase().as_str()) => {
                Err(format!(
                    "unknown region {n:?}; use one of {} , [col,row,w,h], or {{\"px\":[…]}}",
                    Self::NAMES.join(", ")
                ))
            }
            _ => Ok(()),
        }
    }

    pub fn resolve(&self, cursor: (u8, u8)) -> CellRect {
        match self {
            RegionSpec::Named(n) => match n.to_ascii_lowercase().as_str() {
                // A box around the cursor: wide enough for the statement being typed
                // and a few lines of context, which is what "what is going on right
                // now" almost always means.
                "cursor" => CellRect::around(cursor.0, cursor.1, 20, 5),
                "line" => CellRect::new(0, cursor.1 as i32, 64, 1).unwrap_or(CellRect::FULL),
                "top" => CellRect::new(0, 0, 64, 4).unwrap_or(CellRect::FULL),
                "bottom" => CellRect::new(0, 12, 64, 4).unwrap_or(CellRect::FULL),
                _ => CellRect::FULL,
            },
            RegionSpec::Cells([c, r, w, h]) => {
                CellRect::new(*c, *r, *w, *h).unwrap_or(CellRect::FULL)
            }
            RegionSpec::Pixels { px: [x, y, w, h] } => {
                CellRect::from_pixels(*x, *y, *w, *h).unwrap_or(CellRect::FULL)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Request payloads
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RunReq {
    /// `"hard"` for a power cycle, `"soft"` for the RESET button (an NMI, which warm
    /// starts BASIC with the program intact). `"power"`/`"cold"` and `"button"`/`"nmi"`
    /// are accepted spellings of the two. Anything else is an error rather than a
    /// guess, because guessing wrong here costs the caller their program.
    #[serde(default)]
    pub reset: Option<String>,
    /// Advance this many milliseconds of emulated time.
    #[serde(default)]
    pub ms: Option<f64>,
    /// `"change"`, `"idle"`, `"halt"`, `"input"` or `"pc"`.
    #[serde(default)]
    pub until: Option<String>,
    /// Run until this text appears in `region`.
    #[serde(default)]
    pub until_text: Option<String>,
    #[serde(default)]
    pub region: Option<RegionSpec>,
    /// Screen version to compare against for `until: "change"`.
    #[serde(default)]
    pub since: Option<u64>,
    /// Target address for `until: "pc"`.
    #[serde(default)]
    pub pc: Option<String>,
    /// Start the program at this address and leave it running.
    ///
    /// The program counter (and `sp`, if given) is set, a halted CPU is woken, and
    /// nothing is restored afterwards — which is the point, for a game loop or anything
    /// else that never returns. The run then obeys the same `ms` / `until` /
    /// `until_text` conditions as any other; reaching the deadline is not a timeout
    /// here, since a program still running is the success case. IFF and IM are left as
    /// they are, and a breakpoint at the entry fires before the first instruction. Not
    /// combinable with `call`, `reset`, `pause`, or the register arguments, which
    /// belong to `call`.
    #[serde(default)]
    pub start: Option<String>,
    /// Call the machine-code routine at this address and report what it returned.
    ///
    /// Runs until the routine's own `RET`, then puts the machine back exactly as it
    /// was, so a routine can be tried without a BASIC program underneath it and
    /// without disturbing whatever was on screen.
    #[serde(default)]
    pub call: Option<String>,
    /// Register values to pass to `call`, each an address-style number.
    #[serde(default)]
    pub a: Option<String>,
    #[serde(default)]
    pub bc: Option<String>,
    #[serde(default)]
    pub de: Option<String>,
    #[serde(default)]
    pub hl: Option<String>,
    #[serde(default)]
    pub ix: Option<String>,
    #[serde(default)]
    pub iy: Option<String>,
    /// Stack pointer for `call` or `start`. Defaults to whatever the machine is using.
    #[serde(default)]
    pub sp: Option<String>,
    /// Ceiling in emulated milliseconds. Always applied; defaults to 10 seconds.
    #[serde(default)]
    pub timeout_ms: Option<f64>,
    /// `"realtime"`, `"max"`, or a multiplier such as `"0.5"`.
    #[serde(default)]
    pub speed: Option<String>,
    #[serde(default)]
    pub pause: Option<bool>,
    /// Run at the configured speed instead of flat out, so a human can watch.
    #[serde(default)]
    pub watch: bool,
    /// How much screen to echo back: `"none"`, `"tail"` (default), `"delta"`, `"full"`.
    #[serde(default)]
    pub echo: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct KeyReq {
    /// Text to type. `\n` is ENTER, `\t` is the right arrow, `\x08` the left.
    #[serde(default)]
    pub text: Option<String>,
    /// Named keys pressed together, e.g. `["BREAK"]` or `["SHIFT", "AT"]`.
    #[serde(default)]
    pub keys: Option<Vec<String>>,
    #[serde(default)]
    pub hold_ms: Option<f64>,
    #[serde(default)]
    pub gap_ms: Option<f64>,
    /// `"none"`, `"idle"` (default) or `"text"` with `until_text`.
    #[serde(default)]
    pub settle: Option<String>,
    #[serde(default)]
    pub until_text: Option<String>,
    #[serde(default)]
    pub timeout_ms: Option<f64>,
    #[serde(default)]
    pub echo: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenReq {
    #[serde(default)]
    pub region: Option<RegionSpec>,
    /// `"text"` (default), `"blocks"`, `"pixels"` or `"raw"`.
    #[serde(default)]
    pub mode: Option<String>,
    /// Return only rows that changed since this screen version.
    #[serde(default)]
    pub since: Option<u64>,
    /// Strip trailing blanks. On by default.
    #[serde(default = "yes")]
    pub trim: bool,
    /// For `pixels`: `"png"` (default), `"ascii"` or `"braille"`.
    #[serde(default)]
    pub style: Option<PixelStyle>,
    /// Integer upscale for PNG output, 1-4. Defaults to 4 for `blocks` (the 128x48
    /// layer needs the magnification to be legible) and 2 for `pixels`.
    #[serde(default)]
    pub scale: Option<u32>,
    /// Emit plain ASCII rather than arrows and Unicode block characters.
    #[serde(default)]
    pub ascii: bool,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MemReq {
    /// Decimal, `0x3C00`, `&H3C00`, `3C00h` or `$3C00`.
    pub addr: String,
    #[serde(default)]
    pub len: Option<u16>,
    /// Hex bytes to write. Present means write, absent means read.
    #[serde(default)]
    pub data: Option<String>,
    /// `"hex"` (default), `"rle"`, `"b64"`, `"u16"`, `"text"` or `"disasm"`.
    #[serde(default, rename = "as")]
    pub format: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StateReq {
    /// How far back an `audio` summary should look, in emulated milliseconds.
    #[serde(default)]
    pub ms: Option<f64>,
    /// Any of `"cpu"`, `"basic"`, `"screen"`, `"kbd"`, `"config"`, `"audio"`,
    /// `"tape"`, `"disk"`, `"events"`, or `"all"`.
    #[serde(default)]
    pub what: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DebugReq {
    /// `"break"`, `"unbreak"`, `"breaks"`, `"clear"`, `"step"`, `"over"`, `"trace"`,
    /// `"watch"`, `"unwatch"`.
    pub op: String,
    #[serde(default)]
    pub addr: Option<String>,
    #[serde(default)]
    pub end: Option<String>,
    #[serde(default)]
    pub count: Option<u32>,
    #[serde(default)]
    pub write: Option<bool>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FileReq {
    /// `"save"`, `"load"`, `"list"`, `"drop"`, `"eject"` or `"record"`.
    pub op: String,
    /// `"checkpoint"` (default) or `"snapshot"` for machine state; `"bas"` for a BASIC
    /// program, tokenised and written straight into memory; `"asm"` for Z80 source,
    /// assembled into memory at its `ORG`; `"cas"`, `"wav"` or `"cpt"` for a tape, with
    /// `"tape"` accepted as a synonym that picks the container from the path; `"disk"`
    /// for a floppy image, whose container is always read from its contents.
    #[serde(default)]
    pub kind: Option<String>,
    /// A checkpoint name; for `save asm` the start address; for `load asm` the origin
    /// to use when the source has no `ORG`.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub path: Option<PathBuf>,
    #[serde(default)]
    pub source: Option<String>,
    /// Which cassette deck, 0 or 1. There are only two, so anything higher is an error
    /// rather than a silent clamp onto deck 1. Replies number them the same way, as the
    /// floppy drives do.
    #[serde(default)]
    pub deck: Option<usize>,
    /// For `save asm`: how many bytes to disassemble.
    #[serde(default)]
    pub len: Option<u16>,
    /// Which floppy drive, 0 to 3. Deliberately not `deck`: a tape deck and a disk
    /// drive are different things, and one number for both would silently put a disk in
    /// a cassette recorder.
    #[serde(default)]
    pub drive: Option<usize>,
    /// Force `load bas` to type the program in rather than injecting it, for a
    /// machine that is not sitting at the BASIC prompt.
    #[serde(default, rename = "type")]
    pub r#type: bool,
}

// ---------------------------------------------------------------------------
// Responses
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Response {
    pub header: String,
    pub body: Body,
    /// Values a program wants, alongside the prose a model wants.
    ///
    /// The body is written for an LLM to read, and in-process callers were reduced to
    /// scraping it: the CLI recovered an assembly entry point by splitting the English
    /// on `"entry="`, in two places, with two parsers that disagreed on failure — while
    /// the assembler had handed over a typed `Option<u16>` a few frames earlier.
    ///
    /// Additive on purpose. The prose stays exactly as it was, because a human reading
    /// the CLI wants it and a test asserts on it.
    pub data: Option<serde_json::Value>,
}

#[derive(Clone, Debug)]
pub enum Body {
    Text(String),
    Image { mime: &'static str, base64: String },
    Empty,
}

impl Response {
    /// The entry point of whatever was just assembled, if there was one.
    ///
    /// One place that knows how the value is carried, so front-ends do not each invent
    /// their own way of getting at it. Two of them used to scrape the prose, with
    /// parsers that disagreed about what a missing value looked like.
    pub fn entry(&self) -> Option<u16> {
        self.data.as_ref()?.get("entry")?.as_u64().map(|v| v as u16)
    }

    /// Flatten to plain text, for the CLI and for clients that cannot take images.
    pub fn to_text(&self) -> String {
        match &self.body {
            Body::Text(t) if t.is_empty() => self.header.clone(),
            Body::Text(t) => format!("{}\n{}", self.header, t.trim_end_matches('\n')),
            Body::Image { mime, base64 } => {
                format!(
                    "{}\n[{} image, {} base64 chars]",
                    self.header,
                    mime,
                    base64.len()
                )
            }
            Body::Empty => self.header.clone(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    #[error("{0}")]
    Bad(String),
    #[error("{0}")]
    Host(#[from] trs80_host::HostError),
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

fn bad(msg: impl Into<String>) -> ToolError {
    ToolError::Bad(msg.into())
}

/// An address-style register value, as `call` and `start` take them.
///
/// Hex needs a marker. Responses print addresses bare (`entry=7D00`), so feeding one
/// straight back is the obvious mistake to make; say what the accepted forms are
/// rather than just refusing.
fn parse_reg(v: &Option<String>, what: &str) -> Result<Option<u16>, ToolError> {
    match v {
        None => Ok(None),
        Some(s) => encode::parse_addr(s)
            .map(|n| Some(n as u16))
            .ok_or_else(|| {
                bad(format!(
                "{what}: hex needs a marker — 0x{s}, {s}h or ${s} — or give decimal (got {s:?})"
            ))
            }),
    }
}

/// The container is decided by the path, so a `kind` that names a different one is a
/// mistake worth reporting rather than ignoring.
///
/// `insert` and `save` both derive the format from the extension, which meant `kind`
/// was accepted and then discarded: `{"kind":"wav","path":"x.cas"}` loaded a CAS file
/// and said nothing. `"tape"` is the spelling that means "whatever the path says".
fn check_container(kind: &str, path: &std::path::Path) -> Result<(), ToolError> {
    if kind == "tape" {
        return Ok(());
    }
    let actual = trs80_host::TapeFormat::of_path(path);
    let named = match kind {
        "cas" => trs80_host::TapeFormat::Cas,
        "wav" => trs80_host::TapeFormat::Wav,
        "cpt" => trs80_host::TapeFormat::Cpt,
        _ => return Ok(()),
    };
    if named != actual {
        return Err(bad(format!(
            "kind {kind:?} does not match {}, which is {actual:?}; \
             use kind \"tape\" to take the container from the path",
            path.display()
        )));
    }
    Ok(())
}

/// A machine has two cassette decks, so `deck` is 0 or 1.
///
/// This used to be `.min(1)`, which quietly turned every out-of-range deck into deck 1
/// — so `{"deck": 2}` ejected a tape the caller had not named.
fn check_drive(drive: Option<usize>) -> Result<usize, ToolError> {
    match drive.unwrap_or(0) {
        d if d < 4 => Ok(d),
        other => Err(bad(format!(
            "drive {other} does not exist; the cable carries four, 0 to 3"
        ))),
    }
}

fn check_deck(deck: Option<usize>) -> Result<usize, ToolError> {
    match deck.unwrap_or(0) {
        d @ (0 | 1) => Ok(d),
        other => Err(bad(format!(
            "deck {other} does not exist; there are two, 0 and 1"
        ))),
    }
}

// ---------------------------------------------------------------------------
// The agent
// ---------------------------------------------------------------------------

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
            chargen: CharGen::new(roms).ok_or_else(|| bad("character ROM must be 1024 bytes"))?,
            root,
        })
    }

    /// Where the file tool is confined to.
    pub fn root(&self) -> &Root {
        &self.root
    }

    /// `ok t=5610ms v=94 cur=14,1 idle`
    fn header(&self, extra: &str) -> String {
        let v = self.session.view();
        let state = if v.halted {
            "halted"
        } else if v.paused {
            "paused"
        } else if v.running_job {
            "running"
        } else {
            "idle"
        };
        let mut h = format!(
            "ok t={:.0}ms v={} cur={},{} {state}",
            v.millis, v.vram_version, v.cursor.0, v.cursor.1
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
            let speed = Speed::parse(s).ok_or_else(|| bad(format!("unknown speed {s:?}")))?;
            self.session.set_speed(speed);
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
        spec.validate().map_err(bad)?;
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
                let a =
                    r.pc.as_deref()
                        .and_then(encode::parse_addr)
                        .ok_or_else(|| bad("until:\"pc\" needs a pc address"))?;
                stops = stops.with(Stop::Pc(a as u16));
            }
            Some(other) => return Err(bad(format!("unknown until {other:?}"))),
            None => {}
        }
        // An armed watchpoint stops the run. Nothing in the workspace put
        // `Stop::Watchpoint` in a `StopSet`, so `trs80_debug op:"watch"` armed the
        // ranges, the README advertised watchpoints, and the machine ran straight past
        // every one of them. Inferring it from the ranges rather than adding an `until`
        // value keeps the caller from having to say the same thing twice.
        if !self.session.with(|ctx| ctx.machine.hw.watch.is_empty()) {
            stops = stops.with(Stop::Watchpoint);
        }

        // A run with no explicit budget still gets one: nothing may wedge the thread.
        let ms = r.ms.or(r.timeout_ms).unwrap_or(10_000.0);
        let mut req = RunRequest::until(stops, Machine::ms_to_cycles(ms));
        if r.watch {
            req.pace = Pace::AsConfigured;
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
            StopReason::Deadline if r.ms.is_some() || start.is_some() => String::new(),
            StopReason::Deadline => "timeout".into(),
            StopReason::Condition(_) => "matched".into(),
            StopReason::Breakpoint(a) => format!("breakpoint={a:04X}"),
            StopReason::Watchpoint(w) => format!("watch={:04X}", w.addr),
            StopReason::Halted => "halted".into(),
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
            parse_reg(&r.a, "a")?,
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
        let state: Arc<Mutex<(Option<Cpu>, Option<Cpu>)>> = Arc::new(Mutex::new((None, None)));
        let setup = Arc::clone(&state);
        let finish = Arc::clone(&state);

        let stops = StopSet::new().with(Stop::Pc(CALL_RETURN));
        let ms = r.timeout_ms.or(r.ms).unwrap_or(10_000.0);
        let mut req = RunRequest::until(stops, Machine::ms_to_cycles(ms));
        if r.watch {
            req.pace = Pace::AsConfigured;
        }

        let outcome = self.session.run_around(
            move |ctx| {
                let m = &mut ctx.machine;
                setup.lock().unwrap().0 = Some(m.cpu.clone());
                if let Some(v) = sp {
                    m.cpu.sp = v;
                }
                // Push the sentinel the routine's own RET will return to.
                let sp = m.cpu.sp.wrapping_sub(2);
                m.write_bytes(sp, &CALL_RETURN.to_le_bytes());
                m.cpu.sp = sp;
                if let Some(v) = a {
                    m.cpu.a = v as u8;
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
                st.1 = Some(m.cpu.clone());
                // Cloned, not taken: the entry state is also what the stack-balance
                // check compares against once the run is back on the calling thread.
                if let Some(saved) = st.0.clone() {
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
            (st.0.clone(), st.1.clone())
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
        };
        text.push('\n');
        text.push_str(&format!(
            "AF={:02X}{:02X} BC={:02X}{:02X} DE={:02X}{:02X} HL={:02X}{:02X} \
             IX={:04X} IY={:04X} SP={:04X}",
            cpu.a, cpu.f, cpu.b, cpu.c, cpu.d, cpu.e, cpu.h, cpu.l, cpu.ix, cpu.iy, cpu.sp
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
                    .map(|n| Key::from_name(n).ok_or_else(|| bad(format!("unknown key {n:?}"))))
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

        let timeout = Machine::ms_to_cycles(r.timeout_ms.unwrap_or(10_000.0));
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

        // ...then wait for the machine to react, if asked.
        match r.settle.as_deref().unwrap_or("idle") {
            "none" => {}
            // The literal reading: stop the moment the text is anywhere on screen.
            // Rarely what you want after typing, because the text you are waiting for
            // is usually already up there from last time.
            "text" => {
                let needle = r
                    .until_text
                    .clone()
                    .ok_or_else(|| bad("settle:\"text\" needs until_text"))?;
                self.session.run(RunRequest::until(
                    StopSet::new().with(Stop::ScreenContains {
                        rect: CellRect::FULL,
                        needle,
                    }),
                    timeout,
                ))?;
            }
            // The default: wait until the machine is back at its input loop, and if
            // `until_text` was given, until the text is showing *as well*.
            //
            // The two conditions have to be ANDed, not raced. `RUN` with
            // until_text "READY" is the motivating case: BASIC's sign-on READY is
            // still on screen from the boot, so an OR would match instantly and
            // report a program that had barely started.
            "idle" => {
                self.settle_idle(r.until_text.as_deref(), timeout)?;
            }
            other => {
                return Err(bad(format!(
                    "unknown settle {other:?}; use \"none\", \"idle\" or \"text\""
                )))
            }
        }

        let body = self.echo(r.echo.as_deref().unwrap_or("tail"))?;
        Ok(Response {
            data: None,
            header: self.header(""),
            body,
        })
    }

    /// Run until the machine is idle, and — if a needle was given — until that text
    /// is on screen too. Retries because "idle" can be reached more than once: BASIC
    /// pauses at the input loop between the lines of a multi-statement command.
    fn settle_idle(&mut self, needle: Option<&str>, timeout: u64) -> Result<(), ToolError> {
        let idle = StopSet::new().with(Stop::Idle {
            quiet_cycles: CYCLES_PER_FRAME * 6,
        });
        let mut budget = timeout;
        loop {
            let out = self.session.run(RunRequest::until(idle.clone(), budget))?;
            let Some(text) = needle else { return Ok(()) };
            let found = self.session.with({
                let text = text.to_string();
                move |ctx| {
                    ctx.machine
                        .text(CellRect::FULL, TextEncoding::Ascii, false)
                        .contains(&text)
                }
            });
            if found {
                return Ok(());
            }
            budget = budget.saturating_sub(out.cycles_run.max(1));
            if budget == 0 {
                return Ok(());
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
                self.screen(ScreenReq {
                    since,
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
            other => Err(bad(format!(
                "unknown echo {other:?}; use \"none\", \"tail\", \"delta\" or \"full\""
            ))),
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
        spec.validate().map_err(bad)?;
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
            other => return Err(bad(format!("unknown mode {other:?}"))),
        };

        Ok(Response {
            data: None,
            header: self.header(&note),
            body,
        })
    }

    // ---- trs80_mem ----------------------------------------------------------

    fn mem(&mut self, r: MemReq) -> Result<Response, ToolError> {
        let addr = encode::parse_addr(&r.addr)
            .ok_or_else(|| bad(format!("cannot parse address {:?}", r.addr)))?
            as u16;

        if let Some(hex) = &r.data {
            let bytes = encode::parse_hex(hex)
                .ok_or_else(|| bad("data must be an even number of hex digits"))?;
            let n = bytes.len();
            self.session
                .with(move |ctx| ctx.machine.write_bytes(addr, &bytes));
            return Ok(Response {
                data: None,
                header: self.header(&format!("wrote={n}")),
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
                let d = data.clone();
                encode::disassemble(
                    addr,
                    len,
                    move |a| d.get(a.wrapping_sub(addr) as usize).copied().unwrap_or(0),
                    Some(&self.symbols),
                )
            }
            other => return Err(bad(format!("unknown format {other:?}"))),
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
        const KEYS: [&str; 10] = [
            "all", "cpu", "basic", "screen", "kbd", "config", "audio", "tape", "disk", "events",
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
            let s = self.session.with(|ctx| {
                let c = &ctx.machine.cpu;
                format!(
                    "PC={:04X} SP={:04X} AF={:04X} BC={:04X} DE={:04X} HL={:04X} \
                     IX={:04X} IY={:04X} I={:02X} R={:02X} IM={} IFF1={} halted={}",
                    c.pc,
                    c.sp,
                    c.af(),
                    c.bc(),
                    c.de(),
                    c.hl(),
                    c.ix,
                    c.iy,
                    c.i,
                    c.r,
                    c.im,
                    c.iff1 as u8,
                    c.halted as u8
                )
            });
            out.push_str(&s);
            let pc = self.session.with(|ctx| ctx.machine.cpu.pc);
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
                    m.read_u16(0x40A4),
                    m.read_u16(0x40F9),
                    m.read_u16(0x40FB),
                    m.read_u16(0x40FD),
                    m.read_u16(0x40D6),
                    m.read_u16(0x40B1),
                    m.read_u16(0x40A7)
                )
            });
            out.push_str(&s);
            out.push('\n');
        }
        if want("screen") {
            let v = self.session.view();
            out.push_str(&format!(
                "version={} cursor={},{} width={}\n",
                v.vram_version,
                v.cursor.0,
                v.cursor.1,
                if v.wide { 32 } else { 64 }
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
            let v = self.session.view();
            let c = &v.config;
            out.push_str(&format!(
                "ram={} ei={} lowercase={} speed={}",
                c.ram.label(),
                if c.has_ei() { "yes" } else { "no" },
                c.lowercase_mod,
                v.speed.label()
            ));
            // Only worth a column on a machine that has a second generator fitted.
            if self.chargen.has_alt() {
                out.push_str(if v.alt_charset {
                    " charset=b"
                } else {
                    " charset=a"
                });
            }
            out.push('\n');
        }
        if want("audio") {
            out.push_str(&self.audio_summary(r.ms.unwrap_or(4000.0)));
        }
        // Everything the core reports about itself that is not a register or a pixel:
        // printer output, drive selects, width and character-generator switches, and
        // writes to ports nothing answers. The core has always pushed these into a
        // bounded queue; until now nothing ever read it, so they were produced,
        // discarded, and invisible.
        if want("events") {
            let events = self.session.take_events();
            if events.is_empty() {
                out.push_str("events none\n");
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
                    out.push_str(&format!("event {e:?}\n"));
                }
            }
        }

        if want("disk") {
            // Through the mailbox rather than off the published view: a machine idling
            // at a prompt may not run a slice for milliseconds, and a caller that has
            // just put a disk in should not be told the drive is empty.
            let d = self.session.with(|ctx| trs80_host::disk_view(ctx));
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
                        None => out.push_str(&format!("drive{i} empty\n")),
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
            let v = self.session.view();
            let c = &v.cassette;
            for (i, deck) in c.decks.iter().enumerate() {
                match deck {
                    Some((name, pos)) => out.push_str(&format!(
                        "deck{} {} at {:.1}s{}\n",
                        i,
                        name,
                        pos,
                        if c.recording == Some(i) { " REC" } else { "" }
                    )),
                    None => out.push_str(&format!("deck{i} empty\n")),
                }
            }
            out.push_str(&format!(
                "motor={} unit={}{}\n",
                if c.motor { "on" } else { "off" },
                c.unit + 1,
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
            .with(|ctx| trs80_basic::Tokens::from_rom(&ctx.machine.roms().system))
            .unwrap_or_else(trs80_basic::Tokens::level2);
        let program = trs80_basic::tokenize(src, &tokens).map_err(|e| {
            bad(e
                .iter()
                .take(4)
                .map(|d| d.to_string())
                .collect::<Vec<_>>()
                .join("; "))
        })?;

        self.key(KeyReq {
            text: Some("NEW\n".into()),
            settle: Some("idle".into()),
            echo: Some("none".into()),
            ..Default::default()
        })?;

        let (txttab, memsiz) = self
            .session
            .with(|ctx| (ctx.machine.read_u16(0x40A4), ctx.machine.read_u16(0x40B1)));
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
            for addr in [0x40F9u16, 0x40FB, 0x40FD] {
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
        let addr = r
            .addr
            .as_deref()
            .and_then(encode::parse_addr)
            .map(|a| a as u16);
        let end = r
            .end
            .as_deref()
            .and_then(encode::parse_addr)
            .map(|a| a as u16);

        let text = match r.op.as_str() {
            "break" => {
                let a = addr.ok_or_else(|| bad("break needs an address"))?;
                self.session.with(move |ctx| ctx.machine.breakpoints.add(a));
                format!("breakpoint at {a:04X}")
            }
            "unbreak" => {
                let a = addr.ok_or_else(|| bad("unbreak needs an address"))?;
                self.session
                    .with(move |ctx| ctx.machine.breakpoints.remove(a));
                format!("removed breakpoint at {a:04X}")
            }
            "breaks" => self.session.with(|ctx| {
                let list = ctx.machine.breakpoints.list();
                if list.is_empty() {
                    "no breakpoints".into()
                } else {
                    list.iter()
                        .map(|a| format!("{a:04X}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                }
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
                // Step one instruction, but if it is a CALL, run to the return
                // address instead of descending into the subroutine.
                let target = self.session.with(|ctx| {
                    let pc = ctx.machine.cpu.pc;
                    let insn = trs80_core::disasm::disassemble(pc, |a| ctx.machine.peek(a));
                    if insn.text.starts_with("CALL") || insn.text.starts_with("RST") {
                        Some(pc.wrapping_add(insn.len as u16))
                    } else {
                        ctx.machine.step();
                        None
                    }
                });
                match target {
                    Some(t) => {
                        self.session.run(RunRequest::until(
                            StopSet::new().with(Stop::Pc(t)),
                            Machine::ms_to_cycles(5_000.0),
                        ))?;
                        format!("stepped over to {t:04X}")
                    }
                    None => "stepped".into(),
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
            "unwatch" => {
                self.session.with(|ctx| ctx.machine.hw.watch.clear());
                "watchpoints cleared".into()
            }
            other => return Err(bad(format!("unknown debug op {other:?}"))),
        };

        Ok(Response {
            data: None,
            header: self.header(""),
            body: Body::Text(text),
        })
    }

    // ---- trs80_file ---------------------------------------------------------

    fn file(&mut self, mut r: FileReq) -> Result<Response, ToolError> {
        // Every filesystem sink below reads `r.path`, and the request came from a model.
        // Resolving here rather than at each sink is deliberate: there are eleven of
        // them, and a new one added later is confined without anyone remembering to.
        if let Some(p) = r.path.take() {
            let resolved = self.root.resolve(&p).map_err(|e| {
                bad(format!(
                    "{}: {e} — name a path inside {}",
                    p.display(),
                    self.root.path().display()
                ))
            })?;
            r.path = Some(resolved);
        }
        let kind = r.kind.as_deref().unwrap_or("checkpoint");
        let name = r.name.clone().unwrap_or_else(|| "default".into());
        // Values an in-process caller wants, filled in by the arms that have any.
        let mut data: Option<serde_json::Value> = None;

        let text = match (r.op.as_str(), kind) {
            ("save", "checkpoint") => {
                let n = name.clone();
                self.session.with(move |ctx| {
                    let snap = ctx.machine.snapshot();
                    ctx.checkpoints.insert(n, snap);
                });
                format!("checkpoint {name:?} saved")
            }
            ("load", "checkpoint") => {
                let n = name.clone();
                let ok = self
                    .session
                    .with(move |ctx| match ctx.checkpoints.get(&n).cloned() {
                        Some(s) => ctx.machine.restore(&s).is_ok(),
                        None => false,
                    });
                if !ok {
                    return Err(bad(format!("no checkpoint {name:?}")));
                }
                self.seen = None; // its screen version no longer matches ours
                format!("restored {name:?}")
            }
            ("list", _) => self.session.with(|ctx| {
                if ctx.checkpoints.is_empty() {
                    "no checkpoints".into()
                } else {
                    ctx.checkpoints
                        .keys()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" ")
                }
            }),
            ("drop", _) => {
                let n = name.clone();
                self.session.with(move |ctx| ctx.checkpoints.remove(&n));
                format!("dropped {name:?}")
            }
            ("save", "snapshot") => {
                let path = r
                    .path
                    .clone()
                    .ok_or_else(|| bad("save snapshot needs a path"))?;
                let bytes = self.session.with(|ctx| {
                    postcard::to_allocvec(&ctx.machine.snapshot()).map_err(|e| e.to_string())
                });
                std::fs::write(&path, bytes.map_err(bad)?)?;
                format!("wrote {}", path.display())
            }
            ("load", "snapshot") => {
                let path = r
                    .path
                    .clone()
                    .ok_or_else(|| bad("load snapshot needs a path"))?;
                let bytes = std::fs::read(&path)?;
                // Read the version before the body. It is the first field, so postcard
                // can hand it over without decoding the rest — and a file from a newer
                // build will not decode, so checking it afterwards (as `restore` does)
                // means the caller sees a codec error instead of the message written
                // for exactly this case.
                if let Ok((version, _)) = postcard::take_from_bytes::<u16>(&bytes) {
                    if version != trs80_core::machine::SNAPSHOT_VERSION {
                        return Err(bad(trs80_core::SnapshotError::Version(version).to_string()));
                    }
                }
                let snap: trs80_core::Snapshot =
                    postcard::from_bytes(&bytes).map_err(|e| bad(e.to_string()))?;
                self.session
                    .with(move |ctx| ctx.machine.restore(&snap))
                    .map_err(|e| bad(e.to_string()))?;
                self.seen = None;
                format!("restored {}", path.display())
            }
            ("load", "bas") => {
                let src = match (&r.source, &r.path) {
                    (Some(s), _) => s.clone(),
                    (None, Some(p)) => std::fs::read_to_string(p)?,
                    _ => return Err(bad("load bas needs source or path")),
                };
                if r.r#type {
                    // The old path, kept for a machine that is not at READY: type the
                    // program in through the keyboard. Correct, but it costs about
                    // 65 ms of emulated debounce per character.
                    let lines = src.lines().count();
                    for line in src.lines() {
                        self.key(KeyReq {
                            text: Some(format!("{line}\n")),
                            settle: Some("idle".into()),
                            echo: Some("none".into()),
                            ..Default::default()
                        })?;
                    }
                    format!("{lines} line(s) typed")
                } else {
                    self.inject_basic(&src)?
                }
            }
            ("save", "bas") => {
                let (tokens, image) = self.session.with(|ctx| {
                    let m = &ctx.machine;
                    let (start, end) = (m.read_u16(0x40A4), m.read_u16(0x40F9));
                    let image: Vec<u8> = (start..end).map(|a| m.peek(a)).collect();
                    (
                        trs80_basic::Tokens::from_rom(&m.roms().system)
                            .unwrap_or_else(trs80_basic::Tokens::level2),
                        image,
                    )
                });
                let program = trs80_basic::Program::from_image(&image)
                    .map_err(|e| bad(format!("no BASIC program in memory: {e}")))?;
                let text = trs80_basic::detokenize(&program, &tokens);
                match &r.path {
                    Some(p) => {
                        std::fs::write(p, &text)?;
                        format!("wrote {} line(s) to {}", program.lines.len(), p.display())
                    }
                    None => text,
                }
            }
            ("load", "asm") => {
                let src = match (&r.source, &r.path) {
                    (Some(s), _) => s.clone(),
                    (None, Some(p)) => std::fs::read_to_string(p)?,
                    _ => return Err(bad("load asm needs source or path")),
                };
                // A source file may INCLUDE its neighbours; a `source` string has no
                // directory to resolve against, so INCLUDE is only available when a
                // path was given. The crate never names a filesystem itself.
                let dir = r
                    .path
                    .as_ref()
                    .and_then(|p| p.parent())
                    .map(|p| p.to_path_buf());
                let opts = trs80_asm::Options {
                    origin: match &r.name {
                        Some(s) => encode::parse_addr(s)
                            .ok_or_else(|| bad(format!("origin {s:?}: hex needs a marker")))?
                            as u16,
                        None => trs80_asm::Options::default().origin,
                    },
                    include: dir.map(|d| -> trs80_asm::IncludeResolver {
                        Box::new(move |name: &str| std::fs::read_to_string(d.join(name)).ok())
                    }),
                };
                let asm = trs80_asm::assemble(&src, opts).map_err(|e| {
                    bad(e
                        .iter()
                        .take(8)
                        .map(|d| d.to_string())
                        .collect::<Vec<_>>()
                        .join("\n"))
                })?;
                let mut wrote = 0usize;
                for seg in &asm.image.segments {
                    let (org, bytes) = (seg.org, seg.bytes.clone());
                    wrote += bytes.len();
                    self.session
                        .with(move |ctx| ctx.machine.write_bytes(org, &bytes));
                }
                // Labels for the code just written, so `trs80_mem as:"disasm"` reads
                // the way the ROM around it already does. Replaces the previous set:
                // assembling again means the old code is gone.
                self.symbols.set(
                    asm.symbols
                        .iter()
                        .filter(|s| s.is_address)
                        .map(|s| (s.value as u16, s.name.clone())),
                );
                self.seen = None;
                let entry = asm
                    .image
                    .entry
                    .map(|e| format!(" entry={e:04X}"))
                    .unwrap_or_default();
                // The same facts, typed. The prose above stays: a person reading the
                // CLI wants it, and tooling.rs asserts on it.
                data = Some(serde_json::json!({
                    "entry": asm.image.entry,
                    "bytes": wrote,
                    "segments": asm.image.segments.len(),
                }));
                // The names, not just how many. A caller that has just assembled
                // something needs the addresses to call and to read.
                let mut names: Vec<&trs80_asm::Symbol> =
                    asm.symbols.iter().filter(|s| s.is_address).collect();
                names.sort_by_key(|s| s.value);
                let listed: Vec<String> = names
                    .iter()
                    .take(24)
                    .map(|s| format!("{}={:04X}", s.name, s.value as u16))
                    .collect();
                let more = names.len().saturating_sub(listed.len());
                format!(
                    "assembled {wrote} bytes into {} segment(s){entry}\n{}{}",
                    asm.image.segments.len(),
                    listed.join(" "),
                    if more > 0 {
                        format!(" ... and {more} more")
                    } else {
                        String::new()
                    }
                )
            }
            ("save", "asm") => {
                let addr = crate::encode::parse_addr(r.name.as_deref().unwrap_or("0x4000"))
                    .ok_or_else(|| bad("save asm needs the start address in `name`"))?
                    as u16;
                // Capped so one call cannot disassemble the whole address space into a
                // Vec of formatted strings while holding the machine lock.
                let len = r.len.unwrap_or(64).min(8192);
                // Collect the instruction boundaries first, so labels can be placed on
                // the lines that are actually branch targets.
                let insns = self.session.with(move |ctx| {
                    crate::encode::walk(addr, len, |a| ctx.machine.peek(a))
                        .into_iter()
                        .map(|(pc, insn)| (pc, insn.text, insn.target))
                        .collect::<Vec<_>>()
                });

                // Re-assemblable output: an ORG so it lands where it came from, and a
                // label on every branch target inside the range, with the branches
                // rewritten to name it. Without these the text disassembles fine and
                // assembles to something else entirely, since every relative jump
                // would be read as an absolute address.
                let starts: std::collections::BTreeSet<u16> =
                    insns.iter().map(|(a, _, _)| *a).collect();
                let labels: std::collections::BTreeMap<u16, String> = insns
                    .iter()
                    .filter_map(|(_, _, t)| *t)
                    .filter(|t| starts.contains(t))
                    .map(|t| {
                        let name = self
                            .symbols
                            .lookup(t)
                            .filter(|n| !n.contains(' '))
                            .map(|n| n.to_string())
                            .unwrap_or_else(|| format!("L{t:04X}"));
                        (t, name)
                    })
                    .collect();

                let mut text = format!("        ORG {addr:04X}h\n");
                for (pc, insn, target) in &insns {
                    if let Some(name) = labels.get(pc) {
                        text.push_str(&format!("{name}:\n"));
                    }
                    let line = match target.and_then(|t| labels.get(&t)) {
                        // The operand is the last thing on the line in every branch
                        // form the disassembler emits, so replacing the trailing
                        // address is unambiguous.
                        Some(name) => match insn.rfind([' ', ',']) {
                            Some(i) => format!("{}{name}", &insn[..=i]),
                            None => insn.clone(),
                        },
                        None => insn.clone(),
                    };
                    text.push_str(&format!("        {line}\n"));
                }
                match &r.path {
                    Some(p) => {
                        std::fs::write(p, &text)?;
                        format!("wrote {}", p.display())
                    }
                    None => text,
                }
            }
            ("load", "disk") => {
                let path = r
                    .path
                    .clone()
                    .ok_or_else(|| bad("load disk needs a path"))?;
                let drive = check_drive(r.drive)?;
                self.session
                    .with(move |ctx| {
                        let m = &mut ctx.machine;
                        ctx.disk.insert(m, drive, &path)
                    })
                    .map_err(|e| bad(e.to_string()))?;
                let view = self.session.with(|ctx| trs80_host::disk_view(ctx));
                match &view.drives[drive] {
                    Some(d) => format!(
                        "drive{drive} loaded {}{}",
                        d.label,
                        if d.write_protect {
                            " (write protected)"
                        } else {
                            ""
                        }
                    ),
                    None => "loaded".into(),
                }
            }
            ("save", "disk") => {
                let path = r
                    .path
                    .clone()
                    .ok_or_else(|| bad("save disk needs a path"))?;
                let drive = check_drive(r.drive)?;
                // Unlike reading, where the container is always sniffed, writing goes by
                // the extension — here the name is the instruction.
                let format = disk_format_of(&path)?;
                let shown = path.display().to_string();
                self.session
                    .with(move |ctx| ctx.disk.save_as(&ctx.machine, drive, &path, format))
                    .map_err(|e| bad(e.to_string()))?;
                format!("wrote {shown} as {}", format.name())
            }
            ("eject", "disk") => {
                let drive = check_drive(r.drive)?;
                let wrote = self
                    .session
                    .with(move |ctx| {
                        let m = &mut ctx.machine;
                        ctx.disk.eject(m, drive)
                    })
                    .map_err(|e| bad(e.to_string()))?;
                if wrote {
                    format!("drive{drive} ejected, changes written back")
                } else {
                    format!("drive{drive} ejected")
                }
            }
            ("load", "cas" | "wav" | "cpt" | "tape") => {
                let path = r
                    .path
                    .clone()
                    .ok_or_else(|| bad("load tape needs a path"))?;
                let deck = check_deck(r.deck)?;
                check_container(kind, &path)?;
                self.session
                    .with(move |ctx| {
                        let m = &mut ctx.machine;
                        ctx.tape.insert(m, deck, &path)
                    })
                    .map_err(|e| bad(e.to_string()))?;
                let v = self.session.view();
                match &v.cassette.decks[deck] {
                    Some((name, _)) => format!("deck{deck} loaded {name}"),
                    None => "loaded".into(),
                }
            }
            ("save", "cas" | "wav" | "cpt" | "tape") => {
                let path = r
                    .path
                    .clone()
                    .ok_or_else(|| bad("save tape needs a path"))?;
                check_container(kind, &path)?;
                let n = self
                    .session
                    .with(move |ctx| ctx.tape.save(&path))
                    .map_err(|e| bad(e.to_string()))?;
                format!("wrote {n} bytes")
            }
            // Not "drop": that already means deleting a checkpoint.
            ("eject", _) => {
                let deck = check_deck(r.deck)?;
                self.session.with(move |ctx| {
                    let m = &mut ctx.machine;
                    ctx.tape.eject(m, deck);
                });
                format!("deck{deck} ejected")
            }
            ("record", _) => {
                let deck = check_deck(r.deck)?;
                self.session.with(move |ctx| {
                    let now = ctx.machine.cycles();
                    ctx.tape.arm(deck, now);
                });
                format!("deck{deck} armed for recording")
            }
            (op, k) => return Err(bad(format!("cannot {op} a {k}"))),
        };

        Ok(Response {
            data,
            header: self.header(""),
            body: Body::Text(text),
        })
    }
}

/// One instance of every request type with every field populated, as JSON.
///
/// Exists so a front-end can check its own hand-written schema against the fields
/// serde actually accepts. Serialising a maximal value is the only way to enumerate
/// them without reflection, and it stays correct by construction: a field added to a
/// request struct appears here the moment it is added, whether or not anyone
/// remembered to document it.
///
/// The values are placeholders — this is about the key set, not about what runs.
pub fn maximal_requests() -> Vec<(&'static str, serde_json::Value)> {
    fn v<T: Serialize>(name: &'static str, req: T) -> (&'static str, serde_json::Value) {
        (name, serde_json::to_value(req).expect("request serialises"))
    }
    let s = || Some(String::from("0"));
    vec![
        v(
            "trs80_run",
            RunReq {
                reset: s(),
                ms: Some(0.0),
                until: s(),
                until_text: s(),
                region: Some(RegionSpec::default()),
                since: Some(0),
                pc: s(),
                start: s(),
                call: s(),
                a: s(),
                bc: s(),
                de: s(),
                hl: s(),
                ix: s(),
                iy: s(),
                sp: s(),
                timeout_ms: Some(0.0),
                speed: s(),
                pause: Some(false),
                watch: false,
                echo: s(),
            },
        ),
        v(
            "trs80_key",
            KeyReq {
                text: s(),
                keys: Some(vec![String::from("BREAK")]),
                hold_ms: Some(0.0),
                gap_ms: Some(0.0),
                settle: s(),
                until_text: s(),
                timeout_ms: Some(0.0),
                echo: s(),
            },
        ),
        v(
            "trs80_screen",
            ScreenReq {
                region: Some(RegionSpec::default()),
                mode: s(),
                since: Some(0),
                trim: false,
                style: Some(PixelStyle::default()),
                scale: Some(1),
                ascii: false,
            },
        ),
        v(
            "trs80_mem",
            MemReq {
                addr: String::from("0"),
                len: Some(0),
                data: s(),
                format: s(),
            },
        ),
        v(
            "trs80_state",
            StateReq {
                what: Some(vec![String::from("cpu")]),
                ms: Some(0.0),
            },
        ),
        v(
            "trs80_debug",
            DebugReq {
                op: String::from("breaks"),
                addr: s(),
                end: s(),
                count: Some(0),
                write: Some(false),
            },
        ),
        v(
            "trs80_file",
            FileReq {
                op: String::from("list"),
                kind: s(),
                name: s(),
                path: Some(PathBuf::from("x")),
                source: s(),
                deck: Some(0),
                len: Some(0),
                drive: Some(0),
                r#type: false,
            },
        ),
    ]
}

/// Which container to write a disk image in, from its extension.
///
/// Reading never does this — all three formats travel as `.dsk`, so the contents
/// decide. Writing is the other way round: the name is the instruction.
fn disk_format_of(path: &std::path::Path) -> Result<trs80_disk::Format, ToolError> {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("jv1") => Ok(trs80_disk::Format::Jv1),
        Some("jv3") => Ok(trs80_disk::Format::Jv3),
        Some("dmk") => Ok(trs80_disk::Format::Dmk),
        _ => Err(bad(format!(
            "{}: name it .jv1, .jv3 or .dmk so there is no doubt which container to write",
            path.display()
        ))),
    }
}
