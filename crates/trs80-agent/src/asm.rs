//! Assemble a buffer, say where the bytes would land, and put them there.
//!
//! # Why this is here and not in `trs80-host`
//!
//! Because the work already is. `tools::file`'s `("load", "asm")` arm assembles with an
//! origin override, resolves `INCLUDE`, writes the segments into the machine and registers
//! the symbols — everything except reporting any of it usefully. A second implementation in
//! `trs80-host` would be exactly the duplication the two mobile crates cite as their reason
//! for depending on this one: *"there is one implementation of each format rather than two"*.
//!
//! Every front end already depends on `trs80-agent`, and this crate already depends on both
//! `trs80-asm` and `trs80-host`, so nothing new is pulled in anywhere. Putting the assembler
//! into `trs80-host` instead would have made it dead weight in `trs80-mcp` and `trs80-http`,
//! neither of which assembles anything.
//!
//! # The one thing this does that the tool arm could not
//!
//! [`build`] **never fails.** A failed assembly is not an error condition in an editor, it is
//! the normal state of a file somebody is halfway through typing. The tool arm flattens the
//! diagnostics with `.take(8)` and `join("\n")` into a single string, which is fine for a
//! sentence in a terminal and useless for a list you click to jump to a line — nine errors
//! become eight, then one.

use serde::{Deserialize, Serialize};
use std::vec::Vec;
use trs80_core::{region, Region, Stopped};
use trs80_host::Session;

/// How many problems a report will carry.
///
/// One missing `ENDM`-shaped mistake in a 2,600-line source can put an error on every line
/// after it. Nobody reads the two thousandth, and a phone should not be handed a
/// multi-megabyte JSON string to render it — so the count past this is reported instead.
pub const MAX_PROBLEMS: usize = 200;

/// How many symbols a report will carry, for the same reason.
pub const MAX_SYMBOLS: usize = 400;

/// A starting template, for an editor opening an empty buffer.
pub const TEMPLATE: &str = "\tORG\t7D00h\n\nSTART:\tRET\n\n\tEND\tSTART\n";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

/// One thing wrong, with somewhere to put the caret.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Problem {
    /// 1-based, so it can be shown as-is.
    pub line: u32,
    /// 0-based byte offset into `source`. `None` where the assembler could not place it —
    /// see `trs80_asm::Diagnostic::col`, which explains why that is a real answer and not a
    /// gap to be filled with a zero.
    pub col: Option<u32>,
    /// Bytes to underline from `col`. `0` means the rest of the line.
    pub len: u32,
    pub severity: Severity,
    pub message: String,
    /// The offending line, as the assembler echoed it back.
    pub source: String,
}

/// Where one segment of assembled bytes would go, and whether it would get there.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Placement {
    pub org: u16,
    /// The last byte's address. Equal to `org + bytes - 1` unless the segment wraps.
    pub end: u16,
    pub bytes: u32,
    /// Whether every one of these bytes would end up in RAM.
    ///
    /// A stricter question than [`Region::writable`], and deliberately so. Video RAM is
    /// writable — bytes put there stay there — but a program is not what it is for, and
    /// `ORG 3C00h` is a mistake somebody makes by typing one digit wrong. `writable` is a
    /// statement about the hardware; this is a statement about whether the program would run.
    pub lands: bool,
    /// Whether the segment runs past `FFFF` and begins again at `0000`.
    ///
    /// Worth its own flag because `Machine::write_bytes` adds with `wrapping_add`, so this
    /// does not fault — the tail silently reappears at the bottom of the address space and
    /// disappears into ROM.
    pub wraps: bool,
    /// The regions crossed, in address order. More than one means the segment straddles a
    /// boundary, which is how `ORG 3FF0h` with 32 bytes half-lands.
    pub regions: Vec<Region>,
    /// A sentence to show: the range, the size, and what is in the way if anything is.
    pub note: String,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SymRow {
    pub name: String,
    /// What it is worth: all of an `EQU` constant, which can be any 64-bit value; an address
    /// fits in 16 bits.
    pub value: i64,
    /// Whether this names an address rather than a constant, so a disassembler can label it.
    pub is_address: bool,
}

/// Which address a line of source assembled to, for the editor's gutter.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LineAddr {
    pub line: u32,
    pub pc: u16,
    pub len: u16,
}

/// The line-to-address map, with the two rules a source-level debugger needs.
///
/// [`Report::line_addr`] is the raw material and is not enough on its own. It is ascending by
/// *line* and has an entry only for lines that emitted bytes — so a click on a comment, a bare
/// label, an `ORG`, an `EQU` or an `END` finds nothing, and a lookup by address cannot binary
/// search it at all, because two `ORG`s make it non-monotonic in `pc`.
///
/// Both rules live here so that three front ends share them rather than each inventing one.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct LineMap {
    /// Ascending by line, as the assembler reports it.
    rows: Vec<LineAddr>,
    /// The same rows ordered by address: `(pc, end, line)`, `end` exclusive.
    ///
    /// A second ordering rather than a search over the first, for the reason above. On an
    /// overlap — a source that `ORG`s backwards over itself, which the assembler warns about
    /// rather than refusing — the **later** line wins, because that is the one whose bytes are
    /// actually in memory.
    /// Each line's first and last address, and the line.
    by_pc: Vec<(u16, u16, u32)>,
}

impl LineMap {
    pub fn of(report: &Report) -> LineMap {
        let rows = report.line_addr.clone();
        let mut by_pc: Vec<(u16, u16, u32)> = rows
            .iter()
            // `len` is documented as never zero, and is a `u16` holding a count that `DS` can
            // make 65,536 — which truncates to 0. Such a row covers no address it can name, so
            // it is dropped from the address lookup rather than silently claiming one byte.
            .filter(|r| r.len > 0)
            // The last address a line covers, not the one after it: that saturated at FFFF, so
            // the line that wrote FFFF did not own it.
            .map(|r| (r.pc, r.pc.saturating_add(r.len - 1), r.line))
            .collect();
        // Sorted by address, then by line, so that the last writer of an overlapping address is
        // the last match found.
        by_pc.sort_by_key(|&(pc, _, line)| (pc, line));
        LineMap { rows, by_pc }
    }

    /// Where a breakpoint asked for on `line` belongs: that line, or the first line after it
    /// that emitted anything. Answers the line it landed on as well as the address.
    ///
    /// This is the rule the whole type exists for. Half the lines in a source emit nothing, and
    /// a click on one of them has to do something better than nothing.
    pub fn addr_of_line(&self, line: u32) -> Option<(u32, u16)> {
        self.rows
            .iter()
            .find(|r| r.line >= line)
            .map(|r| (r.line, r.pc))
    }

    /// Which line an address is inside — the line whose bytes cover it.
    ///
    /// By range rather than by equality: one line can own thousands of addresses, because `DS`
    /// emits real fill bytes.
    pub fn line_at(&self, addr: u16) -> Option<u32> {
        self.by_pc
            .iter()
            .rfind(|&&(pc, last, _)| addr >= pc && addr <= last)
            .map(|&(_, _, line)| line)
    }

    /// Every line that can hold a breakpoint, with its address, for a gutter to mark.
    pub fn emitting(&self) -> impl Iterator<Item = (u32, u16)> + '_ {
        self.rows.iter().map(|r| (r.line, r.pc))
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }
}

/// What a map is worth at this moment.
///
/// The verdict, not the detection: each front end observes "has the buffer changed since the
/// build" in the one place it can, and they all agree here about what that means.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MapState {
    /// The build matches the buffer, and its bytes are in the machine.
    Live,
    /// The build matches the buffer, but was never loaded — so the addresses hold whatever was
    /// there before. This is the normal state of a breakpoint set while fixing errors, because
    /// Compile deliberately writes nothing.
    NotLoaded,
    /// The buffer has been edited since the build, so line numbers no longer line up.
    SourceChanged,
    /// There is no map: nothing has been built, or the build failed. An `INCLUDE` lands here —
    /// the editors cannot resolve one, so the build fails and there is nothing to map.
    None,
}

/// What a `MapState` should be shown as. Empty when there is nothing to say.
///
/// One wording for three front ends, and ASCII, because a desktop window draws it.
pub fn map_note(state: MapState) -> &'static str {
    match state {
        MapState::Live => "",
        MapState::NotLoaded => "compiled but not loaded — these addresses hold something else",
        MapState::SourceChanged => "edited since compiling — the line numbers no longer match",
        MapState::None => "no addresses: compile it first (a source with INCLUDE cannot be mapped)",
    }
}

/// The verdict from the two things a front end can see.
///
/// `edited` is "the buffer has changed since this build", which is not the same as the desktop's
/// existing `dirty` — that one means "differs from the file on disk".
pub fn map_state(map: &LineMap, edited: bool, loaded: bool) -> MapState {
    if map.is_empty() {
        MapState::None
    } else if edited {
        MapState::SourceChanged
    } else if !loaded {
        MapState::NotLoaded
    } else {
        MapState::Live
    }
}

/// Where the processor is, as far as the source in an editor can say.
///
/// One answer for the highlighted line, the button that scrolls to it, the scroll that follows a
/// stop and the sentence under them — so no two of them can disagree about whether there is a line
/// to show. They did: the scroll asked the raw map and the highlight the live one, so a stale map
/// scrolled to a line and then declined to mark it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Here {
    /// The machine is running. No one line is the current one, and a mark chasing the program
    /// counter sixty times a second says nothing.
    Running,
    /// Stopped on this line of the source.
    Line(u32),
    /// Stopped somewhere this source put nothing — inside a call into the ROM, most often.
    Outside(Region),
    /// Stopped, but this source was compiled and never loaded, so its addresses hold something
    /// else.
    NotLoaded,
    /// Stopped, but the source has been edited since it was built, so its line numbers may have
    /// moved.
    Edited,
    /// Stopped, and this source has no addresses at all: nothing built, a failed build, an
    /// `INCLUDE`, or a file opened rather than loaded from the editor.
    NoMap,
}

impl Here {
    /// The line to mark and to scroll to, when there is one.
    pub fn line(self) -> Option<u32> {
        match self {
            Here::Line(line) => Some(line),
            _ => None,
        }
    }

    /// Why the machine is stopped or where, and — when no line is marked — why not.
    ///
    /// `stopped` is the machine's own reason, when it stopped itself. Said in full rather than
    /// left to an absent highlight: with nothing marked, the reader cannot tell a program counter
    /// in the ROM from a source that was never loaded, and the two want different things done.
    /// ASCII, because a desktop window draws it.
    pub fn note(self, pc: u16, stopped: Option<&Stopped>) -> String {
        let head = match stopped {
            Some(stop) => stop.note(),
            None => format!("paused at {pc:04X}"),
        };
        let why = match self {
            Here::Running => return "running".to_owned(),
            Here::Line(line) => return format!("{head} (line {line})"),
            Here::Outside(region) => whereabouts(region),
            Here::NotLoaded => "compiled but not loaded, so there is no line to show — Load it",
            Here::Edited => "edited since it was built, so there is no line to show — Load it",
            Here::NoMap => {
                "nothing from this source is loaded, so there is no line to show — Load it"
            }
        };
        format!("{head} — {why}")
    }
}

/// Where an address is, as the end of a sentence about where the processor is.
///
/// Not [`Region::describe`]: that one is advice for somebody about to put bytes there.
fn whereabouts(region: Region) -> &'static str {
    match region {
        Region::Rom => "in the ROM, not in this source",
        Region::Ram => "in RAM, but not in this source",
        Region::Video => "in video RAM, not in this source",
        Region::Unmapped => "in unmapped memory, not in this source",
        Region::EiLatch => "in the Expansion Interface latches, not in this source",
        Region::Keyboard => "in the keyboard matrix, not in this source",
        Region::AboveRam => "past the top of RAM, not in this source",
    }
}

/// One stop of the machine, told apart from every other — what "scroll to the line once" is keyed
/// on.
///
/// The program counter alone is not enough. A breakpoint in a loop is hit again at the same
/// address, and a second Load puts the machine back on the entry it was already standing on; each
/// is a new stop the view should follow, and a key that has not changed hides both. The cycle count
/// tells the first apart, and it does not move while the machine is paused, so a view left alone is
/// not pulled back while somebody reads somewhere else. The load count tells the second apart.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rest {
    pub loads: u32,
    pub pc: u16,
    pub cycles: u64,
}

/// As one string, for code that only ever compares it.
impl std::fmt::Display for Rest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{:04X}:{}", self.loads, self.pc, self.cycles)
    }
}

/// Breakpoints the way an editor holds them: lines of source, armed at whatever addresses the last
/// build to reach the machine gave those lines.
///
/// Lines rather than addresses, which is the whole design. They survive a failed build, where there
/// are no addresses at all; they survive editing; and they are resolved again every time a build is
/// loaded — so re-assembling at a different origin moves the breakpoints with the code, instead of
/// leaving them pointing at whatever is there now.
///
/// Every editor keeps exactly this state and needs exactly these rules — which line a click lands
/// on, when a mark becomes a breakpoint in the machine, and which breakpoints are the editor's own
/// to take away — so they are kept once, here, beside the map they depend on.
#[derive(Clone, Debug, Default)]
pub struct SourceBreaks {
    /// The lines a breakpoint has been asked for, whether or not the machine holds one yet.
    lines: std::collections::BTreeSet<u32>,
    /// Each line that is armed, and the address it was armed at.
    ///
    /// Remembered rather than worked out again, for two reasons. `Breakpoints::clear` takes every
    /// breakpoint including any an agent set, so the editor takes back only its own, by address.
    /// And the map changes under an armed line — the buffer is edited, or rebuilt and not yet
    /// loaded — so the address a line resolves to *now* need not be the one it was armed at.
    armed: Vec<(u32, u16)>,
    /// Which line each address belongs to, from the last build.
    map: LineMap,
    /// Whether the buffer has changed since that build.
    ///
    /// Not "differs from the file on disk". A file opened and compiled is clean and mapped; one
    /// keystroke later it is still clean and no longer mapped.
    edited: bool,
    /// Whether that build's bytes reached the machine.
    loaded: bool,
    /// How many builds have been loaded, ever. Only ever compared, by [`Rest`].
    loads: u32,
}

impl SourceBreaks {
    /// A build happened. Its map replaces the last one whether or not it assembled — a failed build
    /// has no addresses, which is what [`MapState::None`] says — and nothing of it is loaded yet.
    ///
    /// A mark set on a line that emits nothing moves to the line it will actually stop on, now that
    /// there is a map to say which that is. Left where it was clicked, the dot would sit beside a
    /// comment while the machine stopped three lines further down.
    pub fn built(&mut self, report: &Report) {
        self.map = LineMap::of(report);
        self.edited = false;
        self.loaded = false;
        if !self.map.is_empty() {
            let map = &self.map;
            let land = |l: u32| map.addr_of_line(l).map_or(l, |(landed, _)| landed);
            self.lines = self.lines.iter().map(|&l| land(l)).collect();
            // The armed record moves with its mark. The address stays what it was — that is still
            // what the machine holds until this build is loaded — but it now belongs to the line
            // the mark is drawn on, so taking the mark away takes the breakpoint with it.
            for entry in &mut self.armed {
                entry.0 = land(entry.0);
            }
        }
    }

    /// That build is in the machine: arm every line at the address it was given.
    ///
    /// Only now. Before this, an address from the map holds whatever was there before, and a
    /// breakpoint armed on it would stop somewhere unrelated.
    pub fn loaded(&mut self, session: &Session) {
        self.loaded = true;
        self.loads = self.loads.wrapping_add(1);
        self.rearm(session);
    }

    /// The buffer changed, so the map's line numbers may no longer describe it.
    pub fn edited(&mut self) {
        self.edited = true;
    }

    /// A different document. Its line numbers mean nothing here, so the marks and the map go.
    ///
    /// The *armed addresses* are left alone, deliberately. They are real breakpoints in a real
    /// machine, and opening a file is not a reason to disarm something the machine is holding; the
    /// next build to be loaded takes them back.
    pub fn forget(&mut self) {
        self.lines.clear();
        self.map = LineMap::default();
        self.edited = false;
        self.loaded = false;
    }

    /// The machine was replaced by a new one, which holds none of the old one's breakpoints and
    /// none of the build. The marks and the map stay, as they are about the source; nothing is
    /// armed, and the next load arms them again.
    pub fn machine_replaced(&mut self) {
        self.armed.clear();
        self.loaded = false;
    }

    /// Ask for a breakpoint on a line, or take one away. Answers the line that changed.
    ///
    /// A click on a mark takes that mark away. Anywhere else, the line lands where
    /// [`LineMap::addr_of_line`] sends it — a comment, a bare label or an `ORG` lands on the next
    /// line that emits, because that is where the instruction is — and toggles the mark there, so
    /// a second click on the same blank line undoes the first.
    ///
    /// Taking a mark away disarms it at once, whatever the map is worth: the address it was armed
    /// at is remembered, so nothing has to be guessed. Setting one arms it at once only when the
    /// map is live; otherwise the mark stands and [`state`](Self::state) says why it is not doing
    /// anything yet.
    pub fn toggle(&mut self, line: u32, session: &Session) -> u32 {
        let landed = if self.lines.contains(&line) {
            line
        } else {
            self.map
                .addr_of_line(line)
                .map_or(line, |(landed, _)| landed)
        };
        if self.lines.remove(&landed) {
            self.disarm(landed, session);
        } else {
            self.lines.insert(landed);
            if self.state() == MapState::Live {
                self.rearm(session);
            }
        }
        landed
    }

    /// What the marks are worth at this moment.
    pub fn state(&self) -> MapState {
        map_state(&self.map, self.edited, self.loaded)
    }

    pub fn map(&self) -> &LineMap {
        &self.map
    }

    pub fn contains(&self, line: u32) -> bool {
        self.lines.contains(&line)
    }

    /// The marked lines the editor armed at `addr`, so a breakpoint listed by address can be
    /// taken away through the editor that owns it rather than from under it.
    pub fn lines_armed_at(&self, addr: u16) -> Vec<u32> {
        self.armed
            .iter()
            .filter(|&&(_, at)| at == addr)
            .map(|&(line, _)| line)
            .collect()
    }

    /// Every marked line, ascending.
    pub fn lines(&self) -> impl Iterator<Item = u32> + '_ {
        self.lines.iter().copied()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// The line the processor is about to execute, when this source is what is in the machine.
    ///
    /// Only when the map is live. With a stale one the line numbers no longer describe the buffer,
    /// and a confident highlight on the wrong line is worse than none.
    pub fn line_at(&self, pc: u16) -> Option<u32> {
        match self.state() {
            MapState::Live => self.map.line_at(pc),
            _ => None,
        }
    }

    /// Where the processor is, as far as this source can say. See [`Here`].
    pub fn here(&self, paused: bool, pc: u16, ram_top: u16) -> Here {
        if !paused {
            return Here::Running;
        }
        match self.state() {
            MapState::Live => match self.map.line_at(pc) {
                Some(line) => Here::Line(line),
                None => Here::Outside(region(pc, ram_top)),
            },
            MapState::NotLoaded => Here::NotLoaded,
            MapState::SourceChanged => Here::Edited,
            MapState::None => Here::NoMap,
        }
    }

    /// Which stop this is, for a view that follows each one once. `None` while running.
    pub fn rest(&self, paused: bool, pc: u16, cycles: u64) -> Option<Rest> {
        paused.then_some(Rest {
            loads: self.loads,
            pc,
            cycles,
        })
    }

    /// Put every line's breakpoint into the machine, and take this editor's old ones out.
    ///
    /// A line that resolves to the same address as last time stays armed rather than flickering
    /// off and on, which matters because the machine may be running.
    fn rearm(&mut self, session: &Session) {
        let old = std::mem::take(&mut self.armed);
        let wanted: Vec<(u32, u16)> = self
            .lines
            .iter()
            .filter_map(|&l| self.map.addr_of_line(l).map(|(_, at)| (l, at)))
            .collect();
        self.armed = wanted.clone();
        session.with(move |ctx| {
            for &(_, at) in &old {
                if !wanted.iter().any(|&(_, w)| w == at) {
                    ctx.machine.breakpoints.remove(at);
                }
            }
            for &(_, at) in &wanted {
                ctx.machine.breakpoints.add(at);
            }
        });
    }

    /// Take one line's breakpoints out of the machine — every address armed for it, unless another
    /// line still holds the same one.
    ///
    /// More than one only after two marks have landed on the same line, which a rebuild can do.
    fn disarm(&mut self, line: u32, session: &Session) {
        let gone: Vec<u16> = self
            .armed
            .iter()
            .filter(|&&(l, _)| l == line)
            .map(|&(_, at)| at)
            .collect();
        self.armed.retain(|&(l, _)| l != line);
        let free: Vec<u16> = gone
            .into_iter()
            .filter(|&at| !self.armed.iter().any(|&(_, a)| a == at))
            .collect();
        if !free.is_empty() {
            session.with(move |ctx| {
                for at in free {
                    ctx.machine.breakpoints.remove(at);
                }
            });
        }
    }
}

/// Everything an editor needs to show after pressing Compile.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Report {
    /// Whether it assembled. Warnings do not clear this; errors do.
    pub ok: bool,
    /// Errors and warnings together, sorted by line then column.
    pub problems: Vec<Problem>,
    /// How many more there were than `problems` carries.
    pub truncated: u32,
    pub segments: Vec<Placement>,
    pub entry: Option<u16>,
    pub bytes: u32,
    /// The origin used, so the editor can show what a source with no `ORG` got.
    pub origin: u16,
    /// The top of this machine's RAM, so the editor can say "16K" rather than a bare hex
    /// number nobody has to hand.
    pub ram_top: u16,
    pub symbols: Vec<SymRow>,
    pub line_addr: Vec<LineAddr>,
}

impl Report {
    /// Whether anything would fail to store, which is separate from whether it assembled.
    pub fn all_lands(&self) -> bool {
        self.segments.iter().all(|s| s.lands)
    }

    /// The machine this was measured against and what it came to, on one line: "16K machine, RAM
    /// to 7FFF, origin 7D00, entry 7D00, 12 bytes".
    ///
    /// The machine is named the way the Setup window names it, rather than as a bare hex number
    /// nobody has to hand. ASCII, because a desktop window draws it.
    pub fn summary(&self) -> String {
        let k = (u32::from(self.ram_top) + 1).saturating_sub(0x4000) / 1024;
        let mut line = format!(
            "{k}K machine, RAM to {:04X}, origin {:04X}",
            self.ram_top, self.origin
        );
        if let Some(entry) = self.entry {
            line.push_str(&format!(", entry {entry:04X}"));
        }
        if self.bytes > 0 {
            line.push_str(&format!(", {}", bytes(self.bytes)));
        }
        line
    }
}

/// A count of bytes, as a person would write it.
fn bytes(n: u32) -> String {
    match n {
        1 => "1 byte".to_owned(),
        n => format!("{n} bytes"),
    }
}

/// What became of a build, as far as telling somebody goes.
#[derive(Clone, Copy, Debug)]
pub enum Went<'a> {
    /// Assembled, and nothing was asked of the machine.
    Compiled,
    /// Not written, because some of it would not have stayed written.
    Refused,
    /// Written, and sent on as `Start` asked.
    Loaded(&'a Loaded, Start),
}

/// One sentence about what a build did, and whether it went wrong.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Said {
    pub text: String,
    pub failed: bool,
}

impl Said {
    /// Something that worked.
    pub fn ok(text: impl Into<String>) -> Said {
        Said {
            text: text.into(),
            failed: false,
        }
    }

    /// Something that went wrong.
    pub fn failed(text: impl Into<String>) -> Said {
        Said {
            text: text.into(),
            failed: true,
        }
    }
}

/// What to tell somebody who has just pressed Compile, Load or Compile & run.
///
/// One wording for every editor. Each used to say it its own way, which nobody noticed while the
/// sentences sat in different places; in a status bar they sit side by side. ASCII, because a
/// desktop window draws it.
///
/// A build with warnings says how many after the rest: one that assembled with a warning said
/// only "assembled N bytes", and the warning sat unseen in a tab nobody had open.
pub fn said(report: &Report, went: Went<'_>) -> Said {
    let mut said = sentence(report, went);
    let warnings = report
        .problems
        .iter()
        .filter(|p| p.severity == Severity::Warning)
        .count();
    if warnings > 0 {
        let s = if warnings == 1 { "" } else { "s" };
        said.text.push_str(&format!(", {warnings} warning{s}"));
    }
    said
}

/// [`said`] before the warnings are counted.
fn sentence(report: &Report, went: Went<'_>) -> Said {
    let fine = Said::ok;
    let wrong = Said::failed;
    if !report.ok {
        let errors = report
            .problems
            .iter()
            .filter(|p| p.severity == Severity::Error)
            .count();
        return wrong(format!(
            "{errors} error{}",
            if errors == 1 { "" } else { "s" }
        ));
    }
    match went {
        Went::Compiled => fine(format!(
            "assembled {} — {}",
            bytes(report.bytes),
            report
                .segments
                .first()
                .map_or("nothing to load", |s| s.note.as_str())
        )),
        // The first segment that would not stay written is the reason, in the words the segment
        // list already uses for it.
        Went::Refused => wrong(format!(
            "not loaded: {}",
            report
                .segments
                .iter()
                .find(|s| !s.lands)
                .map_or("nothing to load", |s| s.note.as_str())
        )),
        Went::Loaded(loaded, _) if !loaded.lost.is_empty() => {
            wrong(format!("{} did not store", loaded.lost.join(", ")))
        }
        Went::Loaded(loaded, start) => {
            let wrote = bytes(loaded.wrote);
            fine(match (loaded.started, start) {
                (Some(at), Start::AtEntry) => {
                    // The debugger's own buttons, with the house dash.
                    format!("loaded {wrote}, stopped at {at:04X} — Step or Resume")
                }
                (Some(at), _) => format!("loaded {wrote}, running at {at:04X}"),
                // Leave never sends it anywhere, so there is nothing missing to mention.
                (None, Start::Leave) => format!("loaded {wrote}"),
                (None, _) => {
                    format!(
                        "loaded {wrote}, with no entry point; {}",
                        trs80_asm::NO_ENTRY_HINT
                    )
                }
            })
        }
    }
}

/// What happened when the bytes went in.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Loaded {
    pub wrote: u32,
    /// Ranges that did not stay written, as `7D00-7E2F`.
    pub lost: Vec<String>,
    pub entry: Option<u16>,
    /// Where the machine was sent, if it was.
    pub started: Option<u16>,
}

/// A report, and the bytes it is about.
///
/// The bytes are kept out of [`Report`] because a report crosses a JNI boundary and a C ABI
/// as JSON, and a phone has no use for 3 KB of hex in it. A front end holds the `Built` and
/// hands it back to [`load`].
pub struct Built {
    pub report: Report,
    image: Option<trs80_asm::Image>,
    symbols: Vec<(u16, String)>,
    /// The `EQU` constants, whole, which `symbols` leaves out because a disassembler must not label an
    /// address with a count.
    constants: Vec<(i64, String)>,
}

impl Built {
    /// The program as assembled, to write out again; `None` when it did not assemble.
    pub fn image(&self) -> Option<&trs80_asm::Image> {
        self.image.as_ref()
    }

    /// Whether [`load`] would have anything to do.
    pub fn loadable(&self) -> bool {
        self.image.is_some() && self.report.all_lands()
    }
}

/// Assemble `src`, and work out where every segment would land on a machine whose RAM ends
/// at `ram_top`.
///
/// Never fails: the problems are the result.
///
/// `include` resolves an `INCLUDE` to source text, and the editor passes `None`
/// deliberately. Assembling with includes renumbers the diagnostics — `flatten` numbers a
/// parent's lines `i + 1` while the lines it pushes are numbered `out.len() + 1`, so a
/// diagnostic's line is an offset into a different stream from the one on screen. Clicking a
/// problem would scroll to the wrong line, so the editor refuses the file and says why
/// rather than pointing confidently somewhere wrong.
pub fn build(
    src: &str,
    origin: u16,
    ram_top: u16,
    include: Option<trs80_asm::IncludeResolver>,
) -> Built {
    let opts = trs80_asm::Options { origin, include };
    match trs80_asm::assemble(src, opts) {
        Ok(a) => {
            let (problems, truncated) = problems(&a.warnings);
            let segments: Vec<Placement> = a
                .image
                .segments
                .iter()
                .map(|s| placement(s.org, s.bytes.len(), ram_top))
                .collect();
            let bytes = a.image.segments.iter().map(|s| s.bytes.len() as u32).sum();
            let mut rows: Vec<&trs80_asm::Symbol> = a.symbols.iter().collect();
            rows.sort_by_key(|s| (s.value, s.name.clone()));
            Built {
                report: Report {
                    ok: true,
                    problems,
                    truncated,
                    segments,
                    entry: a.image.entry,
                    bytes,
                    origin,
                    ram_top,
                    symbols: rows
                        .iter()
                        .take(MAX_SYMBOLS)
                        .map(|s| SymRow {
                            name: s.name.clone(),
                            value: s.value,
                            is_address: s.is_address,
                        })
                        .collect(),
                    line_addr: a
                        .line_addr
                        .iter()
                        .map(|l| LineAddr {
                            line: l.line as u32,
                            pc: l.pc,
                            len: l.len,
                        })
                        .collect(),
                },
                symbols: a
                    .symbols
                    .iter()
                    .filter(|s| s.is_address)
                    .map(|s| (s.value as u16, s.name.clone()))
                    .collect(),
                constants: a
                    .symbols
                    .iter()
                    .filter(|s| !s.is_address)
                    .map(|s| (s.value, s.name.clone()))
                    .collect(),
                image: Some(a.image),
            }
        }
        Err(errors) => {
            let (problems, truncated) = problems(&errors);
            Built {
                report: Report {
                    ok: false,
                    problems,
                    truncated,
                    segments: Vec::new(),
                    entry: None,
                    bytes: 0,
                    origin,
                    ram_top,
                    symbols: Vec::new(),
                    line_addr: Vec::new(),
                },
                image: None,
                symbols: Vec::new(),
                constants: Vec::new(),
            }
        }
    }
}

/// Sorted, capped, and honest about what was left out.
fn problems(ds: &[trs80_asm::Diagnostic]) -> (Vec<Problem>, u32) {
    let mut out: Vec<Problem> = ds
        .iter()
        .map(|d| Problem {
            line: d.line as u32,
            col: d.col.map(|c| c as u32),
            len: d.len as u32,
            severity: match d.severity {
                trs80_asm::Severity::Error => Severity::Error,
                trs80_asm::Severity::Warning => Severity::Warning,
            },
            message: d.message.clone(),
            source: d.source.clone(),
        })
        .collect();
    // By position, not by the order the passes happened to find them: a list you click
    // through should walk down the file.
    out.sort_by_key(|p| (p.line, p.col.unwrap_or(0)));
    let truncated = out.len().saturating_sub(MAX_PROBLEMS) as u32;
    out.truncate(MAX_PROBLEMS);
    (out, truncated)
}

/// Where `len` bytes starting at `org` would land on a machine whose RAM ends at `ram_top`.
///
/// Every byte is checked rather than just the first, because a segment can straddle a
/// boundary: `ORG 3FF0h` with 32 bytes starts in video RAM and finishes in memory, and
/// saying "video RAM" about the whole thing would be as misleading as saying "RAM".
pub fn placement(org: u16, len: usize, ram_top: u16) -> Placement {
    let bytes = len as u32;
    let wraps = len > 1 && (org as usize + len) > 0x1_0000;
    let end = org.wrapping_add(len.saturating_sub(1) as u16);

    let mut regions: Vec<Region> = Vec::new();
    let mut elsewhere: Option<(u16, Region)> = None;
    for i in 0..len {
        let at = org.wrapping_add(i as u16);
        let r = region(at, ram_top);
        // Adjacent de-duplication, which gives the regions in the order they are crossed
        // rather than an unordered set.
        if regions.last() != Some(&r) {
            regions.push(r);
        }
        // Anything that is not RAM, rather than anything unwritable. Video RAM would store
        // these bytes perfectly and show them as gibberish on the screen.
        if elsewhere.is_none() && r != Region::Ram {
            elsewhere = Some((at, r));
        }
    }

    let lands = !wraps && elsewhere.is_none() && len > 0;
    let note = if len == 0 {
        format!("{org:04X}, nothing to load")
    } else if wraps {
        format!(
            "{org:04X} + {bytes} bytes runs past FFFF and begins again at 0000, \
             so the tail would be lost"
        )
    } else if let Some((at, r)) = elsewhere {
        format!(
            "{org:04X}-{end:04X}, {bytes} bytes: {at:04X} is {}",
            r.describe()
        )
    } else {
        format!("{org:04X}-{end:04X}, {bytes} bytes, RAM")
    };

    Placement {
        org,
        end,
        bytes,
        lands,
        wraps,
        regions,
        note,
    }
}

/// What to do with the program counter once the bytes are in.
///
/// A `bool` could say "write it" and "write it and run it" and had no way to say the third thing,
/// which is the one a debugger needs: put it in memory and stand at the front door without opening
/// it. Without that, setting a breakpoint and continuing has nowhere to begin — Compile writes
/// nothing at all, so a breakpoint would point at whatever was in RAM beforehand.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Start {
    /// Write the bytes and leave the processor where it was.
    #[default]
    Leave,
    /// Write the bytes, point the processor at the entry, and stay stopped.
    ///
    /// Setting the program counter rather than arming a breakpoint at the entry: there is nothing
    /// to disarm afterwards, and it cannot be mistaken for a breakpoint somebody set.
    AtEntry,
    /// Write the bytes and run from the entry.
    Run,
}

/// Write each segment into the machine and read it back: how many bytes were written, and the
/// ranges that did not store, as `9000-9002`. [`load`] and the file tool's `load cmd` both call
/// this; each had the loop, and once only one of them read back.
///
/// Through `poke`, which drops a write to ROM or to RAM that is not fitted and says nothing:
/// reading each segment back is the only honest check, and costs one mailbox turn a segment.
pub fn write_segments(session: &Session, segments: &[trs80_asm::Segment]) -> (u32, Vec<String>) {
    let mut wrote = 0u32;
    let mut lost: Vec<String> = Vec::new();
    for seg in segments {
        let (org, bytes) = (seg.org, seg.bytes.clone());
        wrote += bytes.len() as u32;
        let stuck = session.with(move |ctx| {
            ctx.machine.write_bytes(org, &bytes);
            (0..bytes.len()).all(|i| ctx.machine.peek(org.wrapping_add(i as u16)) == bytes[i])
        });
        if !stuck {
            lost.push(format!(
                "{org:04X}-{:04X}",
                org.wrapping_add(seg.bytes.len().saturating_sub(1) as u16)
            ));
        }
    }
    (wrote, lost)
}

/// Put a build into the machine, and optionally send it there.
///
/// **Reads every segment back.** `Machine::write_bytes` goes through `poke`, which drops a
/// write to ROM or to RAM that is not fitted and says nothing about it — so assembling
/// `ORG 9000h` on a 16K machine used to report success and load nothing at all. The
/// `("load", "cmd")` arm has checked this since it was written and explains why in a comment;
/// the `asm` arm never did. `Loaded::lost` is what makes that visible.
///
/// Writes through `poke`, not the CPU's path: loading a program is not the machine touching
/// its own hardware, and the activity lamps must not flash for it.
pub fn load(session: &Session, built: &Built, start: Start) -> Loaded {
    let Some(image) = &built.image else {
        return Loaded {
            wrote: 0,
            lost: Vec::new(),
            entry: None,
            started: None,
        };
    };

    let (wrote, lost) = write_segments(session, &image.segments);

    // Only jump if all of it arrived. Starting a program that is missing a piece is a way to
    // turn a clear error message into a hung machine.
    let started = match (start, image.entry, lost.is_empty()) {
        // A jump, not a call: nothing pushed and nothing to return to, which is what a freshly
        // loaded program wants. The same thing `trs80_run`'s `start` does.
        //
        // And let go, in the same mailbox turn. A machine stopped at a breakpoint is the usual
        // state to press this in — having just fixed what the breakpoint showed — and moving the
        // program counter without resuming left "running at 7D00" on screen over a machine that
        // was not running at all.
        //
        // Woken too: a halted processor fetches nothing, so after a program that ended in HALT,
        // moving the program counter alone left it halted for good.
        (Start::Run, Some(at), true) => {
            session.with(move |ctx| {
                ctx.machine.cpu.halted = false;
                ctx.machine.cpu.pc = at;
                ctx.resume();
            });
            Some(at)
        }
        // The same jump, and then held there. Paused inside the one mailbox turn that moved the
        // program counter, so no instruction can run between the two.
        (Start::AtEntry, Some(at), true) => {
            session.with(move |ctx| {
                ctx.machine.cpu.halted = false;
                ctx.machine.cpu.pc = at;
                ctx.pause();
            });
            Some(at)
        }
        _ => None,
    };

    Loaded {
        wrote,
        lost,
        entry: image.entry,
        started,
    }
}

/// The address labels a build defines, for a disassembler to show instead of bare hex.
pub fn labels(built: &Built) -> &[(u16, String)] {
    &built.symbols
}

/// The `EQU` constants a build defines, for a tip that has to say what a name is worth.
pub fn constants(built: &Built) -> &[(i64, String)] {
    &built.constants
}

#[cfg(test)]
mod tests {
    use super::*;
    use trs80_core::config::RamSize;
    use trs80_core::{MachineConfig, Roms};
    use trs80_host::Speed;

    const K16: u16 = 0x7FFF;
    const K4: u16 = 0x4FFF;

    fn built(src: &str, origin: u16, ram_top: u16) -> Built {
        build(src, origin, ram_top, None)
    }

    /// `Start::AtEntry` writes the bytes, points the processor at the entry, and holds it.
    ///
    /// The third answer a `bool` could not give. Both halves matter: the program counter has to
    /// move, or a continue would run from wherever the machine happened to be, and the machine has
    /// to stay stopped, or the program would be past the first breakpoint before one could be set.
    #[test]
    fn loading_at_the_entry_does_not_execute_it() {
        let s = session(RamSize::K16);
        let b = built("\tORG\t7D00h\n\tLD\tA,5\n\tEND\t7D00h\n", 0x7D00, K16);
        s.with(|c| c.machine.cpu.a = 0xAA);

        let loaded = load(&s, &b, Start::AtEntry);

        assert_eq!(loaded.started, Some(0x7D00), "it reports where it stopped");
        assert_eq!(s.with(|c| c.machine.cpu.pc), 0x7D00, "at the front door");
        assert_eq!(
            s.with(|c| c.machine.cpu.a),
            0xAA,
            "and did not go through it"
        );
        assert!(
            s.with(|c| c.pacer.is_paused()),
            "held, so a breakpoint can be set first"
        );
    }

    fn map_of(src: &str) -> LineMap {
        let b = built(src, 0x7D00, K16);
        assert!(
            b.report.ok,
            "the fixture must assemble: {:?}",
            b.report.problems
        );
        LineMap::of(&b.report)
    }

    /// A breakpoint asked for on a line that emits nothing slides to the next line that does.
    ///
    /// The rule the whole type exists for. Half the lines in a real source — comments, bare
    /// labels, `ORG`, `EQU`, `END` — have no address at all, and a click on one has to land
    /// somewhere better than nowhere.
    #[test]
    fn a_line_that_emits_nothing_lands_on_the_next_one_that_does() {
        // 1 ORG, 2 comment, 3 EQU, 4 label alone, 5 LD, 6 blank, 7 INC, 8 END
        let map = map_of(
            "\tORG\t7D00h\n\
             ; nothing here\n\
             FIVE\tEQU\t5\n\
             START:\n\
             \tLD\tA,FIVE\n\
             \n\
             \tINC\tA\n\
             \tEND\n",
        );

        // The two lines that emit are 5 and 7.
        assert_eq!(map.addr_of_line(5), Some((5, 0x7D00)), "the LD itself");
        assert_eq!(map.addr_of_line(7), Some((7, 0x7D02)), "the INC itself");

        // Everything above the LD slides down to it, and says so by naming line 5.
        for line in 1..=4 {
            assert_eq!(
                map.addr_of_line(line),
                Some((5, 0x7D00)),
                "line {line} should slide to the first line that emits"
            );
        }
        // And line 6, the blank, slides to the INC.
        assert_eq!(map.addr_of_line(6), Some((7, 0x7D02)));
        // Past the last emitting line there is nowhere to go, and it says so rather than
        // guessing at the end of the program.
        assert_eq!(
            map.addr_of_line(8),
            None,
            "END emits nothing and has nothing after it"
        );
        assert_eq!(map.addr_of_line(99), None);
    }

    /// An address inside a multi-byte line belongs to that line.
    #[test]
    fn an_address_inside_an_instruction_belongs_to_its_line() {
        // `LD HL,nn` is three bytes, so 7D01 and 7D02 are both inside line 2.
        let map = map_of("\tORG\t7D00h\n\tLD\tHL,1234h\n\tINC\tA\n");
        assert_eq!(map.line_at(0x7D00), Some(2));
        assert_eq!(
            map.line_at(0x7D01),
            Some(2),
            "the middle of the instruction"
        );
        assert_eq!(map.line_at(0x7D02), Some(2), "and its last byte");
        assert_eq!(map.line_at(0x7D03), Some(3), "the next line starts here");
        assert_eq!(map.line_at(0x4000), None, "nothing was assembled there");
    }

    /// A `DS` block owns every address it reserves, not just its first.
    ///
    /// Which is why the address lookup is by range: one line can own thousands of bytes, and
    /// stopping anywhere inside them is stopping on that line.
    #[test]
    fn a_reserved_block_owns_every_address_in_it() {
        let map = map_of("\tORG\t7D00h\n\tDEFS\t100h\n\tINC\tA\n");
        assert_eq!(map.line_at(0x7D00), Some(2));
        assert_eq!(map.line_at(0x7DFF), Some(2), "the last byte of the block");
        assert_eq!(map.line_at(0x7E00), Some(3), "and the line after it");
    }

    /// Two `ORG`s map both ways, and an overlap prefers the line whose bytes are in memory.
    ///
    /// The assembler only *warns* about a source that writes over itself, so this is a case a
    /// map has to have an answer for rather than one it can refuse.
    #[test]
    fn two_origins_map_both_ways_and_the_later_line_wins_an_overlap() {
        let map = map_of("\tORG\t7D00h\n\tINC\tA\n\tORG\t8000h\n\tINC\tB\n");
        assert_eq!(map.addr_of_line(2), Some((2, 0x7D00)));
        assert_eq!(map.addr_of_line(4), Some((4, 0x8000)));
        assert_eq!(map.line_at(0x7D00), Some(2));
        assert_eq!(
            map.line_at(0x8000),
            Some(4),
            "an address is not searched by line order"
        );

        // Backwards over itself: line 4 writes where line 2 did, and memory holds line 4's byte.
        let over = map_of("\tORG\t7D00h\n\tINC\tA\n\tORG\t7D00h\n\tINC\tB\n");
        assert_eq!(
            over.line_at(0x7D00),
            Some(4),
            "the later line is the one actually in memory"
        );
    }

    /// The last address there is belongs to the line that wrote it. A line's range ended a byte
    /// past it, which at FFFF saturated to FFFF itself, so that byte belonged to no line.
    #[test]
    fn a_line_ending_at_ffff_owns_ffff() {
        let b = built("\tORG\t0FFFEh\n\tNOP\n\tNOP\n", 0x7D00, K16);
        let map = LineMap::of(&b.report);
        assert_eq!(map.line_at(0xFFFE), Some(2));
        assert_eq!(map.line_at(0xFFFF), Some(3));
    }

    /// A build that failed has no map, and the verdict says so rather than pointing anywhere.
    #[test]
    fn a_failed_build_has_no_map_at_all() {
        let b = built("\tORG\t7D00h\n\tLD\tA,(NOWHERE)\n", 0x7D00, K16);
        assert!(!b.report.ok, "this fixture must fail");
        let map = LineMap::of(&b.report);
        assert!(map.is_empty(), "a failed build emits no addresses");
        assert_eq!(map.addr_of_line(2), None);
        assert_eq!(map_state(&map, false, false), MapState::None);
        assert!(map_note(MapState::None).contains("compile it first"));
    }

    /// The verdict covers the three states a live map can be in, in the order that matters.
    #[test]
    fn the_verdict_says_which_of_the_three_problems_it_is() {
        let map = map_of("\tORG\t7D00h\n\tINC\tA\n");
        assert_eq!(map_state(&map, false, true), MapState::Live);
        assert_eq!(map_state(&map, false, false), MapState::NotLoaded);
        assert_eq!(map_state(&map, true, true), MapState::SourceChanged);
        // Edited *and* never loaded: the edit is the more useful thing to say, because it is
        // the one that makes the line numbers wrong rather than merely the addresses stale.
        assert_eq!(map_state(&map, true, false), MapState::SourceChanged);
        assert_eq!(
            map_note(MapState::Live),
            "",
            "nothing to say when it is right"
        );
    }

    /// A paused machine. `Speed::Unthrottled` means the CPU is executing as fast as the host
    /// can manage, so a test that reads `cpu.pc` on a running machine reads a different number
    /// every time — the first version of these tests failed with `left: 1007, right: 32000`
    /// for exactly that reason.
    fn session(ram: RamSize) -> Session {
        let mut cfg = if ram.needs_ei() {
            MachineConfig::ei_48k()
        } else {
            MachineConfig::base_16k()
        };
        cfg.ram = ram;
        let s = Session::spawn(cfg, Roms::embedded(), Speed::Unthrottled).expect("a machine");
        s.pause();
        s
    }

    /// **Why the placement analysis exists at all.** The assembler's own default origin is
    /// fine on the machine most people run and off the end of the smallest one, and until
    /// now nothing said so.
    #[test]
    fn the_default_origin_fits_a_16k_machine_and_not_a_4k_one() {
        let src = "\tDEFB\t1,2,3,4\n";
        let origin = trs80_asm::Options::default().origin;

        let on_16k = built(src, origin, K16);
        assert!(on_16k.report.ok);
        assert!(on_16k.report.all_lands(), "{:?}", on_16k.report.segments);
        assert_eq!(on_16k.report.segments[0].regions, vec![Region::Ram]);

        let on_4k = built(src, origin, K4);
        // It assembles either way — the bytes are perfectly good bytes.
        assert!(on_4k.report.ok);
        // They just have nowhere to go.
        assert!(!on_4k.report.all_lands());
        assert_eq!(on_4k.report.segments[0].regions, vec![Region::AboveRam]);
        assert!(
            on_4k.report.segments[0].note.contains("past the top"),
            "{}",
            on_4k.report.segments[0].note
        );
    }

    /// A segment is checked byte by byte, because one can start in a region it must not be in
    /// and finish somewhere perfectly good.
    #[test]
    fn a_segment_that_straddles_a_boundary_half_lands() {
        // 3FF0 is the last sixteen bytes of video RAM; 4000 is where memory starts.
        let p = placement(0x3FF0, 32, K16);
        assert_eq!(p.regions, vec![Region::Video, Region::Ram]);
        assert_eq!(p.end, 0x400F);
        assert!(!p.lands, "half of this lands in video RAM: {}", p.note);
        assert!(p.note.contains("3FF0 is video RAM"), "{}", p.note);

        // Entirely inside video RAM is the case somebody hits by typing 3C00 by mistake.
        let all_video = placement(0x3C00, 128, K16);
        assert_eq!(all_video.regions, vec![Region::Video]);
        assert!(!all_video.lands);

        // And the EI latches, where writing does something rather than storing something.
        let latches = placement(0x37E0, 4, K16);
        assert_eq!(latches.regions, vec![Region::EiLatch]);
        assert!(!latches.lands);
        assert!(
            latches.note.contains("hang the machine"),
            "the latches deserve a stronger warning than 'not stored': {}",
            latches.note
        );
    }

    /// Running off the top of the address space does not fault — it silently begins again at
    /// zero — so it gets a flag of its own.
    #[test]
    fn a_segment_that_wraps_past_ffff_is_reported() {
        let p = placement(0xFFF0, 32, 0xFFFF);
        assert!(p.wraps);
        assert!(!p.lands);
        assert!(p.note.contains("begins again at 0000"), "{}", p.note);

        // Exactly filling the top of memory is not wrapping.
        let exact = placement(0xFFF0, 16, 0xFFFF);
        assert!(!exact.wraps, "{}", exact.note);
        assert!(exact.lands, "{}", exact.note);
        assert_eq!(exact.end, 0xFFFF);
    }

    /// **The defect this module was written to fix.** The tool arm takes eight diagnostics and
    /// joins them into one string; a list you click through needs all of them, separately,
    /// in the order they appear in the file.
    #[test]
    fn errors_do_not_become_one_string() {
        // All three from the same pass. A source with an unknown mnemonic *and* an
        // undefined symbol reports only the first, because pass 1 failing means pass 2 never
        // runs — which is the assembler's business, not this module's.
        let src = "\tLD\tA,MISSA\n\tLD\tB,MISSB\n\tLD\tC,MISSC\n";
        let b = built(src, 0x7D00, K16);
        assert!(!b.report.ok);
        assert_eq!(b.report.problems.len(), 3, "{:?}", b.report.problems);
        assert_eq!(
            b.report.problems.iter().map(|p| p.line).collect::<Vec<_>>(),
            vec![1, 2, 3],
            "and sorted by position, so clicking through walks down the file"
        );
        // Each one keeps its own column, which is the whole point of carrying them apart.
        assert!(b.report.problems[0].col.is_some());
        assert_eq!(b.report.truncated, 0);
        assert!(b.image.is_none(), "a failed build has no bytes to load");
    }

    /// A cascade is capped, and says how much it cut.
    #[test]
    fn a_cascade_of_problems_is_capped_and_says_so() {
        let mut src = String::new();
        for i in 0..MAX_PROBLEMS + 40 {
            src.push_str(&format!("\tLD\tA,MISSING{i}\n"));
        }
        let b = built(&src, 0x7D00, K16);
        assert_eq!(b.report.problems.len(), MAX_PROBLEMS);
        assert_eq!(b.report.truncated, 40, "the count has to stay honest");
    }

    /// An `INCLUDE` is refused rather than resolved, and says why.
    ///
    /// Not a limitation for its own sake: `flatten` numbers a parent's lines `i + 1` while the
    /// lines it pushes are numbered `out.len() + 1`, so with an include a diagnostic's line is
    /// an offset into a different stream from the one on screen. Clicking a problem would
    /// scroll somewhere wrong, confidently.
    #[test]
    fn the_editor_cannot_resolve_an_include() {
        let b = built("\tINCLUDE\t\"other.asm\"\n\tRET\n", 0x7D00, K16);
        assert!(!b.report.ok);
        assert!(
            b.report.problems[0]
                .message
                .contains("cannot resolve INCLUDE"),
            "{:?}",
            b.report.problems
        );
    }

    /// **The silent failure this fixes.** Assembling above the installed RAM used to report
    /// success and load nothing.
    #[test]
    fn injecting_above_the_top_of_ram_is_reported_not_swallowed() {
        let s = session(RamSize::K16);
        let b = built("\tORG\t9000h\n\tDEFB\t1,2,3\n", 0x7D00, K16);
        assert!(b.report.ok, "{:?}", b.report.problems);
        assert!(!b.report.all_lands(), "the report should already know");

        let loaded = load(&s, &b, Start::Leave);
        assert_eq!(loaded.wrote, 3, "it tried to write three bytes");
        assert_eq!(
            loaded.lost,
            vec!["9000-9002".to_string()],
            "and it has to say that none of them stayed"
        );
    }

    /// A build that does land, lands — and `run` sends the machine to its entry point and lets it
    /// go, even from a machine that was stopped.
    #[test]
    fn a_program_that_fits_is_written_and_started() {
        let s = session(RamSize::K16);
        assert!(
            s.with(|c| c.pacer.is_paused()),
            "the fixture starts stopped"
        );
        // Interrupts off, then a loop on the spot: once it is running, the program counter can
        // only be at the loop.
        let b = built(
            "\tORG\t7D00h\nGO:\tDI\nHERE:\tJR\tHERE\n\tEND\tGO\n",
            0x7D00,
            K16,
        );
        assert!(b.loadable(), "{:?}", b.report.segments);

        let loaded = load(&s, &b, Start::Run);
        assert!(loaded.lost.is_empty(), "{:?}", loaded.lost);
        assert_eq!(loaded.entry, Some(0x7D00));
        assert_eq!(loaded.started, Some(0x7D00));
        assert_eq!(s.with(|c| c.machine.peek(0x7D00)), 0xF3);
        assert!(!s.with(|c| c.pacer.is_paused()), "run means running");

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while s.with(|c| c.machine.cpu.pc) != 0x7D01 {
            assert!(
                std::time::Instant::now() < deadline,
                "it never reached the loop, so it did not run from the entry"
            );
            std::thread::yield_now();
        }

        // The labels came out too, so a disassembly around it reads properly.
        assert!(labels(&b).contains(&(0x7D00u16, "GO".to_string())));
    }

    /// Run and Run-to-entry wake a halted processor.
    ///
    /// A halted Z80 fetches nothing, and both only moved the program counter: after a program
    /// ended in HALT, Compile and Run said "running at 7D00" over a machine executing
    /// nothing, and a step from the entry went nowhere. `trs80_run`'s `start` already wakes it.
    #[test]
    fn running_from_the_entry_wakes_a_halted_cpu() {
        let s = session(RamSize::K16);
        let halt = |s: &Session| {
            s.with(|c| {
                c.machine.cpu.halted = true;
                c.pause();
            })
        };
        let b = built(
            "\tORG\t7D00h\nGO:\tDI\nHERE:\tJR\tHERE\n\tEND\tGO\n",
            0x7D00,
            K16,
        );

        halt(&s);
        load(&s, &b, Start::Run);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while s.with(|c| c.machine.cpu.pc) != 0x7D01 {
            assert!(
                std::time::Instant::now() < deadline,
                "it never reached the loop: the processor stayed halted"
            );
            std::thread::yield_now();
        }

        halt(&s);
        load(&s, &b, Start::AtEntry);
        assert!(
            !s.with(|c| c.machine.cpu.halted),
            "held at the entry, but still halted, so a step goes nowhere"
        );
    }

    /// An incomplete load is not started. Turning a clear error into a hung machine is not an
    /// improvement.
    #[test]
    fn a_program_that_did_not_all_arrive_is_not_started() {
        let s = session(RamSize::K16);
        let before = s.with(|c| c.machine.cpu.pc);
        let b = built("\tORG\t9000h\nGO:\tDEFB\t0C9h\n\tEND\tGO\n", 0x7D00, K16);
        let loaded = load(&s, &b, Start::Run);
        assert!(!loaded.lost.is_empty());
        assert_eq!(loaded.started, None);
        assert_eq!(s.with(|c| c.machine.cpu.pc), before);
    }

    /// **Loading is not the machine using its hardware.** The activity lamps must not flash
    /// for it, which is what writing through `poke` rather than the CPU's path buys.
    ///
    /// The segment here lands on the Expansion Interface latches, which is the one place a
    /// write does something rather than storing something — so if any path were going to
    /// stamp, it would be this one.
    #[test]
    fn injecting_does_not_light_a_lamp() {
        let s = session(RamSize::K16);
        let b = built("\tORG\t37E0h\n\tDEFB\t1,2,3,4\n", 0x7D00, K16);
        assert!(!b.report.all_lands(), "the latches never store");

        load(&s, &b, Start::Leave);
        let a = s.with(|c| c.machine.hw.activity);
        assert_eq!(a.floppy, None, "{a:?}");
        assert_eq!(a.cassette, None, "{a:?}");
        assert_eq!(a.printer, None, "{a:?}");
        assert_eq!(a.sound, None, "{a:?}");
        assert_eq!(a.rs232, None, "{a:?}");
    }

    /// Segments are written and read back by one function, which `load` and the file tool's
    /// `load cmd` both call: each had the loop, and once only one of them read back. A segment
    /// above the installed RAM is named; one below it is not.
    #[test]
    fn segments_are_written_and_what_did_not_store_is_named() {
        let s = session(RamSize::K16);
        let segments = [
            trs80_asm::Segment {
                org: 0x7D00,
                bytes: vec![1, 2, 3],
            },
            trs80_asm::Segment {
                org: 0x9000,
                bytes: vec![4, 5],
            },
        ];
        let (wrote, lost) = write_segments(&s, &segments);
        assert_eq!(wrote, 5);
        assert_eq!(lost, vec!["9000-9001".to_string()]);
        assert_eq!(s.with(|c| c.machine.peek(0x7D02)), 3);
    }

    /// The gutter's data survives the trip, and the report is JSON a phone can read.
    #[test]
    fn the_report_carries_the_gutter_and_round_trips_as_json() {
        let b = built(
            "\tORG\t7D00h\nGO:\tLD\tA,5\n\tRET\n\tEND\tGO\n",
            0x7D00,
            K16,
        );
        assert_eq!(
            b.report.line_addr.iter().map(|l| l.pc).collect::<Vec<_>>(),
            vec![0x7D00, 0x7D02],
            "{:?}",
            b.report.line_addr
        );

        let json = serde_json::to_string(&b.report).expect("serialises");
        let back: Report = serde_json::from_str(&json).expect("and comes back");
        assert_eq!(back, b.report);
    }

    /// 1 ORG, 2 comment, 3 `LD` at 7D00, 4 `INC` at 7D02, 5 `JR` at 7D03, 6 END.
    const LOOP: &str =
        "\tORG\t7D00h\n; a comment\nSTART:\tLD\tA,1\n\tINC\tA\n\tJR\tSTART\n\tEND\tSTART\n";

    fn armed(s: &Session, at: u16) -> bool {
        s.with(move |c| c.machine.breakpoints.contains(at))
    }

    /// Build and load `src`, and tell the marks so, the way an editor's Load button does.
    fn build_and_load(s: &Session, marks: &mut SourceBreaks, src: &str) {
        let b = built(src, 0x7D00, K16);
        marks.built(&b.report);
        let loaded = load(s, &b, Start::Leave);
        assert!(loaded.lost.is_empty(), "the fixture must load: {loaded:?}");
        marks.loaded(s);
    }

    /// A mark is a line until a build is in the machine, and a breakpoint after.
    ///
    /// Compile alone writes nothing, so arming against its addresses would stop in whatever was
    /// already there — which is why a mark waits for the load.
    #[test]
    fn a_mark_becomes_a_breakpoint_only_when_its_build_is_loaded() {
        let s = session(RamSize::K16);
        let mut marks = SourceBreaks::default();

        marks.toggle(4, &s);
        assert!(marks.contains(4), "kept with no build at all");
        assert_eq!(marks.state(), MapState::None);
        assert!(!armed(&s, 0x7D02));

        let b = built(LOOP, 0x7D00, K16);
        marks.built(&b.report);
        assert_eq!(marks.state(), MapState::NotLoaded);
        assert!(!armed(&s, 0x7D02), "compiled is not loaded");

        load(&s, &b, Start::Leave);
        marks.loaded(&s);
        assert_eq!(marks.state(), MapState::Live);
        assert!(
            armed(&s, 0x7D02),
            "armed at the INC once it is really there"
        );
    }

    /// A click on a line that emits nothing marks the line that does, and says which.
    #[test]
    fn a_click_on_a_comment_marks_the_instruction_below_it() {
        let s = session(RamSize::K16);
        let mut marks = SourceBreaks::default();
        build_and_load(&s, &mut marks, LOOP);

        assert_eq!(marks.toggle(2, &s), 3, "the comment lands on the LD");
        assert!(marks.contains(3) && !marks.contains(2));
        assert!(armed(&s, 0x7D00), "armed at once, because the map is live");

        // The same blank click again undoes it, rather than doing nothing.
        assert_eq!(marks.toggle(2, &s), 3);
        assert!(marks.is_empty());
        assert!(!armed(&s, 0x7D00), "and the machine lets go of it");
    }

    /// A mark set before there was a map moves to where it will stop, once there is one.
    ///
    /// Left beside the comment it was clicked on, the dot would say one line while the machine
    /// stopped on another.
    #[test]
    fn a_build_moves_a_mark_onto_the_line_it_will_stop_on() {
        let s = session(RamSize::K16);
        let mut marks = SourceBreaks::default();
        marks.toggle(2, &s);
        assert!(
            marks.contains(2),
            "no map yet, so it stays where it was clicked"
        );

        build_and_load(&s, &mut marks, LOOP);
        assert_eq!(marks.lines().collect::<Vec<_>>(), vec![3]);
        assert!(armed(&s, 0x7D00));

        // And a click on the dot where it is now drawn takes it away.
        marks.toggle(3, &s);
        assert!(marks.is_empty());
        assert!(!armed(&s, 0x7D00));
    }

    /// Taking a mark away while the map is stale still disarms it.
    ///
    /// The address it was armed at is remembered, so there is nothing to guess. Before, a mark
    /// removed after an edit left the machine stopping on a line with no dot beside it.
    #[test]
    fn a_mark_taken_away_after_an_edit_stops_nothing() {
        let s = session(RamSize::K16);
        let mut marks = SourceBreaks::default();
        build_and_load(&s, &mut marks, LOOP);
        marks.toggle(5, &s);
        assert!(armed(&s, 0x7D03));

        marks.edited();
        assert_eq!(marks.state(), MapState::SourceChanged);
        marks.toggle(5, &s);
        assert!(
            !armed(&s, 0x7D03),
            "removed while stale, and disarmed all the same"
        );

        // Rebuilt but not loaded is stale in the other direction: the old program is what runs.
        marks.toggle(5, &s);
        let b = built(&format!("; one more line\n{LOOP}"), 0x7D00, K16);
        marks.built(&b.report);
        assert!(!armed(&s, 0x7D03), "set while stale is not armed");
    }

    /// A mark that a rebuild moves takes its breakpoint with it.
    ///
    /// Rebuilt and not yet loaded, the old program is still what runs, so the old address is still
    /// right — and taking the mark away from the line it moved to must still find it.
    #[test]
    fn a_moved_mark_still_owns_its_breakpoint() {
        let s = session(RamSize::K16);
        let mut marks = SourceBreaks::default();
        build_and_load(&s, &mut marks, LOOP);
        marks.toggle(3, &s);
        assert!(armed(&s, 0x7D00));

        // Line 3 is now the comment, so the mark lands on the LD at line 4.
        let edited = "\tORG\t7D00h\n; a comment\n; and another\nSTART:\tLD\tA,1\n\tEND\tSTART\n";
        marks.built(&built(edited, 0x7D00, K16).report);
        assert_eq!(marks.lines().collect::<Vec<_>>(), vec![4]);

        marks.toggle(4, &s);
        assert!(
            !armed(&s, 0x7D00),
            "the old program's breakpoint went with the mark"
        );
    }

    /// Re-assembling at another origin moves the breakpoint with the code.
    #[test]
    fn a_load_at_a_new_origin_moves_every_breakpoint_with_the_code() {
        let s = session(RamSize::K16);
        let mut marks = SourceBreaks::default();
        build_and_load(&s, &mut marks, LOOP);
        marks.toggle(4, &s);
        assert!(armed(&s, 0x7D02));

        build_and_load(&s, &mut marks, &LOOP.replace("7D00h", "7E00h"));
        assert!(armed(&s, 0x7E02), "armed where the INC is now");
        assert!(!armed(&s, 0x7D02), "and gone from where it was");
    }

    /// The editor takes back its own breakpoints and nobody else's.
    ///
    /// `Breakpoints::clear` would take an agent's too, and a debugger that quietly disarms
    /// somebody else's work is worse than one that leaves a mark behind.
    #[test]
    fn a_rebuild_leaves_other_breakpoints_alone() {
        let s = session(RamSize::K16);
        s.with(|c| c.machine.breakpoints.add(0x0049));
        let mut marks = SourceBreaks::default();
        build_and_load(&s, &mut marks, LOOP);
        marks.toggle(4, &s);
        marks.toggle(4, &s);
        build_and_load(&s, &mut marks, LOOP);

        assert!(
            armed(&s, 0x0049),
            "an agent's breakpoint survived the editor"
        );
        assert!(!armed(&s, 0x7D02));
    }

    /// Another document forgets the marks, and the next load takes back what they armed.
    ///
    /// Not at once: opening a file changes nothing in the machine, and the old program's
    /// breakpoints are still real breakpoints in it.
    #[test]
    fn opening_another_document_forgets_its_marks_but_not_the_machine() {
        let s = session(RamSize::K16);
        let mut marks = SourceBreaks::default();
        build_and_load(&s, &mut marks, LOOP);
        marks.toggle(4, &s);

        marks.forget();
        assert!(marks.is_empty());
        assert_eq!(marks.state(), MapState::None);
        assert!(armed(&s, 0x7D02), "the machine still holds it");

        build_and_load(&s, &mut marks, "\tORG\t7E00h\n\tRET\n\tEND\n");
        assert!(!armed(&s, 0x7D02), "the next load takes it back");
    }

    /// The current line is only claimed when the map describes what is in the machine.
    #[test]
    fn the_current_line_is_only_known_while_the_map_is_live() {
        let s = session(RamSize::K16);
        let mut marks = SourceBreaks::default();
        assert_eq!(marks.line_at(0x7D02), None, "no map");

        let b = built(LOOP, 0x7D00, K16);
        marks.built(&b.report);
        assert_eq!(marks.line_at(0x7D02), None, "compiled, not loaded");

        load(&s, &b, Start::Leave);
        marks.loaded(&s);
        assert_eq!(marks.line_at(0x7D02), Some(4));
        assert_eq!(
            marks.line_at(0x7D04),
            Some(5),
            "inside the JR's second byte"
        );

        marks.edited();
        assert_eq!(marks.line_at(0x7D02), None, "edited since");
    }

    /// Where the processor is follows the map: a line only while the map is live, the part of
    /// memory by name when the program counter is outside the source, and the reason when the map
    /// cannot be asked.
    #[test]
    fn where_the_processor_is_follows_the_map() {
        let s = session(RamSize::K16);
        let mut marks = SourceBreaks::default();
        assert_eq!(marks.here(false, 0x7D02, K16), Here::Running);
        assert_eq!(marks.here(true, 0x7D02, K16), Here::NoMap);

        let b = built(LOOP, 0x7D00, K16);
        marks.built(&b.report);
        assert_eq!(marks.here(true, 0x7D02, K16), Here::NotLoaded);

        load(&s, &b, Start::Leave);
        marks.loaded(&s);
        assert_eq!(marks.here(true, 0x7D02, K16), Here::Line(4));
        assert_eq!(
            marks.here(true, 0x7D04, K16),
            Here::Line(5),
            "inside the JR's second byte"
        );
        assert_eq!(
            marks.here(false, 0x7D02, K16),
            Here::Running,
            "no line while it runs, however good the map"
        );
        for (pc, place) in [
            (0x0049, Region::Rom),
            (0x3000, Region::Unmapped),
            (0x37E0, Region::EiLatch),
            (0x3800, Region::Keyboard),
            (0x3C00, Region::Video),
            (0x4000, Region::Ram),
            (0x8000, Region::AboveRam),
        ] {
            assert_eq!(marks.here(true, pc, K16), Here::Outside(place), "{pc:04X}");
        }

        marks.edited();
        assert_eq!(marks.here(true, 0x7D02, K16), Here::Edited);
        marks.forget();
        assert_eq!(marks.here(true, 0x7D02, K16), Here::NoMap);
    }

    /// Every place the processor can be is said in words, and each sentence carries the facts a
    /// reader acts on: which line, which part of memory, and what to press.
    ///
    /// Pinned by those words rather than whole strings, so the phrasing can improve without this
    /// test standing in the way. And ASCII throughout but for the house dash: a desktop window
    /// draws these, and a glyph its font lacks would come out as a box. The dash is one it has,
    /// as the window's own glyph test shows.
    #[test]
    fn every_place_the_processor_can_be_is_said_in_words() {
        let cases: [(Here, u16, &[&str]); 6] = [
            (Here::Running, 0x7D02, &["running"]),
            (Here::Line(4), 0x7D02, &["paused at 7D02", "(line 4)"]),
            (
                Here::Outside(Region::Rom),
                0x0049,
                &["paused at 0049", "ROM", "not in this source"],
            ),
            (
                Here::NotLoaded,
                0x7D02,
                &["paused at 7D02", "not loaded", "Load"],
            ),
            (Here::Edited, 0x7D02, &["paused at 7D02", "edited", "Load"]),
            (Here::NoMap, 0x7D02, &["paused at 7D02", "no line", "Load"]),
        ];
        for (here, pc, words) in cases {
            let said = here.note(pc, None);
            for word in words {
                assert!(said.contains(word), "{here:?}: {said:?} lacks {word:?}");
            }
            assert!(said.chars().all(|c| c.is_ascii() || c == '—'), "{said:?}");
        }
        for place in [
            Region::Rom,
            Region::Ram,
            Region::Video,
            Region::Unmapped,
            Region::EiLatch,
            Region::Keyboard,
            Region::AboveRam,
        ] {
            let said = Here::Outside(place).note(0x1234, None);
            assert!(said.contains("not in this source"), "{said:?}");
            assert!(said.chars().all(|c| c.is_ascii() || c == '—'), "{said:?}");
        }

        // The machine's own reason goes first when it stopped itself.
        let stop = Stopped {
            cause: trs80_core::Cause::Breakpoint,
            at: 0x7D02,
            cycle: 1,
        };
        let said = Here::Line(4).note(0x7D02, Some(&stop));
        assert!(
            said.starts_with(&stop.note()) && said.ends_with("(line 4)"),
            "{said:?}"
        );
    }

    /// A stop is a new one when the machine has run since, or a build has been loaded since — even
    /// at the same address — and the same one for as long as nothing has happened.
    #[test]
    fn a_stop_is_told_apart_by_its_cycle_and_by_a_load() {
        let s = session(RamSize::K16);
        let mut marks = SourceBreaks::default();
        assert_eq!(
            marks.rest(false, 0x7D00, 100),
            None,
            "running is not a stop"
        );

        let first = marks.rest(true, 0x7D00, 100);
        assert!(first.is_some());
        assert_eq!(
            marks.rest(true, 0x7D00, 100),
            first,
            "nothing has happened, so it is the same stop"
        );
        assert_ne!(
            marks.rest(true, 0x7D00, 250),
            first,
            "the same breakpoint, hit again"
        );

        build_and_load(&s, &mut marks, LOOP);
        let loaded = marks.rest(true, 0x7D00, 100);
        assert_ne!(loaded, first, "a Load onto the address it was already at");
        assert_ne!(
            loaded.map(|r| r.to_string()),
            marks.rest(true, 0x7D00, 250).map(|r| r.to_string()),
            "and the string form tells stops apart as well"
        );
    }

    /// Every outcome of a build is said in words, and whether it went wrong is carried beside them.
    ///
    /// Pinned by the facts a reader acts on — how many errors, where it stopped or runs, why it was
    /// refused — rather than by whole sentences, so the phrasing can improve without the test in
    /// the way.
    #[test]
    fn what_a_build_did_is_said_in_words() {
        let s = session(RamSize::K16);

        let broken = built("\tLD\tA,MISSA\n\tLD\tB,MISSB\n", 0x7D00, K16);
        let said_it = said(&broken.report, Went::Compiled);
        assert!(said_it.failed && said_it.text == "2 errors", "{said_it:?}");

        let fine = built(LOOP, 0x7D00, K16);
        let said_it = said(&fine.report, Went::Compiled);
        assert!(!said_it.failed, "{said_it:?}");
        assert!(
            said_it.text.starts_with("assembled 5 bytes — "),
            "{said_it:?}"
        );

        let far = built("\tORG\t9000h\nGO:\tDEFB\t1,2,3\n\tEND\tGO\n", 0x7D00, K16);
        assert!(!far.loadable());
        let said_it = said(&far.report, Went::Refused);
        assert!(said_it.failed, "{said_it:?}");
        assert!(said_it.text.starts_with("not loaded: "), "{said_it:?}");
        assert!(said_it.text.contains("past the top"), "{said_it:?}");

        let held = load(&s, &fine, Start::AtEntry);
        let said_it = said(&fine.report, Went::Loaded(&held, Start::AtEntry));
        assert_eq!(
            said_it.text,
            "loaded 5 bytes, stopped at 7D00 — Step or Resume"
        );
        let running = Loaded {
            started: Some(0x7D00),
            ..held.clone()
        };
        let said_it = said(&fine.report, Went::Loaded(&running, Start::Run));
        assert_eq!(said_it.text, "loaded 5 bytes, running at 7D00");

        let nowhere = Loaded {
            started: None,
            ..held.clone()
        };
        let said_it = said(&fine.report, Went::Loaded(&nowhere, Start::Run));
        assert!(
            said_it.text.contains(trs80_asm::NO_ENTRY_HINT),
            "{said_it:?}"
        );
        let said_it = said(&fine.report, Went::Loaded(&nowhere, Start::Leave));
        assert_eq!(
            said_it.text, "loaded 5 bytes",
            "nothing was asked, so nothing is missing"
        );

        let lost = Loaded {
            lost: vec!["3C00-3C02".to_owned()],
            ..held
        };
        let said_it = said(&fine.report, Went::Loaded(&lost, Start::AtEntry));
        assert!(
            said_it.failed && said_it.text == "3C00-3C02 did not store",
            "{said_it:?}"
        );

        // A build with a warning says how many, after the rest.
        let warned = built(
            "\tORG\t7D00h\n\tDEFB\t1,2,3,4\n\tORG\t7D02h\n\tDEFB\t9\n",
            0x7D00,
            K16,
        );
        let said_it = said(&warned.report, Went::Compiled);
        assert!(!said_it.failed, "{said_it:?}");
        assert!(said_it.text.ends_with(", 1 warning"), "{said_it:?}");

        // The words this adds are ASCII but for the house dash, which the window's font has. A
        // refusal quotes the segment's own note, which is the
        // region's description and may carry a dash the font has; that is the note's business.
        for text in [
            said(&broken.report, Went::Compiled).text,
            said(&fine.report, Went::Compiled).text,
            said(&fine.report, Went::Loaded(&running, Start::Run)).text,
            said(&fine.report, Went::Loaded(&nowhere, Start::Run)).text,
        ] {
            assert!(text.chars().all(|c| c.is_ascii() || c == '—'), "{text:?}");
        }
    }

    /// The report's one line names the machine the way a person would, and what the build came to.
    #[test]
    fn a_report_sums_itself_up_in_one_line() {
        let b = built(LOOP, 0x7D00, K16);
        assert_eq!(
            b.report.summary(),
            "16K machine, RAM to 7FFF, origin 7D00, entry 7D00, 5 bytes"
        );
        let small = built("\tRET\n", 0x4200, K4);
        assert_eq!(
            small.report.summary(),
            "4K machine, RAM to 4FFF, origin 4200, 1 byte",
            "no END, so no entry to name"
        );
    }
}
