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
//! into `trs80-host` instead would have put it in every crate that drives a session, where
//! `trs80-mcp` and `trs80-http` reach it only through the agent's `load asm` anyway.
//!
//! # The one thing this does that the tool arm could not
//!
//! [`build`] **never fails.** A failed assembly is not an error condition in an editor, it is
//! the normal state of a file somebody is halfway through typing. So a [`Report`] carries
//! every problem with its line and column: the editors draw them as a list to click, and the
//! tool arm puts up to twenty of them into its refusal, a line each, and says how many more.

use serde::{Deserialize, Serialize};
use std::vec::Vec;
use trs80_core::{region, Region, Stopped};
use trs80_host::Session;

mod breaks;

pub use breaks::{map_note, map_state, Here, LineMap, MapState, Rest, SourceBreaks};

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
pub(crate) mod tests;
