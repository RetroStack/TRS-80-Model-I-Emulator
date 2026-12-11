//! `trs80_debug`: breakpoints, watchpoints, stepping and tracing.

use super::*;

impl Agent {
    pub(super) fn debug(&mut self, r: DebugReq) -> Result<Response, ToolError> {
        // An address that was given but could not be read is a different mistake from one that was
        // not given, and saying "break needs an address" to somebody who wrote `03E3` sends them
        // looking for a missing argument. `parse_addr` ends by trying decimal, so a bare hex string
        // is not an address at all — which is exactly the mistake worth naming.
        let addr = parse_reg(&r.addr, "addr")?;
        let end = parse_reg(&r.end, "end")?;

        let text = match r.op.as_str() {
            "break" => {
                let a = addr.ok_or_else(|| bad("break needs an address"))?;
                // Said either way, still as a success: arming one already there is no fault.
                match self.session.with(move |ctx| ctx.machine.breakpoints.add(a)) {
                    true => format!("breakpoint at {a:04X}"),
                    false => format!("breakpoint at {a:04X} was already set"),
                }
            }
            "unbreak" => {
                let a = addr.ok_or_else(|| bad("unbreak needs an address"))?;
                // It said "removed" with nothing there.
                match self
                    .session
                    .with(move |ctx| ctx.machine.breakpoints.remove(a))
                {
                    true => format!("removed breakpoint at {a:04X}"),
                    false => format!("no breakpoint at {a:04X}"),
                }
            }
            "breaks" => self.session.with(|ctx| {
                let list = ctx.machine.breakpoints.list();
                let mut out = if list.is_empty() {
                    String::from("no breakpoints")
                } else {
                    list.iter()
                        .map(|a| format!("{a:04X}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                // The watches too, a line each: nothing listed them, so a watch armed and
                // forgotten stopped runs with no way to see why.
                for (lo, hi, write) in ctx.machine.watchpoints().list() {
                    let rw = if write { "w" } else { "r" };
                    out.push_str(&format!("\nwatch {lo:04X}-{hi:04X} {rw}"));
                }
                out
            }),
            "clear" => {
                self.session.with(|ctx| {
                    ctx.machine.breakpoints.clear();
                    ctx.machine.watchpoints_mut().clear();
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
                // Step one instruction, but run a call, a restart or a repeating block
                // instruction through to where it comes back, by the same rule as the
                // window's step over: matching the text `CALL` or `RST` left LDIR to be
                // stepped one byte at a time, and sent `RST 08h` to a byte it skips.
                // The step and the program counter it produced come back together. Two
                // turns would let the machine run between them, and this reply is
                // entirely about where the machine now is.
                let (targets, stepped_to) = self.session.with(|ctx| {
                    let pc = ctx.machine.cpu.pc;
                    match trs80_host::step_over_returns(&ctx.machine, pc) {
                        Some(backs) => (Some(backs), pc),
                        None => {
                            ctx.machine.step();
                            (None, ctx.machine.cpu.pc)
                        }
                    }
                });
                match targets {
                    Some(backs) => {
                        let t = backs[0];
                        // The outcome was discarded, so a run that hit its deadline — or
                        // a breakpoint sitting on the very PC being stepped from — still
                        // reported "stepped over to", naming an address never reached.
                        let stops = backs
                            .iter()
                            .fold(StopSet::new(), |set, &b| set.with(Stop::Pc(b)));
                        let out = self
                            .session
                            .run(RunRequest::until(stops, Machine::ms_to_cycles(5_000.0)))?;
                        let now = self.session.with(|ctx| ctx.machine.cpu.pc);
                        match out.reason {
                            StopReason::Condition(_) => format!("stepped over to {now:04X}"),
                            StopReason::Breakpoint(a) => {
                                format!("did not step over {t:04X}: stopped at breakpoint {a:04X}")
                            }
                            other => format!(
                                "did not step over {t:04X}: {} at PC={now:04X}",
                                match other {
                                    StopReason::Deadline => "ran out of time",
                                    StopReason::Halted => "executed HALT",
                                    StopReason::Paused => "the machine was paused",
                                    StopReason::Cancelled => "another caller started a run",
                                    _ => "stopped",
                                }
                            ),
                        }
                    }
                    // `step` reports the instruction it ran; this said only "stepped",
                    // so a caller lost the PC on every non-CALL.
                    None => format!("stepped to {stepped_to:04X}"),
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
                // A range that ends before it starts never fires, and "watching 7D10-7D00"
                // read as though it would.
                if b < a {
                    return Err(bad(format!(
                        "end {b:04X} comes before addr {a:04X}; give the lower address as addr"
                    )));
                }
                let write = r.write.unwrap_or(true);
                self.session.with(move |ctx| {
                    let w = ctx.machine.watchpoints_mut();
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
            // One range, as it was armed, when an address is given; every range when not. It
            // cleared every range whatever it was given.
            "unwatch" => match addr {
                Some(a) => {
                    let b = end.unwrap_or(a);
                    let write = r.write.unwrap_or(true);
                    let was = self
                        .session
                        .with(move |ctx| ctx.machine.watchpoints_mut().remove(a, b, write));
                    let what = if write { "writes" } else { "reads" };
                    if !was {
                        return Err(bad(format!(
                            "nothing watches {a:04X}-{b:04X} for {what}; `breaks` lists what does"
                        )));
                    }
                    format!("stopped watching {a:04X}-{b:04X} for {what}")
                }
                None => {
                    self.session
                        .with(|ctx| ctx.machine.watchpoints_mut().clear());
                    "watchpoints cleared".into()
                }
            },
            other => return Err(unknown("debug op", other, &DEBUG_OPS)),
        };

        Ok(self.reply("", Body::Text(text)))
    }
}
