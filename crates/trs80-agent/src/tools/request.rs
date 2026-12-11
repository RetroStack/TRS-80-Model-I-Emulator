//! The wire contract: what a caller may send, and what comes back.
//!
//! Pure serde. Nothing here mentions `Agent`, a `Session` or a machine — it is the
//! shape of the conversation, and it is separated from the dispatcher for that reason:
//! working out what a tool accepts should not mean walking past sixteen hundred lines
//! of how it is carried out.
//!
//! [`maximal_requests`] lives here too. It exists so `trs80-mcp` can check its
//! hand-written JSON schemas against these types, which makes it part of the contract
//! rather than part of the dispatcher.

use crate::encode::{self, PixelStyle};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use trs80_core::CellRect;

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
    /// `ToolError`, like the fifty-eight other refusals in this crate. It was the lone
    /// `Result<_, String>`, and both call sites papered over that with `.map_err(bad)?`
    /// — while `parse_reg` in this same file already returns a `ToolError`.
    pub fn validate(&self) -> Result<(), ToolError> {
        match self {
            RegionSpec::Named(n) if !Self::NAMES.contains(&n.to_ascii_lowercase().as_str()) => {
                Err(bad(format!(
                    "unknown region {n:?}; use one of {}, [col,row,w,h], or {{\"px\":[…]}}",
                    Self::NAMES.join(", ")
                )))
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
    /// Advance this many milliseconds of emulated time. With `timeout_ms` as well, on a
    /// run or a `call`, the tighter of the two applies.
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
    /// Ceiling in emulated milliseconds. Always applied, and `ms` never lifts it; defaults
    /// to 10 seconds.
    #[serde(default)]
    pub timeout_ms: Option<f64>,
    /// `"1x"` (authentic), `"max"`, or a multiple such as `"0.5x"`: see `Speed::ACCEPTS`.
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

impl KeyReq {
    /// A line typed as a person would, waiting for the machine to go idle after it and echoing
    /// nothing: how BASIC is typed in, which two paths each built by hand.
    pub(super) fn typing(text: String) -> KeyReq {
        KeyReq {
            text: Some(text),
            settle: Some("idle".into()),
            echo: Some("none".into()),
            ..Default::default()
        }
    }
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

pub(super) fn yes() -> bool {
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
    /// Search instead of reading: `"TEXT"` in quotes, `=7D00` for a 16-bit value, or hex
    /// bytes, from `addr` through `len` bytes, or through the whole space without `len`.
    #[serde(default)]
    pub find: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StateReq {
    /// How far back an `audio` summary should look, in emulated milliseconds.
    #[serde(default)]
    pub ms: Option<f64>,
    /// Any of `"cpu"`, `"basic"`, `"screen"`, `"kbd"`, `"config"`, `"audio"`,
    /// `"tape"`, `"disk"`, `"serial"`, `"events"`, or `"all"`.
    #[serde(default)]
    pub what: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DebugReq {
    /// `"break"`, `"unbreak"`, `"breaks"`, `"clear"`, `"step"`, `"over"`, `"trace"`,
    /// `"watch"`, `"unwatch"` (one range with `addr`, every range without). `"breaks"` lists the
    /// watches too.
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
    /// `"save"`, `"load"`, `"list"`, `"drop"`, `"eject"`, `"record"`, `"stop"`, or `"new"`
    /// for a blank disk.
    pub op: String,
    /// `"checkpoint"` (default) or `"snapshot"` for machine state; `"bas"` for a BASIC
    /// program, tokenised and written straight into memory; `"asm"` for Z80 source,
    /// assembled into memory at its `ORG`; `"cas"`, `"wav"` or `"cpt"` for a tape, with
    /// `"tape"` accepted as a synonym that picks the container from the path; `"disk"`
    /// for a floppy image, whose container is always read from its contents; `"media"` for
    /// the media library, listed with `list` and loaded by label with `load`.
    #[serde(default)]
    pub kind: Option<String>,
    /// A checkpoint name; for `save asm` the start address, and for `save cmd` the start
    /// of the memory to write; for `load asm` the origin to use when the source has no `ORG`;
    /// for `load media` the label `list media` gave.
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
    /// For `save asm`: how many bytes to disassemble. For `save cmd` with a start: how many
    /// to write.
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
    /// Overwrite a file that is already there. Off by default: `save disk` writes a
    /// whole image, and there is no copy of one this tool did not make.
    #[serde(default)]
    pub force: bool,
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

/// The header token that says a run hit its ceiling instead of its condition.
///
/// One spelling, written by `Agent::run` and read by [`Response::timed_out`]. They used
/// to be two string literals in two files, which is the shape a drift bug takes.
pub(crate) const TIMEOUT_NOTE: &str = "timeout";

/// The header's note for a run or a wait that another caller's run cut short.
pub(crate) const CANCELLED_NOTE: &str = "cancelled";

/// How a wait for the machine ended, for the reply's header.
pub(crate) enum Waited {
    /// What it waited for came: the text showed, or the machine went idle.
    Found,
    /// Its time ran out first.
    OutOfTime,
    /// Another caller started a run of its own, which ends this one.
    Cancelled,
}

impl Waited {
    pub(crate) fn of(reason: &trs80_core::StopReason) -> Waited {
        match reason {
            trs80_core::StopReason::Deadline => Waited::OutOfTime,
            trs80_core::StopReason::Cancelled => Waited::Cancelled,
            _ => Waited::Found,
        }
    }

    /// The header's note: nothing when the wait found what it was waiting for.
    pub(crate) fn note(&self) -> &'static str {
        match self {
            Waited::Found => "",
            Waited::OutOfTime => TIMEOUT_NOTE,
            Waited::Cancelled => CANCELLED_NOTE,
        }
    }
}

impl Response {
    /// Whether the run this answers hit its ceiling rather than its condition.
    ///
    /// Beside `entry()` and for the same reason: the fact is in the header, and an
    /// in-process caller that wants it should not be reduced to scraping prose. The CLI
    /// needs it to fail a command whose wait expired, which is the difference between a
    /// script noticing and a script carrying on with a half-loaded machine.
    ///
    /// Not carried in `data`: `trs80_run` publishes no MCP `outputSchema`, and filling
    /// `data` would make the server emit `structuredContent` for a tool that promises
    /// none — which `typed_values_come_back_as_structured_content` asserts it does not.
    pub fn timed_out(&self) -> bool {
        self.header.split_whitespace().any(|t| t == TIMEOUT_NOTE)
    }

    /// The entry point of whatever was just assembled, if there was one.
    ///
    /// One place that knows how the value is carried, so front-ends do not each invent
    /// their own way of getting at it. Two of them used to scrape the prose, with
    /// parsers that disagreed about what a missing value looked like.
    pub fn entry(&self) -> Option<u16> {
        self.data.as_ref()?.get("entry")?.as_u64().map(|v| v as u16)
    }

    /// The text after the header, as the CLI prints it and the MCP server sends it: without the
    /// newlines that end it, and `None` for no text or text that is only whitespace. HTTP sends
    /// the text as it came, which is the wire's own choice.
    pub fn text_body(&self) -> Option<&str> {
        match &self.body {
            Body::Text(t) if !t.trim().is_empty() => Some(t.trim_end_matches('\n')),
            _ => None,
        }
    }

    /// The body alone, for a person to read.
    ///
    /// The header line is for a model. Shown in a one-line status bar it was all anyone saw
    /// ("ok t=5610ms v=94 cur=14,1 idle"), hiding "loaded 412 bytes" and any warning behind it.
    pub fn body_text(&self) -> String {
        match &self.body {
            Body::Text(t) => t.trim().to_string(),
            Body::Image { mime, .. } => format!("[{mime} image]"),
            Body::Empty => String::new(),
        }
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

/// What a model is told when BASIC is asked for and the machine is not at a prompt.
const NOT_AT_PROMPT: &str = "the machine did not reach a BASIC prompt: NEW was typed and the \
     program area is still occupied. Injecting here would overwrite whatever is running. Stop \
     the program first, or pass type:true to type the source in instead.";

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    #[error("{0}")]
    Bad(String),
    /// BASIC asked for while the machine is not at a prompt. The words are a model's, which
    /// can pass `type:true`; [`ToolError::for_people`] has a person's.
    #[error("{}", NOT_AT_PROMPT)]
    NotAtPrompt,
    /// No checkpoint by that name.
    #[error("no checkpoint {0:?}")]
    NoCheckpoint(String),
    /// A checkpoint the machine will not take back, and why.
    #[error("checkpoint {name:?}: {why}")]
    CheckpointRefused { name: String, why: String },
    // `transparent`, as `HostError` explains: `"{0}"` would also leave `source()` pointing at
    // the error it just printed.
    #[error(transparent)]
    Host(#[from] trs80_host::HostError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl ToolError {
    /// The refusal as a person reads it, in the window or on a phone. What a model is told to
    /// pass (`type:true`) or calls a checkpoint means nothing there, and both were shown
    /// verbatim. Everything else reads the same to both.
    pub fn for_people(&self) -> String {
        match self {
            ToolError::NotAtPrompt => "the machine is not at a BASIC prompt, and loading would \
                 overwrite what is running: stop the program first, with BREAK, or reset the \
                 machine"
                .to_string(),
            ToolError::NoCheckpoint(name) => format!("no saved state named {name:?}"),
            ToolError::CheckpointRefused { name, why } => format!("saved state {name:?}: {why}"),
            other => other.to_string(),
        }
    }
}

/// Read a file, naming it and the attempt if that fails.
///
/// `ToolError::Io` renders the `io::Error` alone, so a model was handed
/// `No such file or directory (os error 2)` with no path and no operation — while the
/// CLI beside it says `reading "nope.jv1"` and the root check says which root refused.
/// Same tool, wildly uneven answers.
///
/// Programs, sources and saved states, all of them far smaller than
/// [`TEXT_MOST`](trs80_host::files::TEXT_MOST): a larger file is refused from its size before
/// any of it is read, where this once read whatever it was pointed at.
pub(super) fn read_file(p: &std::path::Path) -> Result<Vec<u8>, ToolError> {
    trs80_host::files::read_at_most(p, trs80_host::files::TEXT_MOST)
        .map_err(|e| bad(format!("reading {}: {e}", p.display())))
}

pub(super) fn read_text(p: &std::path::Path) -> Result<String, ToolError> {
    String::from_utf8(read_file(p)?).map_err(|_| {
        bad(format!(
            "reading {}: stream did not contain valid UTF-8",
            p.display()
        ))
    })
}

/// Write a file whole, and say whether one was there to replace.
///
/// Through [`trs80_host::files::replace`], never in place: a write cut short leaves the old
/// file as it was, and a new file renamed over the old one does not write through a hard link
/// to whatever file outside the root shares its inode, as `fs::write` did.
pub(super) fn write_file(p: &std::path::Path, bytes: &[u8]) -> Result<bool, ToolError> {
    let existed = p.exists();
    trs80_host::files::replace(p, bytes)
        .map_err(|e| bad(format!("writing {}: {e}", p.display())))?;
    Ok(existed)
}

/// What a save's reply opens with: whether it made a file or replaced one. A save over an
/// existing file is allowed, so the reply is where a caller learns that one was there.
pub(super) fn wrote(replaced: bool) -> &'static str {
    if replaced {
        "replaced"
    } else {
        "wrote"
    }
}

/// What `until` takes, as a refusal lists it and the MCP schema offers it.
pub const UNTIL: [&str; 5] = ["change", "idle", "halt", "input", "pc"];
/// What `settle` takes.
pub const SETTLE: [&str; 3] = ["none", "idle", "text"];
/// What `echo` takes.
pub const ECHO: [&str; 4] = ["none", "tail", "delta", "full"];
/// The screen's modes.
pub const MODES: [&str; 4] = ["text", "blocks", "pixels", "raw"];
/// How memory can be shown. `base64` and `dis` are taken too, as other spellings.
pub const MEM_FORMATS: [&str; 6] = ["hex", "rle", "b64", "u16", "text", "disasm"];
/// What the debugger does.
pub const DEBUG_OPS: [&str; 9] = [
    "break", "unbreak", "breaks", "clear", "step", "over", "trace", "watch", "unwatch",
];

/// The one way a refusal of an unknown word lists the words taken, as the CLI's `pick` does.
/// Each list was typed out at its refusal, with its own quoting, and the screen's left out a
/// mode it accepts.
pub(super) fn unknown(field: &str, got: &str, choices: &[&str]) -> ToolError {
    bad(format!(
        "unknown {field} {got:?}; use one of {}",
        choices.join(", ")
    ))
}

pub(super) fn bad(msg: impl Into<String>) -> ToolError {
    ToolError::Bad(msg.into())
}

/// An address-style register value, as `call` and `start` take them.
///
/// Hex needs a marker. Responses print addresses bare (`entry=7D00`), so feeding one
/// straight back is the obvious mistake to make; [`encode::addr`] says what the accepted
/// forms are rather than just refusing.
pub(super) fn parse_reg(v: &Option<String>, what: &str) -> Result<Option<u16>, ToolError> {
    v.as_deref().map(|s| encode::addr(what, s)).transpose()
}

/// An 8-bit register value. It was read as sixteen bits and cut down, so `a:0x1FF` set
/// A to FF and said nothing.
pub(super) fn parse_reg8(v: &Option<String>, what: &str) -> Result<Option<u8>, ToolError> {
    let Some(n) = parse_reg(v, what)? else {
        return Ok(None);
    };
    let s = v.as_deref().unwrap_or_default();
    u8::try_from(n).map(Some).map_err(|_| {
        bad(format!(
            "{what} {s:?} is beyond 0xFF, the most eight bits hold"
        ))
    })
}

/// The container is decided by the path, so a `kind` that names a different one is a
/// mistake worth reporting rather than ignoring.
///
/// `insert` and `save` both derive the format from the extension, which meant `kind`
/// was accepted and then discarded: `{"kind":"wav","path":"x.cas"}` loaded a CAS file
/// and said nothing. `"tape"` is the spelling that means "whatever the path says".
pub(super) fn check_container(kind: &str, path: &std::path::Path) -> Result<(), ToolError> {
    if kind == "tape" {
        return Ok(());
    }
    let actual = trs80_host::tape_format_of(path);
    let Some(named) = trs80_host::TapeFormat::from_extension(kind) else {
        return Ok(());
    };
    if named != actual {
        return Err(bad(format!(
            "kind {kind:?} does not match {}, which is {}; \
             use kind \"tape\" to take the container from the path",
            path.display(),
            actual.name()
        )));
    }
    Ok(())
}

/// A machine has two cassette decks, so `deck` is 0 or 1.
///
/// This used to be `.min(1)`, which quietly turned every out-of-range deck into deck 1
/// — so `{"deck": 2}` ejected a tape the caller had not named.
pub(super) fn check_drive(drive: Option<usize>) -> Result<usize, ToolError> {
    match drive.unwrap_or(0) {
        d if d < 4 => Ok(d),
        other => Err(bad(format!(
            "drive {other} does not exist; the cable carries four, 0 to 3"
        ))),
    }
}

/// The path a file request names, or a message saying which request wanted one.
///
/// Six arms of the file dispatcher opened with the same four lines and the same
/// `"{what} needs a path"` wording; this is those, once, beside the other request-field
/// validators.
/// A load's source: `source` when given, else the file at `path`, and a load given neither says
/// so. `load bas` and `load asm` each wrote the match.
pub(super) fn source_or_path(r: &FileReq, what: &str) -> Result<String, ToolError> {
    match (&r.source, &r.path) {
        (Some(s), _) => Ok(s.clone()),
        (None, Some(p)) => read_text(p),
        _ => Err(bad(format!("{what} needs source or path"))),
    }
}

/// ` entry=7D00` after a load's message, or nothing when there is no entry point.
pub(super) fn entry_note(entry: Option<u16>) -> String {
    entry.map(|e| format!(" entry={e:04X}")).unwrap_or_default()
}

pub(super) fn need_path(r: &FileReq, what: &str) -> Result<std::path::PathBuf, ToolError> {
    r.path
        .clone()
        .ok_or_else(|| bad(format!("{what} needs a path")))
}

pub(super) fn check_deck(deck: Option<usize>) -> Result<usize, ToolError> {
    match deck.unwrap_or(0) {
        d @ (0 | 1) => Ok(d),
        other => Err(bad(format!(
            "deck {other} does not exist; there are two, 0 and 1"
        ))),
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
                find: s(),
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
                force: false,
            },
        ),
    ]
}

/// Which container to write a disk image in, from its extension.
///
/// Reading never does this — all three formats travel as `.dsk`, so the contents
/// decide. Writing is the other way round: the name is the instruction.
pub(super) fn disk_format_of(path: &std::path::Path) -> Result<trs80_disk::Format, ToolError> {
    path.extension()
        .and_then(|e| e.to_str())
        .and_then(trs80_disk::Format::from_extension)
        .ok_or_else(|| {
            bad(format!(
                "{}: name it .jv1, .jv3 or .dmk so there is no doubt which container to write",
                path.display()
            ))
        })
}

#[cfg(test)]
mod text_tests {
    use super::*;

    fn said(body: Body) -> Response {
        Response {
            header: "ok".into(),
            body,
            data: None,
        }
    }

    /// A load's source comes from `source` or else from `path`, and a load given neither says
    /// so: `load bas` and `load asm` each wrote the match. An entry point is noted one way.
    #[test]
    fn a_load_reads_its_source_or_its_path_and_notes_its_entry() {
        let given = FileReq {
            source: Some("10 END".into()),
            ..Default::default()
        };
        assert_eq!(source_or_path(&given, "load bas").unwrap(), "10 END");
        let neither = FileReq::default();
        let e = source_or_path(&neither, "load asm").unwrap_err();
        assert!(
            e.to_string().contains("load asm needs source or path"),
            "{e}"
        );
        assert_eq!(entry_note(Some(0x7D00)), " entry=7D00");
        assert_eq!(entry_note(None), "");
        let typed = KeyReq::typing("RUN\n".into());
        assert_eq!(typed.settle.as_deref(), Some("idle"));
        assert_eq!(typed.echo.as_deref(), Some("none"));
    }

    /// The text after the header, as the CLI prints it and the MCP server sends it: without the
    /// newlines that end it, and nothing for text that is only whitespace. Each wrote the rule.
    #[test]
    fn a_reply_s_text_is_trimmed_and_blank_text_is_none() {
        assert_eq!(said(Body::Text("A=1\n\n".into())).text_body(), Some("A=1"));
        assert_eq!(said(Body::Text("  \n".into())).text_body(), None);
        assert_eq!(said(Body::Empty).text_body(), None);
    }
}
