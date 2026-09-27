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
use trs80_core::{region, Region};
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
    pub value: u16,
    /// Whether this names an address rather than a constant, so a disassembler can label it.
    pub is_address: bool,
    pub refs: u32,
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
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct LineMap {
    /// Ascending by line, as the assembler reports it.
    rows: Vec<LineAddr>,
    /// The same rows ordered by address: `(pc, end, line)`, `end` exclusive.
    ///
    /// A second ordering rather than a search over the first, for the reason above. On an
    /// overlap — a source that `ORG`s backwards over itself, which the assembler warns about
    /// rather than refusing — the **later** line wins, because that is the one whose bytes are
    /// actually in memory.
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
            .map(|r| (r.pc, r.pc.saturating_add(r.len), r.line))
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
            .rfind(|&&(pc, end, _)| addr >= pc && addr < end)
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
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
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
        MapState::NotLoaded => "compiled but not loaded - these addresses hold something else",
        MapState::SourceChanged => "edited since compiling - the line numbers no longer match",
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
    pub more_symbols: u32,
    pub line_addr: Vec<LineAddr>,
}

impl Report {
    /// Whether anything would fail to store, which is separate from whether it assembled.
    pub fn all_lands(&self) -> bool {
        self.segments.iter().all(|s| s.lands)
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
}

impl Built {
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
            let more_symbols = rows.len().saturating_sub(MAX_SYMBOLS) as u32;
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
                            value: s.value as u16,
                            is_address: s.is_address,
                            refs: s.refs,
                        })
                        .collect(),
                    more_symbols,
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
                    more_symbols: 0,
                    line_addr: Vec::new(),
                },
                image: None,
                symbols: Vec::new(),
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
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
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

    let mut wrote = 0u32;
    let mut lost: Vec<String> = Vec::new();
    for seg in &image.segments {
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

    // Only jump if all of it arrived. Starting a program that is missing a piece is a way to
    // turn a clear error message into a hung machine.
    let started = match (start, image.entry, lost.is_empty()) {
        // A jump, not a call: nothing pushed and nothing to return to, which is what a freshly
        // loaded program wants. The same thing `trs80_run`'s `start` does.
        (Start::Run, Some(at), true) => {
            session.with(move |ctx| ctx.machine.cpu.pc = at);
            Some(at)
        }
        // The same jump, and then held there. Paused inside the one mailbox turn that moved the
        // program counter, so no instruction can run between the two.
        (Start::AtEntry, Some(at), true) => {
            session.with(move |ctx| {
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

    /// The map crosses a boundary, because both phones decode it rather than reimplement it.
    #[test]
    fn the_map_round_trips_as_json() {
        let map = map_of("\tORG\t7D00h\n\tLD\tHL,1234h\n\tINC\tA\n");
        let json = serde_json::to_string(&map).expect("serialises");
        let back: LineMap = serde_json::from_str(&json).expect("and comes back");
        assert_eq!(back, map);
        assert_eq!(
            back.line_at(0x7D01),
            Some(2),
            "and still answers after the trip"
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

    /// A build that does land, lands — and `run` sends the machine to its entry point.
    #[test]
    fn a_program_that_fits_is_written_and_started() {
        let s = session(RamSize::K16);
        let b = built("\tORG\t7D00h\nGO:\tDEFB\t0C9h\n\tEND\tGO\n", 0x7D00, K16);
        assert!(b.loadable(), "{:?}", b.report.segments);

        let loaded = load(&s, &b, Start::Run);
        assert!(loaded.lost.is_empty(), "{:?}", loaded.lost);
        assert_eq!(loaded.entry, Some(0x7D00));
        assert_eq!(loaded.started, Some(0x7D00));
        assert_eq!(s.with(|c| c.machine.cpu.pc), 0x7D00);
        assert_eq!(s.with(|c| c.machine.peek(0x7D00)), 0xC9);

        // The labels came out too, so a disassembly around it reads properly.
        assert!(labels(&b).contains(&(0x7D00u16, "GO".to_string())));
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
}
