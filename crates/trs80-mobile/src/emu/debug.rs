//! The debugger, on its own and in the editor: disassembly, memory, the registers, stepping and the
//! marks on source lines.

use super::*;

/// The byte offset of the character that starts `at` UTF-16 units into `s`, if one does.
pub(super) fn byte_at_utf16(s: &str, at: usize) -> Option<usize> {
    let mut units = 0;
    for (byte, c) in s.char_indices() {
        if units == at {
            return Some(byte);
        }
        if units > at {
            return None;
        }
        units += c.len_utf16();
    }
    None
}

/// How long `s` is in UTF-16 units.
pub(super) fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// The readout's groups, each cell with what a screen reader says for it, from the host: the apps
/// add ", changed" while it is lit.
pub(super) fn groups_json(regs: &trs80_core::Registers) -> serde_json::Value {
    trs80_host::readout::groups(regs)
        .iter()
        .map(|g| {
            let cells: Vec<serde_json::Value> = g
                .cells
                .iter()
                .map(|c| {
                    serde_json::json!({
                        "key": c.key,
                        "name": c.name,
                        "value": c.value,
                        "set": c.set,
                        "spoken": c.spoken(g.title),
                    })
                })
                .collect();
            serde_json::json!({ "title": g.title, "cells": cells })
        })
        .collect()
}

impl Emu {
    /// A window of disassembly starting at an address.
    pub fn disassemble(&self, at: u16, lines: usize) -> String {
        self.ask(trs80_agent::Request::Trs80Mem(trs80_agent::MemReq {
            addr: format!("0x{at:04X}"),
            // Three bytes an instruction is the Z80's average; the disassembler stops at
            // the byte count, so this over-asks slightly and the caller takes what it
            // wants. Asking for exactly `lines` bytes would return a third of the window.
            len: Some((lines * 3).min(u16::MAX as usize) as u16),
            format: Some("disasm".into()),
            ..Default::default()
        }))
    }

    /// One agent request, with its error rendered the same way as its answer.
    ///
    /// The debugger panels show whatever comes back, and a failure that arrived as an
    /// empty string would look like a machine with no registers rather than a mistake. The
    /// body alone, without the header line meant for a model; a failure is its own sentence.
    pub(super) fn ask(&self, req: trs80_agent::Request) -> String {
        let mut agent = match trs80_agent::Agent::new(self.session.clone(), &self.roms) {
            Ok(a) => a,
            Err(e) => return e.to_string(),
        };
        match agent.dispatch(req) {
            Ok(r) => r.body_text(),
            Err(e) => e.to_string(),
        }
    }

    /// One instruction, and stay stopped.
    ///
    /// Through the session's own verb, which pauses first — so a step pressed while the machine
    /// runs stops it rather than nudging a running machine — and which forgets the last stop, so
    /// a breakpoint note does not outlive the step away from it.
    pub fn step(&mut self) {
        self.asked(true);
        self.session.step();
    }

    /// One line: a call, a restart or a block move runs to the instruction after it.
    ///
    /// Without it, stepping a program that calls the ROM to print a character dives into the ROM
    /// for thousands of instructions, far from any line of the source. The machine may run while
    /// it does, so this asks for nothing on the app's behalf and leaves the status row to the
    /// machine.
    pub fn step_over(&mut self) {
        self.session.step_over();
    }

    /// The editor's buffer changed. `new_document` is a different file altogether.
    ///
    /// An edit makes the map stale — its line numbers may no longer describe the buffer — and a
    /// different document makes the marks meaningless, because line 40 of this file is not line 40
    /// of the last one. Only the app sees either happen, so it says so.
    ///
    /// A different document also ends the chat's undo: the model's edits were to the last one, and
    /// Undo AI edit put its old text into this one, for the next Save to write over this file.
    pub fn edited(&mut self, new_document: bool) {
        if new_document {
            self.breaks.forget();
            self.chat_edited();
        } else {
            self.breaks.edited();
        }
    }

    /// A tap on a line number: set a breakpoint there, or take one away. Answers the line that
    /// changed, which is the next line that emits anything when the tap was on one that does not.
    pub fn toggle_break(&mut self, line: u32) -> u32 {
        self.breaks.toggle(line.max(1), &self.session)
    }

    /// Everything the editor draws while debugging, as JSON.
    ///
    /// One crossing for the whole strip — the marks, the line to highlight, why the machine
    /// stopped, the registers and the watches — asked for while the editor is open, rather than
    /// a call per item on a panel that refreshes as the machine runs.
    /// What the debugger says beyond the registers: a halted processor, which looks like a
    /// hung emulator, and audio frames dropped, which is what crackling is. Both apps read the
    /// two every frame and showed neither.
    pub(super) fn condition(halted: bool, dropped: u64) -> Option<String> {
        let mut said = Vec::new();
        if halted {
            said.push("HALTED: the CPU waits for an interrupt, or for RESET".to_string());
        }
        if dropped > 0 {
            said.push(format!(
                "{dropped} audio frame{} dropped: normal above 1x, but climbing at 1x means the \
                 sound is not being fed fast enough",
                if dropped == 1 { "" } else { "s" }
            ));
        }
        (!said.is_empty()).then(|| said.join("; "))
    }

    /// What the editor draws while debugging, as JSON:
    /// - `paused`, `pc`, and `sp` and `hl` for the memory browser to go to;
    /// - `stopped`: why it stopped when it stopped itself, at a breakpoint or a watchpoint, or
    ///   null;
    /// - `line`: the source line the processor is on, while it is stopped in this source, or
    ///   null;
    /// - `place`: why it stopped or where it is, in words, or why no line is marked;
    /// - `rest`: which stop this is, so a view follows each one once, or null while running;
    /// - `breaks`: the breakpoints, as source lines; `live` whether the marks can be trusted,
    ///   and `note` why not when they cannot;
    /// - `condition`: a halted processor or dropped audio frames, in words, or null;
    /// - `groups`: the registers as named groups, for pills, and `flash`: `stop`, `changed` and
    ///   `ms`, which of them the last stop changed and for how long they are lit;
    /// - `watches`: each armed range, `{"lo", "hi", "write"}`.
    pub fn debug_json(&self) -> String {
        // Read once and used for everything below, so no field describes a running machine while
        // another describes a stopped one — which the grace on `paused` would otherwise allow.
        let paused = self.status().paused;
        let v = self.view();
        let state = self.breaks.state();
        let mut flash = self.flash.lock().unwrap_or_else(|e| e.into_inner());
        flash.see(&v.regs, v.paused);
        let here = self.breaks.here(paused, v.pc, v.config.ram.top());
        let watches: Vec<serde_json::Value> = v
            .watches
            .iter()
            .map(|&(lo, hi, write)| serde_json::json!({ "lo": lo, "hi": hi, "write": write }))
            .collect();
        serde_json::json!({
            "paused": paused,
            "pc": v.pc,
            // The two other places a memory browser is asked to go: the top of the stack, and
            // where HL points.
            "sp": v.regs.sp,
            "hl": v.regs.hl,
            // Why it stopped, when it stopped itself: a breakpoint or a watchpoint. Null for a
            // machine that is running, or that somebody paused.
            "stopped": v.stopped.filter(|_| paused).map(|s| s.note()),
            // The line the processor is on — only while it is stopped, and only when this source
            // is what is in the machine. The band, Show PC and the follow all use this one.
            "line": here.line(),
            // What to say beside the controls: why it stopped or where it is, and — when no line
            // is marked — why not. The same sentence every front end shows.
            "place": here.note(v.pc, v.stopped.as_ref()),
            // Which stop this is, so a view can follow each one once — a repeat hit at the same
            // address and a second Load are new ones. Null while running.
            "rest": self.breaks.rest(paused, v.pc, v.cycles).map(|r| r.to_string()),
            "breaks": self.breaks.lines().collect::<Vec<u32>>(),
            // Whether the marks can be trusted, and if not, one sentence saying why.
            "live": state == MapState::Live,
            "note": trs80_agent::asm::map_note(state),
            // A halted processor and dropped audio frames, in words, or null: see `condition`.
            "condition": Self::condition(v.halted, self.audio_dropped()),
            // The same registers as named groups, for a readout drawn as pills, and which of them
            // the last stop changed: lit for `ms` from when `stop` first moves on.
            "groups": groups_json(&v.regs),
            "flash": {
                "stop": flash.stop(),
                "changed": flash.changed(),
                "ms": trs80_host::readout::FLASH_MS,
            },
            "watches": watches,
        })
        .to_string()
    }

    /// What the word at a place in the source holds, for the bubble a tap shows: JSON
    /// `{"start", "len", "text"}`, or `null` when the word holds nothing worth saying.
    ///
    /// Places are counted in UTF-16 units, both ways, because that is how both phones' text views
    /// count. It takes the whole buffer, because a local label belongs to the label above it. One
    /// round trip to the machine, for whatever memory the word points at.
    pub fn inspect(&self, source: &str, at: usize) -> String {
        let Some(byte_at) = byte_at_utf16(source, at) else {
            return "null".to_string();
        };
        let v = self.view();
        let (regs, ram_top) = (v.regs, v.config.ram.top());
        let stale = self.breaks.state() == MapState::SourceChanged;
        let (names, text) = (self.names.clone(), source.to_owned());
        let tip = self.session.with(move |c| {
            inspect::at(&text, byte_at, &names, stale, &regs, ram_top, |a| {
                c.machine.peek(a)
            })
        });
        match tip {
            Some(t) => serde_json::json!({
                "start": utf16_len(&source[..t.start]),
                "len": utf16_len(&source[t.start..t.start + t.len]),
                "text": t.text,
            })
            .to_string(),
            None => "null".to_string(),
        }
    }

    /// Watch a range for writes or reads, or stop watching it.
    ///
    /// The machine stops on the instruction after the one that touched it. Watches live in the
    /// machine's snapshot where breakpoints do not, so loading a saved state replaces them.
    pub fn watch(&self, lo: u16, hi: u16, write: bool, on: bool) {
        self.session.watch(lo.min(hi), lo.max(hi), write, on);
    }

    /// A page of memory for the browser, with what the bytes at `cursor` read as.
    ///
    /// The paging, the character column and the value readings are all `browse`'s, so this shows
    /// the same bytes the same way as every other front end — and the character column is the
    /// machine's own set, so a block-graphics byte shows as the shape the screen would draw.
    pub fn memory(&self, at: u16, rows: u16, width: u16, cursor: u16) -> String {
        let ram_top = self.view().config.ram.top();
        let (rows, width) = (rows.clamp(1, 64), width.clamp(1, 32));
        let page = self.session.with(move |c| {
            let mut page = browse::page(at, rows, width, ram_top, |a| c.machine.peek(a));
            page.values = browse::values(cursor, ram_top, |a| c.machine.peek(a));
            page
        });
        serde_json::to_string(&page)
            .unwrap_or_else(|e| serde_json::json!({ "error": e.to_string() }).to_string())
    }

    /// The next place `needle` appears at or after `from`, wrapping once. `None` when nowhere.
    ///
    /// One syntax for every front end: `3E 05` is bytes, `"SCORE"` in quotes is text in the
    /// machine's character set, `=7D00` is a 16-bit word stored the way the processor stores it.
    pub fn find(&self, needle: &str, from: u16) -> Result<Option<u16>, String> {
        let needle = browse::Needle::parse(needle).ok_or_else(|| {
            format!("cannot look for {needle:?}: write bytes as 3E 05, text as \"SCORE\", or a word as =7D00")
        })?;
        Ok(self
            .session
            .with(move |c| browse::find_next(&needle, from, |a| c.machine.peek(a))))
    }

    /// Stop the machine. With a call of the chat's under way on it, the machine stops once that
    /// call is done, and this does not wait for it: a machine that went from under a call would
    /// take the app down with it.
    pub fn shutdown(mut self) {
        match self.chat.take() {
            Some(mut chat) => {
                let session = self.session.clone();
                chat.retire(Box::new(move || session.shutdown()));
            }
            None => self.session.shutdown(),
        }
    }
}
