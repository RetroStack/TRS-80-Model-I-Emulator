//! A row of lamps: what this machine has, and what is in it.
//!
//! Answering that used to mean opening the settings window and reading four tabs. The
//! disk panel knew — it says "no floppy controller fitted" and "no disk in any drive" —
//! but it says so in the *other* window, so its most useful sentence was invisible to
//! exactly the person who needed it.
//!
//! Pure, in the shape [`crate::settings::restart`] and [`crate::settings::model`] already
//! establish: deciding what a lamp says needs no `Ui`, no `Session` and no window. The
//! arguments are deliberately narrow — `&MachineConfig`, `&DiskView`, `&CassetteView`
//! rather than the `&MachineView` they all come from — because `MachineView` has no
//! `Default` and a kilobyte of video RAM inline, and a test should not have to build a
//! machine to ask whether the RS-232 lamp is lit.
//!
//! ## Drawn, not typed
//!
//! The icons come from [`crate::icons`], which paints them from lines and arcs. They were
//! emoji until the toolbar arrived with drawn ones beside them, and the change fixed more
//! than the mismatch: the printer lamp had been a sheet of paper because no font egui
//! bundles carries a printer, and the whole set had been restricted to one font because
//! another renders at the wrong scale — and did not render at all on the machine this was
//! written for.
//!
//! ## Presence, not activity
//!
//! A lamp's level is driven by what is *in* the machine, never by the motor lines. The
//! floppy one-shot and the cassette relay toggle many times a second, so a lamp wired to
//! them would strobe — and a blinking icon that means "a disk is being read" is worse
//! than a steady one that means "there is a disk". The motor, the density and the side
//! are live in the tooltip instead, where they can change as fast as they like.
//!
//! That is also why nothing here needs a clock: with presence driving the level there is
//! no flicker to damp, and the whole module stays a function of its arguments.

use crate::icons::Icon;
use crate::settings::model::Printer;
use crate::settings::setup::Tab;
use eframe::egui::{Color32, Visuals};
use trs80_core::MachineConfig;
use trs80_host::{CassetteView, DiskView};

/// The green-screen phosphor, reused as "this is live" on a dark theme.
use crate::GREEN;

/// Which lamp. The row is `Which::ALL` in order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Which {
    Floppy,
    Cassette,
    Printer,
    Rs232,
    Clock,
    /// Not a card: a modification to the keyboard unit itself. It sits after the cards on
    /// the Expansion Interface and before `Sound`, which is a setting of this window
    /// rather than anything the machine has.
    Lowercase,
    Sound,
}

/// How brightly a lamp burns.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    /// The hardware is not fitted. Still drawn, never hidden: a lamp that disappears
    /// cannot be hovered to find out *why* it is missing, and a row that reflows as the
    /// configuration changes is worse than one that dims.
    Absent,
    /// Fitted, with nothing in it.
    Idle,
    /// Fitted and carrying something.
    Live,
    /// Something to look twice at: a disk written and not saved, an armed recording.
    Attention,
}

/// The box one lamp is drawn in.
///
/// Fixed, because the glyphs are not uniform — a cassette is a landscape frame with about
/// half the ink height of a floppy — so a fixed box keeps the spacing even where the ink
/// is not. Shared with the status bar, which has to know how wide the six are to hold
/// them against the right-hand edge.
pub const BOX_W: f32 = 22.0;

/// How much room the whole row needs, including the gaps egui puts between the six.
pub fn row_width(item_spacing: f32) -> f32 {
    let n = Which::ALL.len() as f32;
    n * BOX_W + (n - 1.0) * item_spacing
}

impl Which {
    pub const ALL: [Which; 7] = [
        Which::Floppy,
        Which::Cassette,
        Which::Printer,
        Which::Rs232,
        Which::Clock,
        Which::Lowercase,
        Which::Sound,
    ];

    /// What is drawn in the lamp's box.
    ///
    /// These used to be emoji, and the comment here used to be an argument about which
    /// font carried which character. Two of the six were compromises: `🖨` U+1F5A8, the
    /// obvious printer, is in none of the fonts egui bundles, so `📄` — printed output
    /// rather than the printer — stood in for it; and the whole set was restricted to
    /// NotoEmoji because a glyph from `emoji-icon-font` renders at a different scale and
    /// "did not render at all for the person who asked for these".
    ///
    /// Drawing them retires both problems at once: there is no font to be missing from,
    /// the ink density is uniform so the levels read the same on every lamp, and the
    /// printer can be a printer.
    /// `pub(crate)`, unlike its neighbours: an [`Icon`] is a drawing detail of this
    /// window, and the glyph this used to return was a `&str` anyone could have read.
    pub(crate) fn icon(self) -> Option<Icon> {
        Some(match self {
            Which::Floppy => Icon::Floppy,
            Which::Cassette => Icon::Cassette,
            Which::Printer => Icon::Printer,
            Which::Rs232 => Icon::Serial,
            Which::Clock => Icon::Clock,
            Which::Sound => Icon::Speaker,
            // The one lamp with no icon: see `letter`.
            Which::Lowercase => return None,
        })
    }

    /// The letter this lamp draws instead of an icon, if it draws one.
    ///
    /// Only the lowercase modification, and only because a letterform is a font's job.
    /// It was drawn from primitives first — a bowl and a stem, which is what a
    /// single-storey `a` is — and it simply looked worse than the letter does. There is
    /// no font hazard in borrowing one here the way there was for the emoji this row
    /// used to be: `a` is ASCII, so every font egui can reach has it.
    pub(crate) fn letter(self) -> Option<&'static str> {
        match self {
            Which::Lowercase => Some("a"),
            _ => None,
        }
    }

    /// The tab that configures this, opened when the lamp is clicked.
    pub fn tab(self) -> Tab {
        match self {
            Which::Floppy | Which::Cassette | Which::Sound => Tab::Storage,
            Which::Printer | Which::Rs232 | Which::Clock | Which::Lowercase => Tab::Machine,
        }
    }

    /// What to call it in a sentence.
    pub fn name(self) -> &'static str {
        match self {
            Which::Floppy => "floppy",
            Which::Cassette => "cassette",
            Which::Printer => "printer",
            Which::Rs232 => "RS-232",
            Which::Clock => "clock",
            Which::Lowercase => "lowercase mod",
            Which::Sound => "sound",
        }
    }
}

/// How many drives are on the cable.
///
/// From `DriveSpec::present`, never a constant: `DiskView::drives[i] == None` covers both
/// "no such drive" and "that drive is empty", so the view alone cannot tell them apart,
/// and a controller with no drives at all is a configuration you can build.
fn drives_present(cfg: &MachineConfig) -> usize {
    cfg.ei
        .map(|e| e.disk.drives.iter().filter(|d| d.present).count())
        .unwrap_or(0)
}

/// What a lamp is doing, for the colour.
pub fn level(which: Which, cfg: &MachineConfig, disk: &DiskView, cas: &CassetteView) -> Level {
    match which {
        Which::Floppy => {
            if !disk.fitted {
                Level::Absent
            } else if disk.drives.iter().flatten().any(|d| d.dirty) {
                Level::Attention
            } else if disk.drives.iter().any(|d| d.is_some()) {
                Level::Live
            } else {
                Level::Idle
            }
        }
        // Never `Absent`. The cassette port is on the keyboard unit itself, not the
        // Expansion Interface, so there is no configuration in which a Model I lacks
        // one — `MachineConfig` has no cassette field at all.
        Which::Cassette => {
            if cas.recording.is_some() || cas.dropped > 0 {
                Level::Attention
            } else if cas.decks.iter().any(|d| d.is_some()) {
                Level::Live
            } else {
                Level::Idle
            }
        }
        // `Live` here means the card is set to capture, which is a wiring question. It
        // is deliberately *not* an activity light: printed bytes leave as
        // `MachineEvent::PrinterByte` into a ring this window never drains, so there is
        // no count to show and claiming one would be a lie. The tooltip says so.
        Which::Printer => match Printer::of(cfg) {
            Printer::None => Level::Absent,
            Printer::Fitted => Level::Idle,
            Printer::Capturing => Level::Live,
        },
        Which::Rs232 => match cfg.ei.map(|e| e.rs232) {
            Some(true) => Level::Idle,
            _ => Level::Absent,
        },
        Which::Clock => match cfg.ei.map(|e| e.rtc) {
            Some(true) => Level::Idle,
            _ => Level::Absent,
        },
        // `Idle` rather than `Live` when it is fitted, which is the same shape the two
        // cards above use: `Live` means "fitted and carrying something", and a soldered
        // modification carries nothing. It is fitted or it is not.
        Which::Lowercase => match cfg.lowercase_mod {
            true => Level::Idle,
            false => Level::Absent,
        },
        // Also never `Absent`: this is a window setting rather than a card, so it is off
        // or on. It is dim on every launch, because the audio device is only opened when
        // the Sound box is ticked — which is the point. "Why can I not hear anything" is
        // a real question and this is where the answer is.
        Which::Sound => {
            if cas.audio_on {
                Level::Live
            } else {
                Level::Idle
            }
        }
    }
}

/// The whole tooltip, several lines.
///
/// Built on demand inside the hover closure, never per frame: the status bar redraws
/// every 16 ms and six freshly formatted strings a frame is pure garbage.
///
/// These are the lamps' own words rather than the panels', which means they *can* drift
/// from the panel that says the same thing — only [`Printer::describe`] is structurally
/// shared. Worth knowing rather than papering over.
pub fn tip(which: Which, cfg: &MachineConfig, disk: &DiskView, cas: &CassetteView) -> String {
    let mut lines: Vec<String> = Vec::new();
    match which {
        Which::Floppy => {
            if !disk.fitted {
                lines.push("no floppy controller fitted".into());
                lines.push(
                    "tick \"Floppy controller\" on the Machine tab, then Apply and restart — \
                     the controller lives on the Expansion Interface, so that comes too"
                        .into(),
                );
            } else {
                let n = drives_present(cfg);
                let mut any = false;
                for (i, slot) in disk.drives.iter().enumerate() {
                    match slot {
                        Some(d) => {
                            any = true;
                            let selected = disk.select & (1 << i) != 0;
                            lines.push(format!(
                                "drive {i} {} track {}{}{}",
                                d.label,
                                d.track,
                                if d.write_protect {
                                    " (write-protected)"
                                } else {
                                    ""
                                },
                                if selected { " — selected" } else { "" },
                            ));
                        }
                        // Only for a drive that exists. A drive that is not on the cable
                        // is not "empty", it is absent, and listing it as empty would
                        // send someone looking for a disk to put in it.
                        None if i < n => lines.push(format!("drive {i} empty")),
                        None => {}
                    }
                }
                if !any {
                    lines.push(format!(
                        "controller fitted, {n} {} · nothing in any of them, so the ROM waits \
                         for a boot sector for ever",
                        if n == 1 { "drive" } else { "drives" }
                    ));
                }
                lines.push(format!(
                    "motor {} · {} density · side {}",
                    if disk.motor { "running" } else { "stopped" },
                    if disk.double_density {
                        "double"
                    } else {
                        "single"
                    },
                    disk.side
                ));
                for (i, slot) in disk.drives.iter().enumerate() {
                    if slot.as_ref().is_some_and(|d| d.dirty) {
                        lines.push(format!("drive {i} written to and not saved"));
                    }
                }
            }
        }
        Which::Cassette => {
            for (i, deck) in cas.decks.iter().enumerate() {
                match deck {
                    Some((label, at)) => lines.push(format!("deck {i} {label} at {at:.1}s")),
                    None => lines.push(format!("deck {i} empty")),
                }
            }
            lines.push(format!(
                "deck {} selected · motor {}",
                cas.unit,
                if cas.motor { "running" } else { "stopped" }
            ));
            if let Some(deck) = cas.recording {
                lines.push(format!("recording to deck {deck}, not yet saved"));
            }
            if cas.dropped > 0 {
                lines.push(format!(
                    "{} transitions lost — this recording is short and cannot be saved",
                    cas.dropped
                ));
            }
        }
        Which::Printer => {
            lines.push(Printer::describe(Printer::of(cfg)).into());
            lines.push(
                "this says what is fitted, not whether anything has been printed — \
                 the machine keeps no count"
                    .into(),
            );
        }
        Which::Rs232 => {
            if cfg.ei.is_some_and(|e| e.rs232) {
                lines.push("RS-232 card fitted, on ports E8–EB".into());
                lines.push(
                    "what is on the other end comes from --serial on the command line, \
                     and is not something this readout can see"
                        .into(),
                );
            } else {
                lines.push("no RS-232 card fitted".into());
            }
        }
        Which::Clock => {
            if cfg.ei.is_some_and(|e| e.rtc) {
                lines.push("real-time clock fitted — a 40 Hz interrupt".into());
                lines.push("the machine's only interrupt source".into());
            } else {
                lines.push("no real-time clock".into());
                lines.push(
                    "without it this machine has no interrupt source at all, which is what \
                     a bare keyboard unit was"
                        .into(),
                );
            }
        }
        // The wording follows the table in `trs80-core/src/video.rs`, which is where this
        // behaviour is actually decided.
        Which::Lowercase => {
            if cfg.lowercase_mod {
                lines.push("lowercase modification fitted".into());
                lines.push(
                    "the video RAM bit the stock board leaves out, and a character \
                     generator that decodes it, so 60-7F arrive as real lowercase"
                        .into(),
                );
            } else {
                lines.push("no lowercase modification".into());
                lines.push(
                    "the video board regenerates the missing bit, so a stored 60 reads \
                     back as 20 and lowercase arrives as spaces"
                        .into(),
                );
            }
        }
        Which::Sound => {
            if cas.audio_on {
                lines.push("sound on".into());
            } else {
                lines.push("sound off".into());
                lines.push(
                    "the cassette port is captured either way, so a recording still works \
                     and an agent can still say what was played"
                        .into(),
                );
            }
        }
    }
    lines.push(format!(
        "a readout of the running machine, not a setting · click to open {}",
        match which.tab() {
            Tab::Storage => "Storage",
            _ => "Machine",
        }
    ));
    lines.join("\n")
}

/// The colour a level burns at, against the current theme.
///
/// The obvious ramp — `RichText::weak()`, plain, `.strong()`, `WARN` — was measured and
/// does not work. `.strong()` changes colour only, never weight, and `WARN`
/// `rgb(220,120,60)` is a luminance twin of weak text on the light theme (2.81:1 against
/// the panel, versus 2.87:1) and of plain text on the dark one. The most urgent state
/// would have separated from the least urgent by hue alone, on a thirteen-pixel glyph
/// with no words beside it — and not at all for a red-deficient viewer. Every other
/// `WARN` in this window sits next to text that carries the meaning; here the icon *is*
/// the message.
///
/// So an explicit ramp, with `lamp_colours_are_far_enough_apart_to_read` holding it to a
/// 3:1 floor in both themes.
pub fn color(level: Level, v: &Visuals) -> Color32 {
    match level {
        // Ghosted much harder than `weak_text_color`. The reason was originally that the
        // emoji these used to be had wildly different ink densities — a solid absent lamp
        // looked darker than a line-art idle one at `weak`'s 0.6 alpha, so the colour said
        // one thing and the picture another. The icons are drawn and uniform now, but 0.3
        // stays: it is what makes fitted and not-fitted read apart at 22 points, which
        // 0.6 never quite did.
        Level::Absent => v.text_color().gamma_multiply(0.3),
        Level::Idle => v.text_color(),
        Level::Live => {
            if v.dark_mode {
                GREEN
            } else {
                Color32::from_rgb(0x0A, 0x7A, 0x33)
            }
        }
        // Neither of these is `WARN`. On the light panel `WARN` measures 2.81:1 — below
        // the 3:1 floor and a luminance twin of weak text; on the dark one it lands
        // within 0.03 of plain text. Both replacements are pulled away from `Live` *and*
        // from `Idle` in luminance, so the pair that matters most for a red-green
        // deficient viewer separates by brightness rather than by hue.
        Level::Attention => {
            if v.dark_mode {
                Color32::from_rgb(0xFF, 0x90, 0x48)
            } else {
                Color32::from_rgb(0x7A, 0x12, 0x00)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The width the status bar reserves is the width the row actually needs.
    ///
    /// The bar holds the lamps against its right-hand edge by padding with everything
    /// left over *minus* this, so the two have to agree. Counted from `Which::ALL` rather
    /// than written out, so a seventh lamp moves the padding with it instead of quietly
    /// pushing one off the edge of the window.
    #[test]
    fn the_row_is_as_wide_as_the_lamps_in_it() {
        let n = Which::ALL.len() as f32;
        assert_eq!(row_width(0.0), n * BOX_W, "the boxes");
        // And the gaps between them: one fewer than the lamps.
        assert_eq!(row_width(8.0) - row_width(0.0), (n - 1.0) * 8.0, "the gaps");
    }

    use trs80_core::{DiskConfig, EiConfig};
    use trs80_host::DiskSlot;

    fn bare() -> MachineConfig {
        MachineConfig::base_16k()
    }

    fn disked() -> MachineConfig {
        MachineConfig::ei_48k_disk()
    }

    /// `DiskSlot` has no `Default`, so this is the four-field literal spelled once.
    fn slot(label: &str, dirty: bool) -> DiskSlot {
        DiskSlot {
            label: label.into(),
            track: 17,
            write_protect: false,
            dirty,
        }
    }

    fn lvl(which: Which, cfg: &MachineConfig, d: &DiskView, c: &CassetteView) -> Level {
        level(which, cfg, d, c)
    }

    /// The whole point of the row: a bare keyboard unit says so at a glance.
    ///
    /// And the two that can never be absent are not, because neither is a card — the
    /// cassette port is on the keyboard unit and sound is a window setting. Asserting
    /// "every lamp is Absent" would have been the easy test and the wrong one.
    #[test]
    fn a_bare_machine_shows_its_missing_cards_and_only_those() {
        let (cfg, d, c) = (bare(), DiskView::default(), CassetteView::default());
        for which in [
            Which::Floppy,
            Which::Printer,
            Which::Rs232,
            Which::Clock,
            Which::Lowercase,
        ] {
            assert_eq!(lvl(which, &cfg, &d, &c), Level::Absent, "{which:?}");
        }
        for which in [Which::Cassette, Which::Sound] {
            assert_ne!(lvl(which, &cfg, &d, &c), Level::Absent, "{which:?}");
        }
    }

    /// The lowercase lamp follows the modification, and says different things about it.
    ///
    /// A modification is not a card: there is no `EiConfig` to consult and no preset that
    /// fits it, so this lamp reads a single flag that nothing else in the row reads.
    #[test]
    fn the_lowercase_lamp_follows_the_modification() {
        let (d, c) = (DiskView::default(), CassetteView::default());
        let off = bare();
        let on = MachineConfig {
            lowercase_mod: true,
            ..bare()
        };
        assert_eq!(lvl(Which::Lowercase, &off, &d, &c), Level::Absent);
        // `Idle`, never `Live`: `Live` is "fitted and carrying something", and a soldered
        // modification carries nothing.
        assert_eq!(lvl(Which::Lowercase, &on, &d, &c), Level::Idle);

        let (said_off, said_on) = (
            tip(Which::Lowercase, &off, &d, &c),
            tip(Which::Lowercase, &on, &d, &c),
        );
        assert_ne!(said_off, said_on, "both states said the same thing");
        // The half that is worth reading is what happens *without* it, because that is
        // the state someone is in when their lowercase arrives as spaces.
        assert!(said_off.contains("spaces"), "{said_off}");
        assert!(said_on.contains("lowercase"), "{said_on}");
    }

    /// A fitted controller with empty drives is `Idle`, not `Absent`.
    ///
    /// These are the two states the row exists to tell apart: "you have no disk system"
    /// and "you have one and have not put a disk in it" send you to completely different
    /// places, and the ROM's behaviour — waiting for a boot sector for ever — is
    /// identical in both.
    #[test]
    fn a_controller_with_no_disk_is_idle_rather_than_absent() {
        let cfg = disked();
        let d = DiskView {
            fitted: true,
            ..DiskView::default()
        };
        let c = CassetteView::default();
        assert_eq!(lvl(Which::Floppy, &cfg, &d, &c), Level::Idle);
        let tip = tip(Which::Floppy, &cfg, &d, &c);
        assert!(tip.contains("boot sector"), "{tip}");
    }

    #[test]
    fn a_disk_in_a_drive_lights_the_lamp_and_names_the_track() {
        let cfg = disked();
        let mut d = DiskView {
            fitted: true,
            ..DiskView::default()
        };
        d.drives[0] = Some(slot("trsdos.dsk", false));
        let c = CassetteView::default();
        assert_eq!(lvl(Which::Floppy, &cfg, &d, &c), Level::Live);
        let tip = tip(Which::Floppy, &cfg, &d, &c);
        assert!(
            tip.contains("trsdos.dsk") && tip.contains("track 17"),
            "{tip}"
        );
    }

    /// Unsaved writes outrank merely having a disk in.
    #[test]
    fn a_modified_disk_asks_to_be_looked_at() {
        let cfg = disked();
        let mut d = DiskView {
            fitted: true,
            ..DiskView::default()
        };
        d.drives[0] = Some(slot("work.dsk", true));
        let c = CassetteView::default();
        assert_eq!(lvl(Which::Floppy, &cfg, &d, &c), Level::Attention);
        assert!(tip(Which::Floppy, &cfg, &d, &c).contains("not saved"));
    }

    /// An armed recording is memory that a restart throws away, so it outranks a tape
    /// merely sitting in a deck — the same rule the window applies on exit.
    #[test]
    fn an_armed_recording_asks_to_be_looked_at() {
        let cfg = bare();
        let d = DiskView::default();
        let c = CassetteView {
            recording: Some(0),
            ..CassetteView::default()
        };
        assert_eq!(lvl(Which::Cassette, &cfg, &d, &c), Level::Attention);
        assert!(tip(Which::Cassette, &cfg, &d, &c).contains("not yet saved"));
    }

    /// Dropped transitions mean the capture is short and will be refused, which is worth
    /// saying before someone records for ten minutes and then tries to save it.
    #[test]
    fn a_recording_that_lost_transitions_says_it_cannot_be_saved() {
        let cfg = bare();
        let d = DiskView::default();
        let c = CassetteView {
            dropped: 143,
            ..CassetteView::default()
        };
        assert_eq!(lvl(Which::Cassette, &cfg, &d, &c), Level::Attention);
        let tip = tip(Which::Cassette, &cfg, &d, &c);
        assert!(
            tip.contains("143") && tip.contains("cannot be saved"),
            "{tip}"
        );
    }

    /// The three printer states are distinguishable, and none of them claims traffic.
    ///
    /// `Capturing` is a wiring question — the card is set to collect bytes — not a report
    /// that any have arrived. Printed bytes leave as events into a ring this window never
    /// drains, so a count does not exist, and the tooltip has to say so rather than let
    /// a lit lamp imply one.
    #[test]
    fn the_printer_lamp_says_what_is_fitted_and_never_claims_traffic() {
        let (d, c) = (DiskView::default(), CassetteView::default());
        let off = bare();
        let fitted = MachineConfig {
            ei: Some(EiConfig {
                printer_port: true,
                ..EiConfig::default()
            }),
            ..MachineConfig::ei_32k()
        };
        let capturing = MachineConfig {
            printer: trs80_core::PrinterConfig::Capture,
            ..fitted.clone()
        };
        assert_eq!(lvl(Which::Printer, &off, &d, &c), Level::Absent);
        assert_eq!(lvl(Which::Printer, &fitted, &d, &c), Level::Idle);
        assert_eq!(lvl(Which::Printer, &capturing, &d, &c), Level::Live);
        for cfg in [&off, &fitted, &capturing] {
            assert!(
                tip(Which::Printer, cfg, &d, &c).contains("not whether anything has been printed"),
                "the printer tooltip must not imply a byte count"
            );
        }
    }

    /// A drive that is not on the cable is absent, not empty.
    ///
    /// Listing four "empty" drives on a two-drive machine sends someone looking for a
    /// disk to put in a drive that does not exist.
    #[test]
    fn only_drives_that_exist_are_listed_as_empty() {
        let cfg = MachineConfig {
            ei: Some(EiConfig {
                disk: DiskConfig::TWO_DRIVES,
                ..EiConfig::default()
            }),
            ..MachineConfig::ei_48k()
        };
        let d = DiskView {
            fitted: true,
            ..DiskView::default()
        };
        let tip = tip(Which::Floppy, &cfg, &d, &CassetteView::default());
        assert!(tip.contains("2 drives"), "{tip}");
        assert!(
            !tip.contains("drive 2"),
            "a drive that is not fitted was listed: {tip}"
        );
    }

    /// A controller with no drives on the cable must not claim it has some.
    #[test]
    fn a_controller_with_no_drives_does_not_invent_them() {
        let cfg = MachineConfig {
            ei: Some(EiConfig {
                disk: DiskConfig {
                    fitted: true,
                    ..DiskConfig::NONE
                },
                ..EiConfig::default()
            }),
            ..MachineConfig::ei_48k()
        };
        let d = DiskView {
            fitted: true,
            ..DiskView::default()
        };
        let tip = tip(Which::Floppy, &cfg, &d, &CassetteView::default());
        assert!(tip.contains("0 drives"), "{tip}");
    }

    /// A dim lamp with no explanation is the worst of both worlds: it says something is
    /// missing and gives no way to find out what or how to fix it.
    #[test]
    fn every_lamp_says_something_in_every_state() {
        let (d, c) = (DiskView::default(), CassetteView::default());
        // The third is not a preset: no preset fits the lowercase modification, so
        // without building one here the fitted half of that lamp's tooltip would never
        // once be rendered by a test.
        let lowercase = MachineConfig {
            lowercase_mod: true,
            ..disked()
        };
        for cfg in [bare(), disked(), lowercase] {
            for which in Which::ALL {
                let tip = tip(which, &cfg, &d, &c);
                assert!(!tip.trim().is_empty(), "{which:?} said nothing");
                assert!(
                    tip.contains("click to open"),
                    "{which:?} does not say where it goes"
                );
                // Every lamp draws something: an icon, or — for the one lamp whose
                // subject is a letterform — a letter.
                assert!(
                    which.icon().is_some() || which.letter().is_some(),
                    "{which:?} has nothing to draw"
                );
            }
        }
    }

    /// The motor must not drive the level, or the lamps strobe.
    ///
    /// The floppy one-shot and the cassette relay toggle many times a second. A lamp
    /// wired to them would blink at whatever rate the software polls, which reads as a
    /// fault rather than as information. The motor belongs in the tooltip, which is only
    /// built while someone is looking at it.
    #[test]
    fn the_motor_changes_the_words_but_never_the_level() {
        let cfg = disked();
        let mut d = DiskView {
            fitted: true,
            ..DiskView::default()
        };
        d.drives[0] = Some(slot("trsdos.dsk", false));
        let c = CassetteView::default();

        let stopped = lvl(Which::Floppy, &cfg, &d, &c);
        let words_stopped = tip(Which::Floppy, &cfg, &d, &c);
        d.motor = true;
        assert_eq!(
            lvl(Which::Floppy, &cfg, &d, &c),
            stopped,
            "the motor moved the lamp"
        );
        assert_ne!(
            tip(Which::Floppy, &cfg, &d, &c),
            words_stopped,
            "the motor should still show in the tooltip"
        );

        let mut c = CassetteView::default();
        c.decks[0] = Some(("game.cas".into(), 12.4));
        let quiet = lvl(Which::Cassette, &cfg, &d, &c);
        c.motor = true;
        assert_eq!(lvl(Which::Cassette, &cfg, &d, &c), quiet);
    }

    /// The four levels have to be tellable apart by eye, in both themes.
    ///
    /// This is the test the obvious palette would have failed. `RichText::strong()`
    /// changes colour only, never weight, and `WARN` against the light panel is 2.81:1 —
    /// a luminance twin of weak text at 2.87:1 — so "look at this" and "not fitted" would
    /// have differed by hue alone on a thirteen-pixel glyph carrying the whole message.
    /// 3:1 is the floor for a graphic that is not text.
    #[test]
    fn lamp_colours_are_far_enough_apart_to_read() {
        fn channel(c: u8) -> f32 {
            let c = c as f32 / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        // `Color32` is premultiplied, so a partly transparent colour has to be laid over
        // the panel before it can be measured — which is exactly what `weak_text_color`
        // returns.
        fn over(fg: Color32, bg: Color32) -> [u8; 3] {
            let a = 1.0 - fg.a() as f32 / 255.0;
            [
                (fg.r() as f32 + bg.r() as f32 * a) as u8,
                (fg.g() as f32 + bg.g() as f32 * a) as u8,
                (fg.b() as f32 + bg.b() as f32 * a) as u8,
            ]
        }
        fn luminance(c: [u8; 3]) -> f32 {
            0.2126 * channel(c[0]) + 0.7152 * channel(c[1]) + 0.0722 * channel(c[2])
        }
        fn contrast(fg: Color32, bg: Color32) -> f32 {
            let (a, b) = (luminance(over(fg, bg)), luminance([bg.r(), bg.g(), bg.b()]));
            let (hi, lo) = if a > b { (a, b) } else { (b, a) };
            (hi + 0.05) / (lo + 0.05)
        }

        for v in [Visuals::light(), Visuals::dark()] {
            let bg = v.panel_fill;
            let name = if v.dark_mode { "dark" } else { "light" };
            for level in [Level::Idle, Level::Live, Level::Attention] {
                let ratio = contrast(color(level, &v), bg);
                assert!(
                    ratio >= 3.0,
                    "{name}: {level:?} is only {ratio:.2}:1 against the panel"
                );
            }
            // And they carry different amounts of light, so none of the three relies on
            // hue alone. `Live` and `Attention` are held to a wider gap than the rest:
            // green against red is precisely the pair a deuteranope cannot separate, so
            // brightness has to do that work by itself.
            let idle = luminance(over(color(Level::Idle, &v), bg));
            let live = luminance(over(color(Level::Live, &v), bg));
            let attention = luminance(over(color(Level::Attention, &v), bg));
            let absent = luminance(over(color(Level::Absent, &v), bg));
            let panel = luminance([bg.r(), bg.g(), bg.b()]);
            assert!(
                (live - attention).abs() > 0.04,
                "{name}: live {live:.4} and attention {attention:.4} are too close, and \
                 green against red is the one pair that must not rely on hue"
            );
            for (a, an, b, bn) in [
                (idle, "idle", live, "live"),
                (idle, "idle", attention, "attention"),
            ] {
                assert!(
                    (a - b).abs() > 0.02,
                    "{name}: {an} {a:.4} and {bn} {b:.4} are luminance twins"
                );
            }
            // Absent has to recede toward the panel further than idle does.
            assert!(
                (absent - panel).abs() < (idle - panel).abs(),
                "{name}: absent is not dimmer than idle"
            );
        }
    }
}
