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

    /// The printout as text: a carriage return, which is how the machine ends a line, as a
    /// line feed (and a line feed straight after one dropped, so CR LF is one line end); a
    /// tab and printable ASCII as they are; anything else as `·`, so what is shown still
    /// counts what was printed.
    pub fn text(&self) -> String {
        let mut out = String::with_capacity(self.transcript.len());
        let mut after_cr = false;
        for &b in &self.transcript {
            match b {
                b'\r' => out.push('\n'),
                b'\n' if after_cr => {}
                b'\n' | b'\t' | 0x20..=0x7E => out.push(b as char),
                _ => out.push('\u{b7}'),
            }
            after_cr = b == b'\r';
        }
        out
    }

    /// The end of [`text`](Self::text), at most `most` bytes cut on a character boundary, and
    /// whether anything was cut: what a screen with room for only so much shows.
    pub fn tail(&self, most: usize) -> (String, bool) {
        let text = self.text();
        if text.len() <= most {
            return (text, false);
        }
        let mut from = text.len() - most;
        while !text.is_char_boundary(from) {
            from += 1;
        }
        (text[from..].to_string(), true)
    }

    /// What the printout holds, in the words the desktop's Storage tab and the phones both use.
    pub fn held_line(held: usize, dropped: u64) -> String {
        let mut line = match held {
            0 => "nothing printed yet".to_string(),
            1 => "1 byte printed".to_string(),
            n => format!("{n} bytes printed"),
        };
        if dropped > 0 {
            line.push_str(&format!(", and {dropped} before them no longer kept"));
        }
        line
    }

    /// Write the printout out as [`text`](Self::text), whole or not at all. Says how many
    /// bytes were printed, which is what a person counted, not how many the file holds.
    pub fn save(&self, path: &std::path::Path) -> std::io::Result<usize> {
        crate::files::replace(path, self.text().as_bytes()).map_err(|e| {
            std::io::Error::new(e.kind(), format!("writing {}: {e}", path.display()))
        })?;
        Ok(self.transcript.len())
    }

    /// Throw the printout away, as tearing off the paper does.
    pub fn clear(&mut self) {
        self.transcript.clear();
        self.dropped = 0;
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

    /// A printout reads as text: the machine ends a line with a carriage return, which a
    /// text file and a text box both want as a line feed, and a control code is shown as a
    /// dot rather than dropped, so a count of what was printed still matches what is shown.
    #[test]
    fn a_printout_reads_as_lines_of_text() {
        let mut p = PrinterHost::default();
        let printed: Vec<MachineEvent> = b"HELLO\rWORLD\r\n\x1bE!"
            .iter()
            .map(|b| MachineEvent::PrinterByte(*b))
            .collect();
        p.capture(&printed);
        assert_eq!(p.text(), "HELLO\nWORLD\n\u{b7}E!");
    }

    /// Saved as it is shown, and cleared when asked.
    #[test]
    fn a_printout_can_be_saved_and_cleared() {
        let mut p = PrinterHost::default();
        p.capture(&[
            MachineEvent::PrinterByte(b'A'),
            MachineEvent::PrinterByte(b'\r'),
        ]);
        let mut path = std::env::temp_dir();
        path.push(format!("trs80-printout-{}.txt", std::process::id()));
        assert_eq!(p.save(&path).unwrap(), 2);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "A\n");
        let _ = std::fs::remove_file(&path);

        let missing = std::env::temp_dir()
            .join("trs80-no-such-folder")
            .join("out.txt");
        let e = p.save(&missing).unwrap_err();
        assert!(e.to_string().contains("out.txt"), "{e}");

        p.clear();
        assert!(p.transcript().is_empty());
        assert_eq!(p.dropped(), 0);
    }
}
