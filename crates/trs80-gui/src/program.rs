//! Loading a program into memory, and starting the machine at an address.
//! Free of the tab around it, so it can be called wherever the window puts it.

use super::*;

impl App {
    /// Start the program in memory at `addr`, leaving it running. What went wrong comes back
    /// in words for people.
    pub(crate) fn start_at(&mut self, addr: &str) -> Result<(), String> {
        let mut agent =
            trs80_agent::Agent::new(self.session.clone(), &self.roms).map_err(|e| e.to_string())?;
        agent
            .dispatch(trs80_agent::Request::Trs80Run(Box::new(
                trs80_agent::RunReq {
                    start: Some(addr.to_string()),
                    ms: Some(0.0),
                    echo: Some("none".into()),
                    ..Default::default()
                },
            )))
            .map_err(|e| e.for_people())?;
        self.drawn = None;
        Ok(())
    }

    /// Put a program into the machine's memory.
    ///
    /// Everything goes through the same dispatcher an agent uses, so what the window
    /// means by "load" cannot drift from what `trs80 gui --load` and `trs80_file` mean.
    /// The agent is built per action and **rooted at the file's own directory**, with
    /// the bare filename passed in: `Root` refuses absolute paths, which is all a file
    /// dialog ever returns, and rooting it here is what lets an `.asm` reach the
    /// neighbours it `INCLUDE`s — `Options::include` is only wired up when a path was
    /// given, so reading the file here and passing `source` would have failed on an
    /// include with a missing-symbol error rather than a missing file.
    ///
    /// Answers where this program starts, when it loaded and names one.
    pub(crate) fn load_program(&mut self, path: &std::path::Path) -> Option<u16> {
        let Some(kind) = trs80_host::media::program_kind(path) else {
            self.fail(format!(
                "{}: not a program this machine can load. Source is .asm or .bas; a \
                 built program is .cmd",
                path.display()
            ));
            return None;
        };
        // Only a `.bas` needs the machine running: loading one types NEW first, through the
        // keyboard, so a paused machine would swallow it. An `.asm` or a `.cmd` is written
        // straight into memory and does not care. That distinction matters now that a
        // breakpoint parks the machine — refusing everything would mean hitting a breakpoint
        // silently broke the media library, with a message about something nobody did.
        if kind == "bas" && self.session.view().paused {
            self.fail("loading BASIC types NEW first, so the machine has to be running");
            return None;
        }
        let req = trs80_agent::FileReq {
            op: "load".into(),
            kind: Some(kind.into()),
            ..Default::default()
        };
        let outcome = trs80_agent::file_at(self.session.clone(), &self.roms, path, req);
        match outcome {
            Ok(reply) => {
                // A `.asm` or a `/CMD` reports where to start, which is the next thing
                // anyone wants; a `.bas` does not, because `RUN` is how you start one.
                let entry = reply.entry();
                if let Some(entry) = entry {
                    self.run_from = format!("{entry:04X}");
                }
                self.drawn = None;
                // The body alone: the header line is for a model, and in the one-line status bar
                // it was all anyone saw.
                let mut note = reply.body_text();
                // A source that was just assembled into the machine is the source you are
                // most likely to want to read next, so it goes into the editor too. Only a
                // source: a `.cmd` has nothing to show and a `.bas` is tokenised, not text.
                if kind == "asm" {
                    match self.editor_preload(path) {
                        Err(why) => {
                            note.push_str(" — ");
                            note.push_str(&why);
                        }
                        Ok(()) => self.editor_map_as_loaded(),
                    }
                }
                self.say(note);
                entry
            }
            Err(e) => {
                self.fail(e.for_people());
                None
            }
        }
    }

    /// Jump to an address and leave the machine running there.
    ///
    /// A jump, not a call: PC is set and `halted` cleared in the same mailbox turn as
    /// the run, nothing is pushed and nothing is restored. That is what `--start` does,
    /// and it is what a game loop needs.
    pub(crate) fn run_from_address(&mut self, addr: &str) {
        match self.start_at(addr) {
            Ok(()) => self.say(format!("started at {addr}")),
            Err(why) => self.fail(why),
        }
    }
}
