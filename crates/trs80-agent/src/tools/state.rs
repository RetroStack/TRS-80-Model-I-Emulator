//! `trs80_state`: the machine's registers, devices and events, read without disturbing it.

use super::*;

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

impl Agent {
    pub(super) fn state(&mut self, r: StateReq) -> Result<Response, ToolError> {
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
            if let Some(context) = self.symbols.context(pc) {
                out.push_str(&format!("\n  at {context}"));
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
                    // The line being run, FFFF at the prompt. 40A7 beside it is the input
                    // buffer's address, which this read by mistake.
                    m.read_u16(0x40A2)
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
                    ctx.machine.video().version(),
                    ctx.machine.cursor(),
                    ctx.machine.video().wide,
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
                    ctx.machine.video().alt_charset,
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

        Ok(self.reply("", Body::Text(out)))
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
    pub(super) fn audio_summary(&mut self, ms: f64) -> String {
        let cycles = Machine::ms_to_cycles(ms);
        let segments = self.session.with(move |ctx| {
            let now = ctx.machine.cycles();
            trs80_tape::tone::segment(ctx.tape.recent(now, cycles), 8)
        });
        trs80_tape::tone::describe(&segments)
    }
}
