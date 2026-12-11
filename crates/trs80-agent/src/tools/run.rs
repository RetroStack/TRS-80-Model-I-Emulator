//! `trs80_run` and its `call`: running the machine until something happens, and calling a
//! routine as a subroutine and putting the machine back.

use super::*;

/// Where a called routine returns to.
///
/// The address is in the memory-mapped I/O hole, which decodes to `FF` and which no
/// real code ever executes from, so stopping on it cannot collide with the ROM, with
/// BASIC, or with the routine under test. Nothing is ever fetched from it either: the
/// stop is evaluated at the instruction boundary *before* execution, so what the
/// address reads as does not matter.
const CALL_RETURN: u16 = 0x3000;

/// The budget for a run or call: the tighter of `ms` and `timeout_ms`, either alone, or the
/// default. `timeout_ms` is documented as always applied, so `ms` never lifts it.
fn budget_ms(ms: Option<f64>, timeout_ms: Option<f64>) -> f64 {
    match (ms, timeout_ms) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) | (None, Some(a)) => a,
        (None, None) => DEFAULT_TIMEOUT_MS,
    }
}

impl Agent {
    pub(super) fn run(&mut self, r: RunReq) -> Result<Response, ToolError> {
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
            return Ok(self.reply("", Body::Empty));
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
                    quiet_cycles: IDLE_QUIET,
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
        Ok(self.reply(&note, body))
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
    pub(super) fn call(&mut self, r: &RunReq) -> Result<Response, ToolError> {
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
        Ok(self.reply(note, Body::Text(text)))
    }
}
