//! Host-side tape decks: files, recording, and the capture buffer.
//!
//! The core knows only about pulse instants. Everything to do with *files* — which
//! container a path is, reading it, writing one back — lives here, along with the
//! rolling capture of the machine's own output that both the recorder and the audio
//! summary read from.

use std::path::{Path, PathBuf};
use trs80_core::CasEvent;
use trs80_core::{Machine, TapeImage};
use trs80_tape::{Geometry, Pulses, LEAD_IN};

/// The three tape containers, `trs80-tape`'s: one table and one dispatch for the host, the
/// CLI and the tape crate, where each kept its own.
pub use trs80_tape::Format;
/// About twenty emulated seconds of the busiest plausible output. The capture is a
/// rolling window: audio summaries want the recent past, and a recording that
/// overruns is refused rather than silently truncated.
const CAPTURE_MAX: usize = 1 << 21;

/// The tape container a path names, by its extension, defaulting to `.cas`, by far the most
/// common. A free function because [`Format`] is `trs80-tape`'s, which knows nothing of paths.
pub fn format_of(path: &Path) -> Format {
    path.extension()
        .and_then(|e| e.to_str())
        .and_then(Format::from_extension)
        .unwrap_or(Format::Cas)
}

#[derive(Debug, thiserror::Error)]
pub enum DeckError {
    #[error(transparent)]
    Io(std::io::Error),
    /// A container this crate handed to `trs80-tape` and got a refusal from, a `.wav`'s
    /// included.
    #[error(transparent)]
    Codec(trs80_tape::TapeError),
    /// The capture buffer overflowed, so the recording has a hole in it. Committing
    /// it anyway would produce a file that is silently short — the worst outcome this
    /// subsystem has, and far worse than refusing.
    #[error(
        "recording is incomplete: {dropped} transitions were dropped, \
         so the tape would be silently truncated"
    )]
    Incomplete { dropped: u64 },
    #[error("nothing was recorded")]
    Empty,
    /// The machine has no such deck: deck 1 is the Expansion Interface's.
    #[error("{}", no_deck(*.0))]
    NoDeck(usize),
    /// A failure with the file it happened to, as `DiskError::Named` carries one: with two
    /// decks and a recording, "No such file or directory" alone does not say which.
    #[error("{0}")]
    Named(String),
}

/// Why deck `n` is not there: deck 1 is the Expansion Interface's.
fn no_deck(n: usize) -> String {
    if n == 1 {
        "deck 1 is on the Expansion Interface, which this machine does not have".into()
    } else {
        format!("there is no cassette deck {n} on this machine")
    }
}

impl From<std::io::Error> for DeckError {
    fn from(e: std::io::Error) -> Self {
        DeckError::Io(e)
    }
}

/// What is loaded in one deck.
#[derive(Clone, Debug, Default)]
pub struct DeckState {
    /// The file it came from, so it can be put back after the machine is rebuilt.
    /// `DriveState` has carried one since it was written; this did not, which is why
    /// restarting the window silently emptied both decks.
    pub path: Option<PathBuf>,
    pub label: String,
}

impl DeckState {
    pub fn loaded(&self) -> bool {
        crate::media::holds(self.path.as_deref(), &self.label)
    }
}

/// Decks, the capture buffer, and the record arm.
#[derive(Default)]
pub struct TapeHost {
    pub decks: [DeckState; 2],
    /// Rolling capture of DAC level changes, oldest first.
    capture: Vec<(u64, u8)>,
    /// Transitions lost to overflow since the recording was armed.
    dropped: u64,
    /// Guards against a snapshot restore rewinding the clock underneath us.
    last_cycle: u64,
    /// The deck armed for recording, if any.
    pub recording: Option<usize>,
    /// Cycle at which recording was armed, so a commit only takes what came after.
    record_from: u64,
    /// The take the recorder was stopped on: what was captured between arming and Stop, and
    /// how many transitions of it were lost. Copied out at Stop, so nothing the machine writes
    /// afterwards joins it and the rolling capture cannot trim it.
    take: Option<(Vec<(u64, u8)>, u64)>,
    /// Whether what was recorded since the deck was armed has been written to a file.
    saved: bool,
}

impl TapeHost {
    /// Decode a file into a playable tape, for a Level II machine. See [`Self::read_at`].
    pub fn read(path: &Path) -> Result<TapeImage, DeckError> {
        Self::read_at(path, Geometry::BAUD_500)
    }

    /// Decode a file into a tape that plays at `speed`.
    ///
    /// Only a `.cas` needs telling: it holds bytes, and the speed is what turns them into
    /// pulses. A `.wav` or a `.cpt` carries its own timing. [`Self::insert`] asks
    /// [`playback_speed`] for the machine's.
    pub fn read_at(path: &Path, speed: Geometry) -> Result<TapeImage, DeckError> {
        let named =
            |e: &dyn std::fmt::Display| DeckError::Named(format!("{}: {e}", path.display()));
        let format = format_of(path);
        let most = match format {
            Format::Wav => crate::files::WAV_MOST,
            Format::Cas | Format::Cpt => crate::files::TAPE_MOST,
        };
        let bytes = crate::files::read_at_most(path, most)
            .map_err(|e| DeckError::Named(format!("reading {}: {e}", path.display())))?;
        let pulses = format
            .to_pulses(&bytes, speed, LEAD_IN)
            .map_err(|e| named(&e))?;
        Ok(TapeImage::from_pulses(pulses.instants))
    }

    /// Load a tape into a deck, over whatever was already in it.
    ///
    /// Replacing rather than refusing is deliberate, and so is leaving `recording` alone
    /// where [`Self::eject`] clears it: an armed deck that is now empty is nonsense, but an
    /// armed deck with a different tape in it is the state `--tape x.cas --record out.cas`
    /// starts in. The capture is what the machine writes to the port, not a copy of what is
    /// in the deck, so a swap has nothing to do with it.
    ///
    /// A `.cas` plays at the speed the machine's ROM reads: Level I's 250 baud, or 500.
    pub fn insert(&mut self, m: &mut Machine, deck: usize, path: &Path) -> Result<(), DeckError> {
        // A deck the machine lacks is refused: a tape in it could never play.
        if !m.config().has_deck(deck) {
            return Err(DeckError::NoDeck(deck));
        }
        let image = Self::read_at(path, playback_speed(&m.roms().system))?;
        m.insert_tape(deck, std::sync::Arc::new(image));
        if let Some(d) = self.decks.get_mut(deck) {
            d.path = Some(path.to_path_buf());
            d.label = crate::media::label(path, "tape");
        }
        Ok(())
    }

    pub fn eject(&mut self, m: &mut Machine, deck: usize) {
        m.eject_tape(deck);
        if let Some(d) = self.decks.get_mut(deck) {
            *d = DeckState::default();
        }
        if self.recording == Some(deck) {
            self.disarm();
        }
    }

    /// Arm a deck for recording. Everything the machine writes from now on is kept.
    pub fn arm(&mut self, deck: usize, now: u64) {
        self.recording = Some(deck);
        self.record_from = now;
        self.dropped = 0;
        self.take = None;
        self.saved = false;
    }

    /// Whether arming the recorder now would throw something away: a recording still running,
    /// or a stopped take that has not been written to a file.
    pub fn unsaved(&self) -> bool {
        self.recording.is_some() || (self.take.is_some() && !self.saved)
    }

    /// Stop recording. The take ends here: a save afterwards writes what was recorded between
    /// arming and now, however long it comes after.
    ///
    /// This used to clear `recording` and nothing else, so a save took everything captured
    /// since arming up to the moment of the save, and a long wait let the rolling capture
    /// trim the take's beginning without a word.
    pub fn disarm(&mut self) {
        if self.recording.take().is_some() {
            self.take = Some((self.armed_span().to_vec(), self.dropped));
        }
    }

    /// What the capture holds from the moment the deck was armed.
    fn armed_span(&self) -> &[(u64, u8)] {
        let start = self.capture.partition_point(|&(c, _)| c < self.record_from);
        &self.capture[start..]
    }

    /// Take a slice's worth of machine output.
    ///
    /// `dropped` is the core's own overflow count. Both counts matter: a hole
    /// anywhere means the recording cannot be trusted.
    pub fn feed(&mut self, events: &[CasEvent], dropped: u64) {
        self.dropped += dropped;

        // A snapshot restore rewinds `cpu.cycles`, so the next events can carry
        // *smaller* timestamps than ones already captured. Without this guard the
        // recorder computes negative deltas and the audio bridge emits a burst.
        if let Some(first) = events.first() {
            if first.cycle() < self.last_cycle {
                self.capture.clear();
                self.record_from = first.cycle();
                // The capture is gone, so the holes counted against it are gone too.
                // Leaving the tally behind made `commit` refuse a clean recording for
                // a dropout that belonged to a machine state no longer being recorded.
                self.dropped = 0;
            }
        }

        for ev in events {
            self.last_cycle = ev.cycle();
            if let CasEvent::Level { cycle, level } = ev {
                self.capture.push((*cycle, *level));
            }
        }

        if self.capture.len() > CAPTURE_MAX {
            let excess = self.capture.len() - CAPTURE_MAX;
            self.capture.drain(..excess);
            // Only counts against a recording; the audio summary is happy with a
            // rolling window.
            if self.recording.is_some() {
                self.dropped += excess as u64;
            }
        }
    }

    /// Level changes in the capture window, oldest first.
    #[cfg(test)]
    pub fn captured(&self) -> &[(u64, u8)] {
        &self.capture
    }

    /// Level changes from the last `cycles` before `now`, for an audio summary.
    pub fn recent(&self, now: u64, cycles: u64) -> &[(u64, u8)] {
        let from = now.saturating_sub(cycles);
        let start = self.capture.partition_point(|&(c, _)| c < from);
        &self.capture[start..]
    }

    /// Encode what has been recorded since the deck was armed.
    ///
    /// While armed, that is everything captured so far; once stopped, the take as it was at
    /// Stop.
    pub fn commit(&self, format: Format) -> Result<Vec<u8>, DeckError> {
        let (levels, dropped) = match (&self.take, self.recording) {
            (Some((take, dropped)), None) => (take.as_slice(), *dropped),
            _ => (self.armed_span(), self.dropped),
        };
        if dropped > 0 {
            return Err(DeckError::Incomplete { dropped });
        }
        if levels.is_empty() {
            return Err(DeckError::Empty);
        }
        // The slice starts where recording was armed, but the timestamps inside it are
        // still absolute machine cycles. `pulses_to_wav` sizes its buffer from the last
        // instant counting from zero, so without this every second of uptime before the
        // deck was armed became a second of leading silence in the file — about 11 KB
        // per second, so a recording made ten minutes into a session was ~99% padding.
        // CAS is immune because it works purely off the gaps between pulses.
        let origin = levels[0].0.saturating_sub(LEAD_IN);
        let pulses = trs80_tape::pulses_from_levels(
            levels.iter().map(|&(c, l)| (c.saturating_sub(origin), l)),
        );
        encode(&pulses, format).map_err(DeckError::Codec)
    }

    /// Write a recording to a path, choosing the container from its extension.
    ///
    /// Whole or not at all, through [`files::replace`](crate::files::replace): a write cut
    /// short used to leave the file truncated, and when it was the tape being replaced, that
    /// tape was gone.
    pub fn save(&mut self, path: &Path) -> Result<usize, DeckError> {
        let bytes = self.commit(format_of(path))?;
        crate::files::replace(path, &bytes)
            .map_err(|e| DeckError::Named(format!("writing {}: {e}", path.display())))?;
        self.saved = true;
        Ok(bytes.len())
    }

    /// Save the take and say what happened, in the words every front end uses: how much went
    /// where, "nothing recorded" only for an empty take, or why it could not be saved, with
    /// the file named once. "Nothing recorded" was said for every failure.
    pub fn save_and_say(&mut self, path: &Path) -> String {
        match self.save(path) {
            Ok(n) => format!("wrote {n} bytes to {}", path.display()),
            Err(DeckError::Empty) => "nothing recorded".to_string(),
            // Its own text names the file.
            Err(DeckError::Named(said)) => format!("could not save the recording: {said}"),
            Err(e) => format!("could not save the recording to {}: {e}", path.display()),
        }
    }

    pub fn dropped(&self) -> u64 {
        self.dropped
    }
}

/// How big Level I's ROM is: four kilobytes, where every Level II build is twelve.
const LEVEL1_ROM_BYTES: usize = 4096;

/// The speed a `.cas` plays at in a machine whose system ROM is `system`.
///
/// Level I's 4K ROM reads 250 baud and every Level II build reads 500. Every deck played 500,
/// so Level I could not `CLOAD` a `.cas` at all, though the README offers its 250. The
/// diagnostic ROM is 4K too, and reads no tape.
pub fn playback_speed(system: &[u8]) -> Geometry {
    if system.len() <= LEVEL1_ROM_BYTES {
        Geometry::BAUD_250
    } else {
        Geometry::BAUD_500
    }
}

/// Encode a pulse timeline into a container, as the machine wrote it at 500 baud. A `.cas`
/// gets its leader back: see [`Format::from_pulses`].
pub fn encode(p: &Pulses, format: Format) -> Result<Vec<u8>, trs80_tape::TapeError> {
    format.from_pulses(p, Geometry::BAUD_500)
}

#[cfg(test)]
mod tests {
    use super::*;
    use trs80_tape::{cas, cpt, wav};

    /// A `.cas` too large to decode is refused from its size, before any of it is read.
    ///
    /// A tape becomes a pulse timeline at about a hundred bytes for every byte of tape, so
    /// a 20 MB file asked for 2.7 GB on the machine thread: enough to end a phone app.
    #[test]
    fn a_tape_too_large_to_decode_is_refused_unread() {
        let p =
            std::env::temp_dir().join(format!("trs80-tape-test-{}-huge.cas", std::process::id()));
        std::fs::File::create(&p).unwrap().set_len(2 << 20).unwrap();
        let e = TapeHost::read(&p).map(|_| ()).unwrap_err().to_string();
        let _ = std::fs::remove_file(&p);
        assert!(e.contains("huge.cas") && e.contains("more than"), "{e}");
    }

    /// The round-trip test above arms at cycle 0, where rebasing is a no-op, so it
    /// gives this path no coverage at all. A real deck is armed whenever the user
    /// presses record — and the timestamps handed to the WAV encoder were absolute, so
    /// the file carried every second of uptime before that as leading silence.
    #[test]
    fn a_recording_armed_late_does_not_carry_the_whole_session() {
        let payload = [
            0x00, 0x00, 0xA5, 0xD3, 0xD3, 0xD3, b'X', 0x42, 0x00, 0x00, 0x00,
        ];
        let late = 600 * trs80_tape::CPU_HZ; // ten emulated minutes in

        let mut early = TapeHost::default();
        early.arm(0, 0);
        early.feed(&levels_for(&payload), 0);
        let early_bytes = early.commit(Format::Wav).expect("commit");

        let mut shifted = TapeHost::default();
        shifted.arm(0, late);
        let events: Vec<CasEvent> = levels_for(&payload)
            .into_iter()
            .map(|e| match e {
                CasEvent::Level { cycle, level } => CasEvent::Level {
                    cycle: cycle + late,
                    level,
                },
                other => other,
            })
            .collect();
        shifted.feed(&events, 0);
        let late_bytes = shifted.commit(Format::Wav).expect("commit");

        assert!(
            late_bytes.len() < early_bytes.len() * 2,
            "armed late: {} bytes against {} for the same payload",
            late_bytes.len(),
            early_bytes.len()
        );

        // And it is still a tape, not just a small file.
        let pulses = wav::wav_to_pulses(&late_bytes).unwrap();
        let (bits, _) = trs80_tape::pulse::decode(&pulses, Geometry::BAUD_500);
        let start = bits.find_sync(0).expect("no sync byte after rebasing");
        assert_eq!(
            &bits.to_bytes_from(start)[..5],
            &[0xD3, 0xD3, 0xD3, b'X', 0x42]
        );
    }

    /// A take not yet written to a file is known, so a front end can ask before arming over
    /// it: arming clears the take, and nothing said so.
    #[test]
    fn a_take_is_unsaved_until_it_is_written() {
        let mut h = TapeHost::default();
        assert!(!h.unsaved(), "nothing recorded");
        h.arm(0, 0);
        assert!(h.unsaved(), "a recording running");
        let basic = trs80_tape::basic_tape(b'A', &[0x00, 0x1A, 0x2B, 0x00, 0x00, 0x00]);
        h.feed(&levels_at(&basic, Geometry::BAUD_500), 0);
        h.disarm();
        assert!(h.unsaved(), "stopped and not saved");
        let path =
            std::env::temp_dir().join(format!("trs80-tape-unsaved-{}.cas", std::process::id()));
        h.save(&path).unwrap();
        assert!(!h.unsaved(), "saved");
        h.arm(0, 0);
        assert!(h.unsaved(), "armed again");
        let _ = std::fs::remove_file(&path);
    }

    /// A Level I take saves as a Level I tape. The recorder decodes every take with
    /// `BAUD_500` as its hint, which looks as though a 250 baud take would come out as noise;
    /// it does not, because the decoder measures the bit cell from the take's own gaps. Kept
    /// so that stays true: playback, not recording, is where the speed was lost.
    #[test]
    fn a_level_one_recording_saves_as_a_level_one_tape() {
        let tape = trs80_tape::level1_tape(0x4200, b"\x0A\x00PRINT 42\x0D").unwrap();
        let mut h = TapeHost::default();
        h.arm(0, 0);
        h.feed(&levels_at(&tape, Geometry::BAUD_250), 0);
        let cas = h.commit(Format::Cas).expect("commit");
        assert!(
            matches!(
                trs80_tape::parse_tape(&cas),
                Some(trs80_tape::TapeFile::Level1 { start: 0x4200, .. })
            ),
            "{:02X?}",
            &cas[..cas.len().min(24)]
        );
        // And a Level II take still saves at 500.
        let mut h = TapeHost::default();
        h.arm(0, 0);
        let basic = trs80_tape::basic_tape(b'A', &[0x00, 0x1A, 0x2B, 0x00, 0x00, 0x00]);
        h.feed(&levels_at(&basic, Geometry::BAUD_500), 0);
        let cas = h.commit(Format::Cas).expect("commit");
        assert!(matches!(
            trs80_tape::parse_tape(&cas),
            Some(trs80_tape::TapeFile::Basic { name: b'A', .. })
        ));
    }

    /// A `.cas` plays at the speed of the machine it goes into: Level I's 4K ROM reads 250
    /// baud, and every deck played 500, so Level I could not `CLOAD` a `.cas` at all.
    #[test]
    fn a_level_one_machine_plays_a_cas_at_250_baud() {
        assert_eq!(playback_speed(&[0; 4096]), Geometry::BAUD_250);
        assert_eq!(playback_speed(&[0; 12288]), Geometry::BAUD_500);

        let dir = std::env::temp_dir().join(format!("trs80-tape-speed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("l1.cas");
        let tape = trs80_tape::level1_tape(0x4200, b"\x0A\x00PRINT 42\x0D").unwrap();
        std::fs::write(&path, &tape).unwrap();
        let slow = TapeHost::read_at(&path, Geometry::BAUD_250).unwrap();
        let fast = TapeHost::read_at(&path, Geometry::BAUD_500).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        // The pulses' own span, without the fixed lead-in and lead-out: Level I's cell is 1.9
        // times Level II's.
        let span = |t: &TapeImage| t.pulses().last().unwrap() - t.pulses().first().unwrap();
        assert!(
            span(&slow) > span(&fast) * 18 / 10,
            "{} against {}",
            span(&slow),
            span(&fast)
        );
    }

    /// A deck the machine does not have takes no tape. Deck 1 is the Expansion Interface's,
    /// and a tape put in it on a bare machine was accepted and could never play.
    #[test]
    fn a_deck_the_machine_lacks_takes_no_tape() {
        use trs80_core::{MachineConfig, Roms};
        let dir = std::env::temp_dir().join(format!("trs80-tape-nodeck-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.cas");
        std::fs::write(&path, trs80_tape::basic_tape(b'T', &[0, 0])).unwrap();
        let mut bare = Machine::new(MachineConfig::base_16k(), Roms::embedded()).unwrap();
        let mut h = TapeHost::default();
        let refused = h.insert(&mut bare, 1, &path).map_err(|e| e.to_string());
        assert!(
            refused
                .as_ref()
                .is_err_and(|e| e.contains("Expansion Interface")),
            "{refused:?}"
        );
        assert!(!h.decks[1].loaded(), "the host recorded a tape anyway");
        h.insert(&mut bare, 0, &path).unwrap();

        let mut fitted = Machine::new(MachineConfig::ei_48k(), Roms::embedded()).unwrap();
        h.insert(&mut fitted, 1, &path).unwrap();
        assert!(
            h.insert(&mut fitted, 2, &path).is_err(),
            "there is no deck 2"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Level I `CLOADs` a `.cas` from its deck. Every deck played a `.cas` at 500 baud, which
    /// Level I's ROM cannot read, so the load never found its tape.
    #[test]
    fn a_level_one_machine_cloads_a_cas_from_its_deck() {
        use trs80_core::{
            CellRect, CharSet, InputSource, MachineConfig, Roms, TextEncoding, TypingTiming,
        };
        let level1 = include_bytes!("../../../roms/system/level1.bin");
        let roms = Roms::from_image(level1, CharSet::Cg2.bytes()).unwrap();
        let mut m = Machine::new(MachineConfig::base_16k(), roms).unwrap();
        m.run_cycles(Machine::ms_to_cycles(3_000.0));

        let dir = std::env::temp_dir().join(format!("trs80-tape-l1-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prog.cas");
        let program = b"\x0A\x00PRINT 42\x0D";
        std::fs::write(&path, trs80_tape::level1_tape(0x4200, program).unwrap()).unwrap();
        let mut h = TapeHost::default();
        h.insert(&mut m, 0, &path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);

        let typed = m.type_text("CLOAD\n", &TypingTiming::FAST, InputSource::Agent);
        m.run_to_cycle(typed);
        m.run_cycles(Machine::ms_to_cycles(15_000.0));
        let end = 0x4200 + program.len() as u16;
        let screen = m.text(CellRect::FULL, TextEncoding::Ascii, true);
        assert_eq!(
            m.read_u16(0x406C),
            end,
            "the end pointer, from the header\n{screen}"
        );
        assert_eq!(
            (0x4200..end).map(|a| m.peek(a)).collect::<Vec<_>>(),
            program,
            "{screen}"
        );
        assert!(!screen.contains("WHAT?"), "{screen}");
    }

    /// A snapshot restore rewinds the clock and drops the capture. The overflow tally
    /// belonged to that discarded capture, so keeping it made `commit` refuse a clean
    /// recording for a hole in a machine state no longer being recorded.
    #[test]
    fn rewinding_the_capture_clears_the_dropped_count() {
        let payload = [0x00, 0xA5, 0xD3, b'Z', 0x00];
        let mut h = TapeHost::default();
        h.arm(0, 100_000);
        h.feed(&levels_for(&payload), 3);
        assert_eq!(h.dropped(), 3);
        assert!(matches!(
            h.commit(Format::Cas),
            Err(DeckError::Incomplete { .. })
        ));

        // Restore: the next events arrive with smaller timestamps than the last ones.
        h.feed(&levels_for(&payload), 0);
        assert_eq!(h.dropped(), 0, "the tally outlived the capture it counted");
        assert!(h.commit(Format::Cas).is_ok());
    }

    /// A tape that cannot be read or written says which file it was. The io and decoding
    /// errors went through bare, so a missing tape was "No such file or directory (os error
    /// 2)" and a broken one "not a WAV file", with two decks and a recording to choose from.
    #[test]
    fn a_tape_that_cannot_be_read_or_written_names_the_file() {
        let dir = std::env::temp_dir().join(format!("trs80-tape-named-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        let e = TapeHost::read(&dir.join("missing.cas")).unwrap_err();
        assert!(e.to_string().contains("missing.cas"), "{e}");

        let junk = dir.join("junk.wav");
        std::fs::write(&junk, b"not a wave").unwrap();
        let e = TapeHost::read(&junk).unwrap_err();
        assert!(e.to_string().contains("junk.wav"), "{e}");

        let mut host = TapeHost::default();
        host.arm(0, 0);
        host.feed(&levels_for(&[0x00, 0xA5, 0x55, 0x00]), 0);
        let e = host
            .save(&dir.join("no-such-folder").join("take.cas"))
            .unwrap_err();
        assert!(e.to_string().contains("take.cas"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Saving a take says what happened in the words every front end uses. "Nothing recorded"
    /// was said for every failure, a full take that could not be written included, and an
    /// empty one read "nothing recorded: nothing was recorded".
    #[test]
    fn saving_a_take_says_what_happened() {
        let dir = std::env::temp_dir().join(format!("trs80-tape-said-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(
            TapeHost::default().save_and_say(&dir.join("empty.cas")),
            "nothing recorded"
        );

        let mut host = TapeHost::default();
        host.arm(0, 0);
        host.feed(&levels_for(&[0x00, 0xA5, 0x55, 0x00]), 0);
        let nowhere = dir.join("no-such-folder").join("take.cas");
        let said = host.save_and_say(&nowhere);
        assert!(said.starts_with("could not save the recording"), "{said}");
        assert_eq!(said.matches("take.cas").count(), 1, "{said}");

        let here = dir.join("take.cas");
        let said = host.save_and_say(&here);
        assert!(
            said.starts_with("wrote ") && said.ends_with("take.cas"),
            "{said}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn levels_for(bytes: &[u8]) -> Vec<CasEvent> {
        levels_at(bytes, Geometry::BAUD_500)
    }

    /// The same, at any speed.
    fn levels_at(bytes: &[u8], g: Geometry) -> Vec<CasEvent> {
        let pulses = trs80_tape::pulse::encode_bytes(bytes, &g, 10_000);
        // Reconstruct the 1 -> 2 -> 0 shape the machine would emit around each pulse.
        let mut out = Vec::new();
        for &t in &pulses.instants {
            out.push(CasEvent::Level {
                cycle: t - g.pulse_width / 2,
                level: 1,
            });
            out.push(CasEvent::Level { cycle: t, level: 2 });
            out.push(CasEvent::Level {
                cycle: t + g.pulse_width / 2,
                level: 0,
            });
        }
        out
    }

    #[test]
    fn a_recording_round_trips_through_every_container() {
        let payload = [
            0x00, 0x00, 0xA5, 0xD3, 0xD3, 0xD3, b'X', 0x42, 0x00, 0x00, 0x00,
        ];
        for format in [Format::Cas, Format::Cpt, Format::Wav] {
            let mut h = TapeHost::default();
            h.arm(0, 0);
            h.feed(&levels_for(&payload), 0);
            let bytes = h.commit(format).expect("commit");
            assert!(!bytes.is_empty(), "{format:?} produced nothing");
            if format == Format::Cas {
                assert_eq!(
                    &bytes[..8],
                    &[0u8; 8],
                    "a CAS file must carry its leader or nothing can load it"
                );
            }

            // And what comes back must carry the same payload.
            let pulses = match format {
                Format::Cas => cas::cas_to_pulses(&bytes, Geometry::BAUD_500, 0),
                Format::Cpt => cpt::cpt_to_pulses(&bytes, 0).unwrap(),
                Format::Wav => wav::wav_to_pulses(&bytes).unwrap(),
            };
            let (bits, _) = trs80_tape::pulse::decode(&pulses, Geometry::BAUD_500);
            let start = bits
                .find_sync(0)
                .unwrap_or_else(|| panic!("{format:?}: no sync byte in the round trip"));
            assert_eq!(
                &bits.to_bytes_from(start)[..5],
                &[0xD3, 0xD3, 0xD3, b'X', 0x42],
                "{format:?}"
            );
        }
    }

    /// Stop ends the take: what the machine writes afterwards is not part of the recording,
    /// and losing the oldest of it to the rolling capture does not cut the take short.
    ///
    /// `disarm` only cleared `recording`, and `commit` took everything captured since arming,
    /// up to the moment of the save. So a take saved a minute after Stop had a minute of
    /// whatever came next on the end of it. And once disarmed, an overflow drained the take's
    /// own leader without counting it, so a long enough wait saved a truncated tape as if
    /// nothing had happened. The desktop window and both phones use this Stop.
    #[test]
    fn stop_ends_the_take() {
        let take = levels_for(&[0x00, 0xA5, 0x55]);
        let end = take.last().unwrap().cycle();
        let mut only = TapeHost::default();
        only.arm(0, 0);
        only.feed(&take, 0);
        let wanted = only.commit(Format::Cas).unwrap();

        let mut h = TapeHost::default();
        h.arm(0, 0);
        h.feed(&take, 0);
        h.disarm();
        // The machine goes on writing to the port long after Stop.
        let after: Vec<CasEvent> = (1..=CAPTURE_MAX as u64 + 10)
            .map(|i| CasEvent::Level {
                cycle: end + i * 1_000,
                level: (i % 2) as u8,
            })
            .collect();
        h.feed(&after, 3);
        assert_eq!(
            h.commit(Format::Cas)
                .expect("the take is still there, whole"),
            wanted,
            "the saved take is what was recorded between arming and Stop"
        );

        // Arming again starts a new take: nothing has been written since.
        h.arm(0, after.last().unwrap().cycle() + 1);
        assert!(h.commit(Format::Cas).is_err(), "nothing recorded since");
    }

    /// A recording with a hole is refused, not silently shortened.
    #[test]
    fn an_overflowed_recording_will_not_commit() {
        let mut h = TapeHost::default();
        h.arm(0, 0);
        h.feed(&levels_for(&[0xA5, 0x11]), 7);
        match h.commit(Format::Cas) {
            Err(DeckError::Incomplete { dropped }) => assert_eq!(dropped, 7),
            other => panic!("expected refusal, got {other:?}"),
        }
    }

    /// Restoring a snapshot rewinds the clock. The capture has to notice, or it
    /// carries transitions from a timeline that no longer exists.
    #[test]
    fn rewinding_the_clock_resets_the_capture() {
        let mut h = TapeHost::default();
        h.arm(0, 0);
        h.feed(
            &[
                CasEvent::Level {
                    cycle: 900_000,
                    level: 1,
                },
                CasEvent::Level {
                    cycle: 900_100,
                    level: 0,
                },
            ],
            0,
        );
        assert_eq!(h.captured().len(), 2);
        // A restore puts the machine back at an earlier cycle.
        h.feed(
            &[CasEvent::Level {
                cycle: 1_000,
                level: 2,
            }],
            0,
        );
        assert_eq!(h.captured().len(), 1, "the stale timeline was discarded");
    }

    #[test]
    fn recent_returns_only_the_requested_window() {
        let mut h = TapeHost::default();
        h.feed(
            &(0..10)
                .map(|i| CasEvent::Level {
                    cycle: i * 1000,
                    level: (i % 2) as u8,
                })
                .collect::<Vec<_>>(),
            0,
        );
        assert_eq!(h.recent(9_000, 3_000).len(), 4, "cycles 6000..9000");
        assert_eq!(h.recent(9_000, 100_000).len(), 10);
    }

    #[test]
    fn the_container_is_chosen_by_extension() {
        assert_eq!(format_of(Path::new("a.cas")), Format::Cas);
        assert_eq!(format_of(Path::new("a.CPT")), Format::Cpt);
        assert_eq!(format_of(Path::new("a.wav")), Format::Wav);
        assert_eq!(format_of(Path::new("a.unknown")), Format::Cas);
        assert_eq!(format_of(Path::new("noext")), Format::Cas);
    }

    /// What each refusal says, pinned word for word.
    #[test]
    fn every_deck_error_says_what_it_says() {
        let io = || std::io::Error::new(std::io::ErrorKind::NotFound, "gone");
        let said = [
            DeckError::Io(io()),
            DeckError::Codec(trs80_tape::TapeError::NotRiff),
            DeckError::Incomplete { dropped: 7 },
            DeckError::Empty,
            DeckError::NoDeck(1),
            DeckError::NoDeck(2),
            DeckError::Named("reading t.cas: gone".into()),
        ]
        .map(|e| e.to_string());
        assert_eq!(
            said,
            [
                "gone",
                "not a RIFF/WAVE file",
                "recording is incomplete: 7 transitions were dropped, so the tape would be \
                 silently truncated",
                "nothing was recorded",
                "deck 1 is on the Expansion Interface, which this machine does not have",
                "there is no cassette deck 2 on this machine",
                "reading t.cas: gone",
            ]
        );
    }
}
