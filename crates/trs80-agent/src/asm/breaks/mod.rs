//! The editor's source-level debugger state: which line an address belongs to, where the
//! processor is in the source, and the breakpoints marked on lines. Only the window and the
//! two phones use it; nothing here assembles or loads.

use super::*;

#[cfg(test)]
mod tests;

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

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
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
            Here::Outside(region) => return format!("{head} — {}", whereabouts(region)),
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
/// The part of memory, as the tip names it ([`crate::inspect`]), and that it is not in this
/// source. The two were copies of one table.
fn whereabouts(region: Region) -> String {
    match region {
        Region::Ram => "in RAM, but not in this source".to_owned(),
        r => format!("{}, not in this source", crate::inspect::whereabouts(r)),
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
