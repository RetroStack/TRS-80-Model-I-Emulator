//! What a run is told to stop at, why it stopped, and what it came back with.

use super::*;

/// A condition that ends a run early.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Stop {
    /// Program counter reaches an address.
    Pc(u16),
    /// The CPU executes `HALT`.
    Halted,
    /// Video RAM differs from the given version.
    ScreenChanged { since: u64 },
    /// The decoded text of a region contains a substring.
    ScreenContains { rect: CellRect, needle: String },
    /// The machine has finished what it was doing and is waiting for a keystroke.
    ///
    /// Two signals together, because neither alone is reliable: video RAM has been
    /// untouched for `quiet_cycles`, *and* the ROM is polling the key matrix at the
    /// rate its tight input loop polls at. Measured on this ROM, the input loop reads
    /// the matrix once every ~112 T-states while a running BASIC program manages one
    /// read per ~850, so the two are eight times apart and easy to tell apart. The
    /// screen alone would call a long silent computation idle; the polling alone
    /// would be fooled by a program that prints while it waits.
    Idle { quiet_cycles: u64 },
    /// The key matrix has been read this many times since the run began.
    KeyboardPolled { times: u64 },
    /// A memory location holds a value.
    MemEquals { addr: u16, value: u8 },
    /// Any armed memory watchpoint fires.
    Watchpoint,
    /// Every scheduled input has been delivered.
    InputDrained,
}

#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct StopSet {
    pub stops: Vec<Stop>,
}

impl StopSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(mut self, s: Stop) -> Self {
        self.stops.push(s);
        self
    }

    pub(super) fn wants_halt(&self) -> bool {
        self.stops.iter().any(|s| matches!(s, Stop::Halted))
    }

    pub(super) fn wants_watchpoint(&self) -> bool {
        self.stops.iter().any(|s| matches!(s, Stop::Watchpoint))
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum StopReason {
    /// The cycle deadline was reached without any condition matching.
    Deadline,
    /// A [`Stop`] matched; the index is into the [`StopSet`].
    Condition(usize),
    Breakpoint(u16),
    Watchpoint(WatchHit),
    Halted,
    /// The machine was paused before the run reached its end: someone pressed Pause, or the
    /// app went to the background. Never returned by the machine itself; a host that runs it
    /// a slice at a time ends a run with it, rather than leave the run waiting on a machine
    /// that is not going anywhere.
    Paused,
    /// Another caller asked for a run before this one ended, and one run goes at a time. Never
    /// returned by the machine itself; a host that takes runs from more than one caller ends
    /// the earlier run with it, so its caller is not told it ran out of time.
    Cancelled,
}

impl StopReason {
    /// The durable record this reason deserves, if any.
    ///
    /// `Deadline` is a slice ending, and `Condition` belongs to whoever asked for it. `Halted`
    /// is deliberately not here either: a processor sitting in `HALT` waiting for the real-time
    /// clock is a machine working correctly, `halted` is already published, and holding the
    /// machine for it would change what `until:"halt"` means for every existing caller.
    pub fn cause(&self) -> Option<crate::debug::Cause> {
        match self {
            StopReason::Breakpoint(_) => Some(crate::debug::Cause::Breakpoint),
            StopReason::Watchpoint(h) => Some(crate::debug::Cause::Watchpoint(*h)),
            StopReason::Deadline
            | StopReason::Condition(_)
            | StopReason::Halted
            | StopReason::Paused
            | StopReason::Cancelled => None,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RunOutcome {
    pub reason: StopReason,
    pub cycles_run: u64,
    pub cycles: u64,
}
