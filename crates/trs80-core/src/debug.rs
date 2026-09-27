//! Breakpoints, memory watchpoints and the execution trace — the debugger's half
//! of the machine.

use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Execution breakpoints, held as a bitmap over the whole address space.
///
/// 8 KB buys a single bit test per instruction, which is what makes it affordable to
/// leave breakpoints armed while running at a hundred times real speed.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Breakpoints {
    #[serde(with = "crate::serde_u64_array")]
    bits: [u64; 1024],
    count: usize,
}

impl Default for Breakpoints {
    fn default() -> Self {
        Breakpoints {
            bits: [0; 1024],
            count: 0,
        }
    }
}

impl core::fmt::Debug for Breakpoints {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Breakpoints({} set)", self.count)
    }
}

impl Breakpoints {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    #[inline]
    pub fn contains(&self, addr: u16) -> bool {
        self.bits[addr as usize >> 6] & (1 << (addr & 63)) != 0
    }

    pub fn add(&mut self, addr: u16) -> bool {
        if self.contains(addr) {
            return false;
        }
        self.bits[addr as usize >> 6] |= 1 << (addr & 63);
        self.count += 1;
        true
    }

    pub fn remove(&mut self, addr: u16) -> bool {
        if !self.contains(addr) {
            return false;
        }
        self.bits[addr as usize >> 6] &= !(1 << (addr & 63));
        self.count -= 1;
        true
    }

    pub fn clear(&mut self) {
        self.bits = [0; 1024];
        self.count = 0;
    }

    /// Arm it if it is not, disarm it if it is; answers whether it is armed now.
    ///
    /// The gutter's only verb. Three front ends would otherwise each decide whether a click
    /// adds or removes, and one of them would get it wrong.
    pub fn toggle(&mut self, addr: u16) -> bool {
        if self.contains(addr) {
            self.remove(addr);
            false
        } else {
            self.add(addr);
            true
        }
    }

    pub fn count(&self) -> usize {
        self.count
    }

    /// Every armed address, ascending.
    ///
    /// Skips whole empty words, so a machine with two breakpoints costs 1,024 word tests
    /// rather than 65,536 bit tests. That matters because a UI asks once a frame: [`list`]
    /// walked every address in the space, which is fine once and not sixty times a second.
    ///
    /// [`list`]: Self::list
    pub fn iter(&self) -> impl Iterator<Item = u16> + '_ {
        self.bits.iter().enumerate().flat_map(|(w, &word)| {
            let mut rest = word;
            core::iter::from_fn(move || {
                if rest == 0 {
                    return None;
                }
                let bit = rest.trailing_zeros();
                rest &= rest - 1;
                Some((w * 64 + bit as usize) as u16)
            })
        })
    }

    pub fn list(&self) -> Vec<u16> {
        (0..=u16::MAX).filter(|&a| self.contains(a)).collect()
    }
}

/// One entry in the execution trace.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct TraceEntry {
    pub cycle: u64,
    pub pc: u16,
    pub sp: u16,
    pub af: u16,
    pub bc: u16,
    pub de: u16,
    pub hl: u16,
}

/// A fixed-capacity ring of recently executed instructions.
///
/// Disabled by default: recording costs a push per instruction, which is real money
/// in a loop that runs at hundreds of megahertz.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Trace {
    entries: Vec<TraceEntry>,
    capacity: usize,
    next: usize,
    wrapped: bool,
}

impl Trace {
    pub fn with_capacity(capacity: usize) -> Self {
        Trace {
            entries: Vec::with_capacity(capacity),
            capacity,
            next: 0,
            wrapped: false,
        }
    }

    #[inline]
    pub fn enabled(&self) -> bool {
        self.capacity > 0
    }

    pub fn disable(&mut self) {
        self.capacity = 0;
        self.entries.clear();
        self.next = 0;
        self.wrapped = false;
    }

    #[inline]
    pub fn push(&mut self, e: TraceEntry) {
        if self.capacity == 0 {
            return;
        }
        if self.entries.len() < self.capacity {
            self.entries.push(e);
            self.next = self.entries.len() % self.capacity;
        } else {
            self.entries[self.next] = e;
            self.next = (self.next + 1) % self.capacity;
            self.wrapped = true;
        }
    }

    /// Entries oldest first.
    pub fn iter(&self) -> impl Iterator<Item = &TraceEntry> {
        let (a, b) = if self.wrapped {
            self.entries.split_at(self.next)
        } else {
            self.entries.split_at(0)
        };
        b.iter().chain(a.iter())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breakpoints_round_trip() {
        let mut bp = Breakpoints::new();
        assert!(bp.is_empty());
        assert!(bp.add(0x03E3));
        assert!(!bp.add(0x03E3), "adding twice is a no-op");
        assert!(bp.contains(0x03E3));
        assert!(!bp.contains(0x03E4));
        assert!(bp.add(0xFFFF));
        assert_eq!(bp.list(), [0x03E3, 0xFFFF]);
        assert!(bp.remove(0x03E3));
        assert!(!bp.contains(0x03E3));
        bp.clear();
        assert!(bp.is_empty());
    }

    #[test]
    fn trace_keeps_the_most_recent_entries_in_order() {
        let mut t = Trace::with_capacity(3);
        for pc in 0..5u16 {
            t.push(TraceEntry {
                cycle: pc as u64,
                pc,
                sp: 0,
                af: 0,
                bc: 0,
                de: 0,
                hl: 0,
            });
        }
        let pcs: Vec<u16> = t.iter().map(|e| e.pc).collect();
        assert_eq!(pcs, [2, 3, 4]);
    }

    #[test]
    fn a_disabled_trace_records_nothing() {
        let mut t = Trace::default();
        assert!(!t.enabled());
        t.push(TraceEntry {
            cycle: 0,
            pc: 1,
            sp: 0,
            af: 0,
            bc: 0,
            de: 0,
            hl: 0,
        });
        assert!(t.is_empty());
    }
}

/// Why the machine came to rest, and where.
///
/// Distinct from [`StopReason`](crate::StopReason), which is one run's answer to its own
/// caller and is gone the moment that caller has read it. This is the durable record a front
/// end reads at its leisure: the machine is *held* here until something lets it go.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Stopped {
    pub cause: Cause,
    /// For a breakpoint, the instruction that has **not** run — breakpoints are tested before
    /// the instruction at the program counter. For a watchpoint, the instruction *after* the
    /// access, because a watch is tested after the access has happened. The difference is
    /// visible to anyone highlighting a line, so it is stated here rather than discovered.
    pub at: u16,
    pub cycle: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Cause {
    Breakpoint,
    Watchpoint(WatchHit),
}

impl Stopped {
    /// One sentence, in ASCII, written once for three front ends and the agent's header.
    ///
    /// ASCII because a desktop window draws it, and a string produced in this crate is not
    /// covered by the font gate that checks the window's own literals.
    pub fn note(&self) -> alloc::string::String {
        use alloc::format;
        match self.cause {
            Cause::Breakpoint => format!("stopped at breakpoint {:04X}", self.at),
            Cause::Watchpoint(h) if h.write => format!(
                "wrote {:02X} to {:04X} - stopped at {:04X}, the instruction after it",
                h.value, h.addr, self.at
            ),
            Cause::Watchpoint(h) => format!(
                "read {:02X} from {:04X} - stopped at {:04X}, the instruction after it",
                h.value, h.addr, self.at
            ),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct WatchHit {
    pub addr: u16,
    pub write: bool,
    pub value: u8,
}

/// Memory watch ranges for the debugger. Disarmed by default so the common case is a
/// single boolean test per access.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Watchpoints {
    /// Whether any range is set. Checked on every bus access, so it is kept as a flag
    /// rather than recomputed — and therefore has to be maintained, which is why the
    /// three fields are private and every mutation goes through a method here.
    armed: bool,
    reads: Vec<(u16, u16)>,
    writes: Vec<(u16, u16)>,
}

impl Watchpoints {
    /// Watch a range for reads. Inclusive at both ends.
    pub fn watch_read(&mut self, lo: u16, hi: u16) {
        self.reads.push((lo, hi));
        self.rearm();
    }

    /// Watch a range for writes. Inclusive at both ends.
    pub fn watch_write(&mut self, lo: u16, hi: u16) {
        self.writes.push((lo, hi));
        self.rearm();
    }

    pub fn clear(&mut self) {
        self.reads.clear();
        self.writes.clear();
        self.rearm();
    }

    pub fn is_empty(&self) -> bool {
        !self.armed
    }

    /// Every watched range, reads first, each with whether it watches writes.
    pub fn list(&self) -> Vec<(u16, u16, bool)> {
        let r = self.reads.iter().map(|&(lo, hi)| (lo, hi, false));
        let w = self.writes.iter().map(|&(lo, hi)| (lo, hi, true));
        r.chain(w).collect()
    }

    /// Stop watching one range, exactly as it was given. Answers whether it was there.
    ///
    /// Without this the only way back from a watch was [`clear`](Self::clear), which takes
    /// every range including ones something else set — so a UI listing them had no way to
    /// take one back, and would have had to keep a shadow list that any other caller could
    /// silently invalidate.
    pub fn remove(&mut self, lo: u16, hi: u16, write: bool) -> bool {
        let ranges = if write {
            &mut self.writes
        } else {
            &mut self.reads
        };
        let before = ranges.len();
        ranges.retain(|&r| r != (lo, hi));
        let went = ranges.len() != before;
        self.rearm();
        went
    }

    /// Watch it if it is not watched, stop if it is; answers whether it is watched now.
    pub fn toggle(&mut self, lo: u16, hi: u16, write: bool) -> bool {
        if self.remove(lo, hi, write) {
            false
        } else {
            if write {
                self.watch_write(lo, hi);
            } else {
                self.watch_read(lo, hi);
            }
            true
        }
    }

    /// How many ranges are watched, reads and writes together.
    pub fn len(&self) -> usize {
        self.reads.len() + self.writes.len()
    }

    fn rearm(&mut self) {
        self.armed = !self.reads.is_empty() || !self.writes.is_empty();
    }

    /// Whether a read of `addr` is watched. The armed flag is tested first, so an
    /// unwatched machine pays one boolean per bus access and nothing more.
    #[inline]
    pub fn watches_read(&self, addr: u16) -> bool {
        self.armed && Watchpoints::hits(&self.reads, addr)
    }

    /// Whether a write to `addr` is watched.
    #[inline]
    pub fn watches_write(&self, addr: u16) -> bool {
        self.armed && Watchpoints::hits(&self.writes, addr)
    }

    fn hits(ranges: &[(u16, u16)], addr: u16) -> bool {
        ranges.iter().any(|&(lo, hi)| addr >= lo && addr <= hi)
    }
}
