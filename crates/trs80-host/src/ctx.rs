//! The machine as the runner keeps it: the core machine and everything the host adds around
//! it, which every job is handed.

use super::*;

/// Everything the machine thread owns.
pub struct Ctx {
    pub machine: Machine,
    pub pacer: Pacer,
    pub checkpoints: BTreeMap<String, Snapshot>,
    /// Drained into here each slice so a front-end can collect them without racing.
    pub events: Vec<MachineEvent>,
    /// Decks, the record arm, and the rolling capture of cassette-port output.
    pub tape: TapeHost,
    /// The four drives: which file is in each, and what happens to what is written.
    pub disk: DiskHost,
    /// What the RS-232 card is plugged into, and the record of what went over it.
    pub serial: SerialHost,
    /// Everything printed, kept apart from the event queue so other events cannot push it out.
    pub printer: printer::PrinterHost,
    /// Events lost before anything read them, in the core's queue or in [`Ctx::events`].
    pub events_dropped: u64,
    /// Live sound, if a front-end installed a device. Absent means silent — the
    /// capture above still runs, so an agent can ask what was played either way.
    pub audio: Option<AudioBridge>,
    resume_speed: Speed,
    /// While a turbo run has the machine flat out, the speed it took over from, which is the
    /// one it goes back to afterwards. A speed chosen during the run replaces it, so the end of
    /// the run cannot throw that choice away.
    overriding: Option<Speed>,
    /// The stop the machine decided on for itself, held until something lets it go.
    ///
    /// Not cleared by [`pause`](Self::pause) — the auto-pause *is* what sets it, so clearing
    /// it there would erase the news as it arrived. The rule is: a stop is news until the
    /// machine is let go again.
    pub(crate) last_stop: Option<trs80_core::debug::Stopped>,
    /// The breakpoints armed for one hit by a step over: each address, and whether somebody had
    /// already put one there — so taking it away afterwards does not take theirs. Usually one;
    /// two for an `RST 08h`, which can come back to either.
    pub(crate) once: Vec<(u16, bool)>,
}

impl Ctx {
    /// A fresh context around `machine`, set to run at `speed`: what the runner starts with.
    pub(crate) fn new(machine: Machine, speed: Speed) -> Ctx {
        let cycles = machine.cycles();
        Ctx {
            machine,
            pacer: Pacer::new(speed, cycles),
            checkpoints: BTreeMap::new(),
            events: Vec::new(),
            tape: TapeHost::default(),
            disk: DiskHost::default(),
            serial: SerialHost::default(),
            printer: crate::printer::PrinterHost::default(),
            events_dropped: 0,
            audio: None,
            resume_speed: if speed == Speed::Paused {
                Speed::AUTHENTIC
            } else {
                speed
            },
            overriding: None,
            last_stop: None,
            once: Vec::new(),
        }
    }

    pub fn speed(&self) -> Speed {
        self.pacer.speed()
    }

    /// The speed the person chose, which is what a front end should save: through a pause, a
    /// stop or a turbo run's override, the speed the machine goes back to, where
    /// [`speed`](Self::speed) is the one running now.
    pub fn chosen_speed(&self) -> Speed {
        match self.overriding {
            Some(setting) if setting != Speed::Paused => setting,
            Some(_) => self.resume_speed,
            None if self.pacer.speed() == Speed::Paused => self.resume_speed,
            None => self.pacer.speed(),
        }
    }

    pub fn set_speed(&mut self, s: Speed) {
        // A turbo run in progress keeps the machine flat out; a speed chosen meanwhile is
        // where it goes when the run ends. A pause is not deferred: it ends the run.
        if s != Speed::Paused && self.overriding.is_some() {
            self.overriding = Some(s);
            self.resume_speed = s;
            self.last_stop = None;
            return;
        }
        if s == Speed::Paused {
            if let Some(setting) = self.overriding.take() {
                // A run that began on a paused machine took over from `Paused`, which is no
                // speed to resume at; Resume keeps what it had.
                if setting != Speed::Paused {
                    self.resume_speed = setting;
                }
            }
        }
        let c = self.machine.cycles();
        self.pacer.set_speed(s, c);
        if s != Speed::Paused {
            self.resume_speed = s;
            // Letting the machine go is what makes a stop old news. Anything that stopped it
            // has been read by now or never will be, and leaving the record in place would
            // have a front end still reporting a breakpoint while the program ran on.
            self.last_stop = None;
        }
    }

    /// Take back a step-over's one-shot breakpoints, except where somebody had already put one.
    pub(crate) fn cancel_once(&mut self) {
        for (at, was) in std::mem::take(&mut self.once) {
            if !was {
                self.machine.breakpoints.remove(at);
            }
        }
    }

    /// Change speed for the duration of one run, without changing what Resume will do.
    ///
    /// A turbo run overrides the speed and puts it back afterwards. Going through
    /// [`set_speed`](Self::set_speed) for that made the override the speed to resume at — and
    /// since putting `Speed::Paused` back does not update it, a run taken while the machine
    /// was paused left `resume_speed` at `Unthrottled`, so the next Resume ran the machine
    /// flat out instead of at the speed the person had chosen.
    pub(crate) fn override_speed(&mut self, s: Speed) {
        self.overriding = Some(self.pacer.speed());
        let c = self.machine.cycles();
        self.pacer.set_speed(s, c);
    }

    /// End a run's override: back to the speed it took over from, or to the one chosen while
    /// it ran. Nothing to do if a pause ended the override first.
    pub(crate) fn end_override(&mut self) {
        if let Some(s) = self.overriding.take() {
            let c = self.machine.cycles();
            self.pacer.set_speed(s, c);
        }
    }

    pub fn pause(&mut self) {
        if self.pacer.speed() != Speed::Paused {
            // Under a turbo run's override the speed to come back to is the setting, not the
            // flat out the run asked for.
            match self.overriding {
                Some(Speed::Paused) => {}
                Some(setting) => self.resume_speed = setting,
                None => self.resume_speed = self.pacer.speed(),
            }
            self.set_speed(Speed::Paused);
        }
    }

    pub fn resume(&mut self) {
        // A turbo run that began on a paused machine would pause it again when it ends; a
        // Resume meanwhile means it should not.
        if self.overriding == Some(Speed::Paused) {
            self.overriding = Some(self.resume_speed);
            self.last_stop = None;
            return;
        }
        if self.pacer.speed() == Speed::Paused {
            let s = self.resume_speed;
            self.set_speed(s);
        }
    }

    pub fn take_events(&mut self) -> Vec<MachineEvent> {
        std::mem::take(&mut self.events)
    }

    /// Install (or replace) a live audio device. `None` silences playback; the
    /// capture buffer keeps running either way, so a summary is always available.
    pub fn set_audio(&mut self, sink: Option<Box<dyn AudioSink>>) {
        self.audio = sink.map(AudioBridge::new);
    }

    pub fn set_muted(&mut self, muted: bool) {
        if let Some(a) = &mut self.audio {
            a.muted = muted;
        }
    }
}
