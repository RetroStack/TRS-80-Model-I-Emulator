//! What the printer printed, kept.
//!
//! With the printer set to capture, the core hands each byte over as a
//! [`MachineEvent::PrinterByte`], in a queue shared with every other event and bounded twice:
//! once in the core and once here in the host. A program writing to a port nothing answers
//! pushes an event per write, and that pushed a printout off the front where nothing counted
//! it. Only the agent's `events` read, which empties the queue, ever saw the bytes at all.
//!
//! The runner copies every printed byte in here as the events go past, so a printout survives
//! whatever else the machine reports, and reading it takes nothing away.

use trs80_core::MachineEvent;

/// How much printout is kept. A megabyte is a few hundred pages; past that the oldest goes,
/// and is counted.
const TRANSCRIPT_MAX: usize = 1 << 20;

/// The printout, and how much of it fell off the front.
#[derive(Default)]
pub struct PrinterHost {
    transcript: Vec<u8>,
    dropped: u64,
}

impl PrinterHost {
    /// Keep the printed bytes among `events`.
    pub fn capture(&mut self, events: &[MachineEvent]) {
        self.transcript
            .extend(events.iter().filter_map(|e| match e {
                MachineEvent::PrinterByte(b) => Some(*b),
                _ => None,
            }));
        if self.transcript.len() > TRANSCRIPT_MAX {
            let excess = self.transcript.len() - TRANSCRIPT_MAX;
            self.transcript.drain(..excess);
            self.dropped += excess as u64;
        }
    }

    /// Everything printed and still held, oldest first.
    pub fn transcript(&self) -> &[u8] {
        &self.transcript
    }

    /// Bytes lost off the front of the transcript.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_printed_bytes_are_kept_and_what_overflows_is_counted() {
        let mut p = PrinterHost::default();
        p.capture(&[
            MachineEvent::PrinterByte(b'H'),
            MachineEvent::UnknownPortWrite { port: 0, value: 1 },
            MachineEvent::PrinterByte(b'I'),
        ]);
        assert_eq!(p.transcript(), b"HI");

        let flood = vec![MachineEvent::PrinterByte(b'.'); TRANSCRIPT_MAX];
        p.capture(&flood);
        assert_eq!(p.transcript().len(), TRANSCRIPT_MAX);
        assert_eq!(p.dropped(), 2);
    }
}
