//! `trs80_key`: typing, and waiting for the machine to settle afterwards.

use super::*;

impl Agent {
    pub(super) fn key(&mut self, r: KeyReq) -> Result<Response, ToolError> {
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
                    .map(|n| {
                        Key::from_name(n).ok_or_else(|| {
                            bad(format!(
                                "unknown key {n:?}; use a single character, or one of: {}",
                                Key::NAMES.join(", ")
                            ))
                        })
                    })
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

        let timeout = Machine::ms_to_cycles(r.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS));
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

        // ...then wait for the machine to react, if asked. A wait that ran out of time
        // says so in the header, as `trs80_run`'s does: it used to come back the same way
        // as one that found what it was waiting for.
        let waited = match r.settle.as_deref().unwrap_or("idle") {
            "none" => Waited::Found,
            // The literal reading: stop the moment the text is anywhere on screen.
            // Rarely what you want after typing, because the text you are waiting for
            // is usually already up there from last time.
            "text" => {
                let needle = r
                    .until_text
                    .clone()
                    .ok_or_else(|| bad("settle:\"text\" needs until_text"))?;
                let out = self.session.run(RunRequest::until(
                    StopSet::new().with(Stop::ScreenContains {
                        rect: CellRect::FULL,
                        needle,
                    }),
                    timeout,
                ))?;
                Waited::of(&out.reason)
            }
            // The default: wait until the machine is back at its input loop, and if
            // `until_text` was given, until the text is showing *as well*.
            //
            // The two conditions have to be ANDed, not raced. `RUN` with
            // until_text "READY" is the motivating case: BASIC's sign-on READY is
            // still on screen from the boot, so an OR would match instantly and
            // report a program that had barely started.
            "idle" => self.settle_idle(r.until_text.as_deref(), timeout)?,
            other => return Err(unknown("settle", other, &SETTLE)),
        };

        let body = self.echo(r.echo.as_deref().unwrap_or("tail"))?;
        Ok(self.reply(waited.note(), body))
    }

    /// Run until the machine is idle, and — if a needle was given — until that text
    /// is on screen too. Retries because "idle" can be reached more than once: BASIC
    /// pauses at the input loop between the lines of a multi-statement command.
    ///
    /// Says whether it got there, ran out of `timeout` first, or was cut short by another
    /// caller's run.
    pub(super) fn settle_idle(
        &mut self,
        needle: Option<&str>,
        timeout: u64,
    ) -> Result<Waited, ToolError> {
        let idle = StopSet::new().with(Stop::Idle {
            quiet_cycles: IDLE_QUIET,
        });
        let mut budget = timeout;
        loop {
            let out = self.session.run(RunRequest::until(idle.clone(), budget))?;
            let waited = Waited::of(&out.reason);
            let Some(text) = needle else {
                return Ok(waited);
            };
            if let Waited::Cancelled = waited {
                return Ok(waited);
            }
            let found = self.session.with({
                let text = text.to_string();
                move |ctx| {
                    ctx.machine
                        .text(CellRect::FULL, TextEncoding::Ascii, false)
                        .contains(&text)
                }
            });
            if found {
                return Ok(Waited::Found);
            }
            budget = budget.saturating_sub(out.cycles_run.max(1));
            if budget == 0 {
                return Ok(Waited::OutOfTime);
            }
        }
    }

    /// The screen fragment returned alongside a mutating call.
    pub(super) fn echo(&mut self, mode: &str) -> Result<Body, ToolError> {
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
                // Trimmed, as a screen read is by default: the derived `Default` says false,
                // where the wire's default says true.
                self.screen(ScreenReq {
                    since,
                    trim: true,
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
            other => Err(unknown("echo", other, &ECHO)),
        }
    }
}
