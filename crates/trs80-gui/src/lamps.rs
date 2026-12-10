//! A row of lamps: what this machine has, and what is in it.
//!
//! Answering that used to mean opening the settings window and reading four tabs. The
//! disk panel knew — it says "no floppy controller fitted" and "no disk in any drive" —
//! but it says so in the *other* window, so its most useful sentence was invisible to
//! exactly the person who needed it.
//!
//! Which lamp is lit, and why, is decided in [`trs80_host::lamps`], for the phones as well.
//! What is here is this window's own: the icons, the colours, the tooltips and the tab a click
//! opens. [`lit`] passes this window's Sound box as the sound lamp's switch.
//!
//! Pure, in the shape [`trs80_host::restart`] and [`crate::settings::model`] already
//! establish: deciding what a lamp says needs no `Ui`, no `Session` and no window. The
//! arguments are deliberately narrow — `&MachineConfig`, `&DiskView`, `&CassetteView`
//! rather than the `&MachineView` they all come from — because `MachineView` has no
//! `Default` and a kilobyte of video RAM inline, and a test should not have to build a
//! machine to ask whether the RS-232 lamp is lit.
//!
//! ## Drawn, not typed
//!
//! The icons come from `icons`, which paints them from lines and arcs. They were
//! emoji until the toolbar arrived with drawn ones beside them, and the change fixed more
//! than the mismatch: the printer lamp had been a sheet of paper because no font egui
//! bundles carries a printer, and the whole set had been restricted to one font because
//! another renders at the wrong scale — and did not render at all on the machine this was
//! written for.
//!
//! ## Presence in the level, activity in the flash
//!
//! A lamp's **level** is driven by what is *in* the machine, never by the motor lines. The
//! floppy one-shot and the cassette relay toggle many times a second, so a level wired to
//! them would strobe — and an icon whose brightness meant "a disk is being read" would
//! lose the thing it is actually there to say, which is "there is a disk". The motor, the
//! density and the side are live in the tooltip, where they can change as fast as they
//! like.
//!
//! Activity is a **second channel**: the same icon, painted amber, while the CPU has
//! touched that device in the last tenth of a second. That leaves [`Level`] with the four
//! variants it had — a flash is not a fifth brightness — so "what is in the machine" and
//! "what the machine is doing" cannot crowd each other out. Read
//! [`lit`] for both at once; [`trs80_host::lamps::level`] answers the first on its own.
//!
//! The clock is the one lamp whose flash is not driven by the CPU at all: nothing
//! *accesses* a 40 Hz crystal. It blinks on its own every hundredth tick, which is what
//! makes a fitted clock visibly different from a fitted card that is doing nothing.
//!
//! This is why the module now takes a clock — [`Live`], three scalars — where before it
//! was a function of the machine's shape alone. It is still pure, and still needs no
//! `MachineView`: `Live::default()` is a stopped machine that has touched nothing.

use crate::icons::Icon;
use crate::settings::model::Printer;
use crate::settings::setup::Tab;
use eframe::egui::{Color32, Visuals};
use trs80_core::MachineConfig;
use trs80_host::{CassetteView, DiskView, EndpointKind, PrinterView, SerialView};

/// The green-screen phosphor, reused as "this is live" on a dark theme.
use crate::GREEN;

use trs80_host::lamps::drives_present;
pub use trs80_host::lamps::{Level, Lit, Live, Which};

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

/// What only this window draws for a lamp: its icon or letter, and the tab it opens.
///
/// A trait because [`Which`] is `trs80-host`'s, shared with the phones, which draw their own.
pub(crate) trait Drawn {
    fn icon(self) -> Option<Icon>;
    fn letter(self) -> Option<&'static str>;
    fn tab(self) -> Tab;
}

impl Drawn for Which {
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
    fn icon(self) -> Option<Icon> {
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
    fn letter(self) -> Option<&'static str> {
        match self {
            Which::Lowercase => Some("a"),
            _ => None,
        }
    }

    /// The tab that configures this, opened when the lamp is clicked.
    fn tab(self) -> Tab {
        match self {
            // The printer goes to Storage, where what it printed is: the question a lit
            // printer lamp raises is "what did it print", not "what is fitted". The RS-232
            // card likewise, where what it is plugged into and what it sent are.
            Which::Floppy | Which::Cassette | Which::Sound | Which::Printer | Which::Rs232 => {
                Tab::Storage
            }
            Which::Clock | Which::Lowercase => Tab::Machine,
        }
    }
}

/// What a lamp is doing, for the colour: [`trs80_host::lamps::level`], with this window's Sound
/// box as the sound lamp's switch. The window asks [`lit`]; the tests ask this.
#[cfg(test)]
pub fn level(
    which: Which,
    cfg: &MachineConfig,
    disk: &DiskView,
    cas: &CassetteView,
    serial: &SerialView,
) -> Level {
    trs80_host::lamps::level(which, cfg, disk, cas, serial, cas.audio_on)
}

/// Everything about how a lamp is drawn: [`trs80_host::lamps::lit`], with this window's Sound
/// box as the sound lamp's switch.
pub fn lit(
    which: Which,
    cfg: &MachineConfig,
    disk: &DiskView,
    cas: &CassetteView,
    serial: &SerialView,
    live: Live,
) -> Lit {
    trs80_host::lamps::lit(which, cfg, disk, cas, serial, cas.audio_on, live)
}

/// The whole tooltip, several lines.
///
/// Built on demand inside the hover closure, never per frame: the status bar redraws
/// every 16 ms and six freshly formatted strings a frame is pure garbage.
///
/// These are the lamps' own words rather than the panels', which means they *can* drift
/// from the panel that says the same thing — only [`Printer::describe`] is structurally
/// shared. Worth knowing rather than papering over.
pub fn tip(
    which: Which,
    cfg: &MachineConfig,
    disk: &DiskView,
    cas: &CassetteView,
    printer: &PrinterView,
    serial: &SerialView,
) -> String {
    let mut lines: Vec<String> = Vec::new();
    match which {
        Which::Floppy => {
            if !disk.fitted {
                lines.push(crate::text::NO_CONTROLLER.into());
                lines.push(crate::text::FIT_CONTROLLER.into());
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
                        // send someone looking for a disk to put in it. Asked of each drive,
                        // not counted: with drives 0 and 2, a count named drive 1.
                        None if cfg.has_drive(i) => lines.push(format!("drive {i} empty")),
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
                lines.push(crate::text::controller_readout(disk));
                for (i, slot) in disk.drives.iter().enumerate() {
                    if slot.as_ref().is_some_and(|d| d.dirty) {
                        lines.push(format!("drive {i} has unsaved changes"));
                    }
                }
            }
        }
        Which::Cassette => {
            for (i, deck) in cas.decks.iter().enumerate() {
                match deck {
                    Some((label, at)) => lines.push(format!("deck {i} {label} at {at:.1}s")),
                    // Deck 1 is the Expansion Interface's: without one it is not empty, it is
                    // not there.
                    None if cfg.has_deck(i) => lines.push(format!("deck {i} empty")),
                    None => {}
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
            let fitted = Printer::of(cfg);
            lines.push(Printer::describe(fitted).into());
            // A count now, because there is one: the host keeps what was printed, and the
            // Storage tab shows it. Only while capturing, the one state that keeps anything.
            if fitted == Printer::Capturing {
                lines.push(match printer.held {
                    0 => "nothing printed yet".into(),
                    1 => "1 byte printed, kept on the Storage tab".into(),
                    n => format!("{n} bytes printed, kept on the Storage tab"),
                });
            }
            lines.push(
                "the level says what is fitted; the flash says the port was just used, and \
                 the ready poll flashes too, so a port with nothing listening flashes for as \
                 long as LPRINT waits"
                    .into(),
            );
        }
        Which::Rs232 => {
            if cfg.ei.is_some_and(|e| e.rs232) {
                lines.push("RS-232 card fitted, on ports E8–EB".into());
                lines.push(
                    match serial.endpoint {
                        EndpointKind::None => "plugged into nothing",
                        EndpointKind::Loopback => "plugged into a loopback plug",
                        EndpointKind::Tcp => "plugged into a socket, with a peer on it",
                        EndpointKind::Listening => "listening for a caller",
                        EndpointKind::Closed => "the peer hung up: the line is dead",
                    }
                    .into(),
                );
                lines.push(format!(
                    "{} sent, {} received",
                    serial.sent, serial.received
                ));
                lines.push("what it is plugged into is chosen on the Storage tab".into());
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
    // Sound is switched in that tab, so it is no "readout, not a setting"; the others are.
    lines.push(match which {
        Which::Sound => format!(
            "click to open {}, where the sound is switched on and off",
            which.tab().title()
        ),
        _ => format!(
            "a readout of the running machine, not a setting · click to open {}",
            which.tab().title()
        ),
    });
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

/// The colour a flashing lamp burns, over the top of whatever its level would have been.
///
/// Amber, and the exact shade is forced rather than chosen. A drive light is yellow, so
/// yellow is what was asked for — and pure yellow measures **1.01:1** against the light
/// panel, which is invisible. `lamp_colours_are_far_enough_apart_to_read` holds this row to
/// a 3:1 floor, the same floor every other lamp in it clears, and these are the darkest
/// amber on the light theme and the brightest on the dark one that do: `#9E7400` at 3.99:1
/// and `#FFC83C` at 11.14:1. `#FFD700` (gold, 1.32:1) and `#E6A800` (1.98:1) were both
/// tried on the light panel and both fail it.
///
/// It replaces the level's colour rather than blending with it. A flash has to be legible
/// on top of all four levels, and a blend against `Absent` — which is 0.3 alpha — would
/// land somewhere different every time.
pub fn flash(v: &Visuals) -> Color32 {
    if v.dark_mode {
        Color32::from_rgb(0xFF, 0xC8, 0x3C)
    } else {
        Color32::from_rgb(0x9E, 0x74, 0x00)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trs80_core::{Activity, CYCLES_PER_RTC_TICK};
    use trs80_host::lamps::FLASH_CYCLES;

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
    use trs80_host::SerialView;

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
        level(which, cfg, d, c, &SerialView::default())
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
            tip(
                Which::Lowercase,
                &off,
                &d,
                &c,
                &PrinterView::default(),
                &SerialView::default(),
            ),
            tip(
                Which::Lowercase,
                &on,
                &d,
                &c,
                &PrinterView::default(),
                &SerialView::default(),
            ),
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
        let tip = tip(
            Which::Floppy,
            &cfg,
            &d,
            &c,
            &PrinterView::default(),
            &SerialView::default(),
        );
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
        let tip = tip(
            Which::Floppy,
            &cfg,
            &d,
            &c,
            &PrinterView::default(),
            &SerialView::default(),
        );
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
        assert!(tip(
            Which::Floppy,
            &cfg,
            &d,
            &c,
            &PrinterView::default(),
            &SerialView::default()
        )
        .contains("has unsaved changes"));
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
        assert!(tip(
            Which::Cassette,
            &cfg,
            &d,
            &c,
            &PrinterView::default(),
            &SerialView::default()
        )
        .contains("not yet saved"));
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
        let tip = tip(
            Which::Cassette,
            &cfg,
            &d,
            &c,
            &PrinterView::default(),
            &SerialView::default(),
        );
        assert!(
            tip.contains("143") && tip.contains("cannot be saved"),
            "{tip}"
        );
    }

    /// The three printer states are distinguishable, and only a capturing printer counts.
    ///
    /// `Capturing` is a wiring question — the card is set to collect bytes — not a report
    /// that any have arrived, and that is what the level says. The flash says the port was
    /// touched, which is a different claim and an honest one. The count comes from what the
    /// host keeps of the printout, so it is there only while capturing, the one state that
    /// keeps anything; a fitted port with nothing listening must not seem to have printed.
    ///
    /// This test once required the tooltip to rule a count out, because printed bytes went
    /// into a queue this window never drained. The host keeps them now and the Storage tab
    /// shows them, so the count is true and the tooltip gives it.
    #[test]
    fn the_printer_lamp_says_what_is_fitted_and_counts_what_is_kept() {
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
        let printed = PrinterView {
            held: 12,
            dropped: 0,
        };
        assert!(
            tip(
                Which::Printer,
                &capturing,
                &d,
                &c,
                &printed,
                &SerialView::default()
            )
            .contains("12 bytes printed"),
            "a capturing printer counts what it kept"
        );
        for cfg in [&off, &fitted] {
            assert!(
                !tip(
                    Which::Printer,
                    cfg,
                    &d,
                    &c,
                    &printed,
                    &SerialView::default()
                )
                .contains("printed,"),
                "a printer that keeps nothing claimed a count"
            );
        }
        assert_eq!(
            Which::Printer.tab(),
            Tab::Storage,
            "the lamp opens the printout"
        );

        // A strobe flashes a fitted port and not an absent one, whatever the stamp says.
        let busy = Live {
            now: 1_000,
            activity: Activity {
                printer: Some(1_000),
                ..Activity::default()
            },
            paused: false,
        };
        assert!(
            lit(
                Which::Printer,
                &fitted,
                &d,
                &c,
                &SerialView::default(),
                busy
            )
            .flashing
        );
        assert!(
            lit(
                Which::Printer,
                &capturing,
                &d,
                &c,
                &SerialView::default(),
                busy
            )
            .flashing
        );
        assert!(
            !lit(Which::Printer, &off, &d, &c, &SerialView::default(), busy).flashing,
            "a machine with no printer port flashed one"
        );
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
        let tip = tip(
            Which::Floppy,
            &cfg,
            &d,
            &CassetteView::default(),
            &PrinterView::default(),
            &SerialView::default(),
        );
        assert!(tip.contains("2 drives"), "{tip}");
        assert!(
            !tip.contains("drive 2"),
            "a drive that is not fitted was listed: {tip}"
        );
    }

    /// Drives are listed by which are on the cable, not by how many: with drives 0 and 2, the
    /// tip said drive 1 was empty and never mentioned drive 2. And deck 1, which needs the
    /// Expansion Interface, is not listed as empty on a machine without one.
    #[test]
    fn drives_and_decks_are_listed_by_which_are_there() {
        let mut disk = DiskConfig::TWO_DRIVES;
        disk.drives[1].present = false;
        disk.drives[2].present = true;
        let cfg = MachineConfig {
            ei: Some(EiConfig {
                disk,
                ..EiConfig::default()
            }),
            ..MachineConfig::ei_48k()
        };
        let d = DiskView {
            fitted: true,
            ..DiskView::default()
        };
        let none = (
            CassetteView::default(),
            PrinterView::default(),
            SerialView::default(),
        );
        let floppy = tip(Which::Floppy, &cfg, &d, &none.0, &none.1, &none.2);
        assert!(floppy.contains("drive 0 empty"), "{floppy}");
        assert!(floppy.contains("drive 2 empty"), "{floppy}");
        assert!(!floppy.contains("drive 1"), "{floppy}");

        let bare = MachineConfig::base_16k();
        let cassette = tip(Which::Cassette, &bare, &d, &none.0, &none.1, &none.2);
        assert!(cassette.contains("deck 0 empty"), "{cassette}");
        assert!(!cassette.contains("deck 1"), "{cassette}");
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
        let tip = tip(
            Which::Floppy,
            &cfg,
            &d,
            &CassetteView::default(),
            &PrinterView::default(),
            &SerialView::default(),
        );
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
                let tip = tip(
                    which,
                    &cfg,
                    &d,
                    &c,
                    &PrinterView::default(),
                    &SerialView::default(),
                );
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
        let words_stopped = tip(
            Which::Floppy,
            &cfg,
            &d,
            &c,
            &PrinterView::default(),
            &SerialView::default(),
        );
        d.motor = true;
        assert_eq!(
            lvl(Which::Floppy, &cfg, &d, &c),
            stopped,
            "the motor moved the lamp"
        );
        assert_ne!(
            tip(
                Which::Floppy,
                &cfg,
                &d,
                &c,
                &PrinterView::default(),
                &SerialView::default()
            ),
            words_stopped,
            "the motor should still show in the tooltip"
        );

        let mut c = CassetteView::default();
        c.decks[0] = Some(("game.cas".into(), 12.4));
        let quiet = lvl(Which::Cassette, &cfg, &d, &c);
        c.motor = true;
        assert_eq!(lvl(Which::Cassette, &cfg, &d, &c), quiet);
    }

    /// A stamp holds the lamp lit while the transfer runs, and lets it go afterwards.
    ///
    /// The requirement behind "polling counts": a real drive light stays on for a whole
    /// load rather than blinking at whatever rate the driver polls. Because every access
    /// re-stamps, that falls out of a window measured from the *last* access — so this walks
    /// three window lengths, re-stamping in the middle of the second, and checks the lamp
    /// never goes dark until the accesses stop.
    #[test]
    fn a_transfer_holds_the_lamp_lit() {
        let cfg = disked();
        let d = DiskView {
            fitted: true,
            ..DiskView::default()
        };
        let c = CassetteView::default();
        let at = |now: u64, stamp: u64| {
            lit(
                Which::Floppy,
                &cfg,
                &d,
                &c,
                &SerialView::default(),
                Live {
                    now,
                    activity: Activity {
                        floppy: Some(stamp),
                        ..Activity::default()
                    },
                    paused: false,
                },
            )
            .flashing
        };

        // One access, and the window closing behind it.
        assert!(at(0, 0), "the access itself");
        assert!(at(FLASH_CYCLES - 1, 0), "still inside the window");
        assert!(!at(FLASH_CYCLES, 0), "the window should have closed");
        assert!(!at(FLASH_CYCLES * 3, 0), "and stayed closed");

        // A transfer: an access in each window keeps it lit across all three.
        for step in 0..3 {
            let stamp = FLASH_CYCLES * step;
            for ahead in [0, FLASH_CYCLES / 2, FLASH_CYCLES - 1] {
                assert!(
                    at(stamp + ahead, stamp),
                    "a transfer went dark {ahead} cycles after an access"
                );
            }
        }
        // And a tenth of a second after the last one, it goes out.
        assert!(!at(FLASH_CYCLES * 3, FLASH_CYCLES * 2));
    }

    /// Only the device that was touched flashes.
    ///
    /// The lamp-to-stamp wiring is a seven-arm match, and a copy-paste in it would light
    /// the wrong lamp — which is worse than lighting none, because it reads as information.
    #[test]
    fn only_the_device_that_was_touched_flashes() {
        let mut cfg = disked();
        cfg.lowercase_mod = true;
        let ei = cfg.ei.as_mut().unwrap();
        ei.rs232 = true;
        ei.printer_port = true;
        cfg.printer = trs80_core::PrinterConfig::Capture;
        let d = DiskView {
            fitted: true,
            ..DiskView::default()
        };
        let c = CassetteView::default();

        for (which, stamp) in [
            (
                Which::Floppy,
                Activity {
                    floppy: Some(10),
                    ..Activity::default()
                },
            ),
            (
                Which::Cassette,
                Activity {
                    cassette: Some(10),
                    ..Activity::default()
                },
            ),
            (
                Which::Printer,
                Activity {
                    printer: Some(10),
                    ..Activity::default()
                },
            ),
            (
                Which::Rs232,
                Activity {
                    rs232: Some(10),
                    ..Activity::default()
                },
            ),
            (
                Which::Sound,
                Activity {
                    sound: Some(10),
                    ..Activity::default()
                },
            ),
        ] {
            let live = Live {
                now: 10,
                activity: stamp,
                paused: false,
            };
            for other in Which::ALL {
                let flashing = lit(other, &cfg, &d, &c, &SerialView::default(), live).flashing;
                // The clock is exempt: it blinks on its own clock, not on a stamp, and at
                // `now = 10` it is inside its own blink.
                if other == Which::Clock {
                    continue;
                }
                assert_eq!(
                    flashing,
                    other == which,
                    "a stamp for {which:?} made {other:?} flash {flashing}"
                );
            }
        }
    }

    /// The clock blinks every hundredth tick, and only when one is fitted.
    ///
    /// The one lamp whose flash is not an access: nothing touches a crystal, and the read of
    /// `37E0` that acknowledges its interrupt is deliberately unstamped because a handler
    /// does it forty times a second. So it is a function of the clock alone — which also
    /// means two windows on the same machine blink together.
    #[test]
    fn the_clock_blinks_every_hundredth_tick() {
        let with = MachineConfig::ei_48k();
        assert!(with.ei.unwrap().rtc, "ei_48k should fit a clock");
        let (d, c) = (DiskView::default(), CassetteView::default());
        let at = |cfg: &MachineConfig, now: u64| {
            lit(
                Which::Clock,
                cfg,
                &d,
                &c,
                &SerialView::default(),
                Live {
                    now,
                    ..Live::default()
                },
            )
            .flashing
        };

        let period = CYCLES_PER_RTC_TICK * 100;
        assert!(at(&with, 0), "the blink should start on a hundredth tick");
        assert!(at(&with, FLASH_CYCLES - 1), "and last a whole window");
        assert!(!at(&with, FLASH_CYCLES), "and then stop");
        // The ninety-nine ticks in between are dark.
        for tick in 4..100 {
            assert!(
                !at(&with, CYCLES_PER_RTC_TICK * tick),
                "tick {tick} should not blink"
            );
        }
        assert!(at(&with, period), "and the hundredth blinks again");
        assert!(at(&with, period * 7 + 12), "and every hundredth after that");

        // No clock, no blink — however the cycles fall.
        for now in [0, FLASH_CYCLES / 2, period, period * 3] {
            assert!(
                !at(&bare(), now),
                "a machine with no real-time clock blinked at {now}"
            );
        }
    }

    /// A lamp for hardware that is not fitted never flashes.
    ///
    /// The stamp should never be set for an absent card — the core gates every one on the
    /// card being there — but a dimmed icon painted amber is a plain contradiction, and the
    /// lamp is the wrong place to be relying on the core for it.
    #[test]
    fn an_absent_lamp_never_flashes() {
        let cfg = bare();
        let (d, c) = (DiskView::default(), CassetteView::default());
        // Every stamp set, on a machine that has none of the hardware.
        let live = Live {
            now: 100,
            activity: Activity {
                floppy: Some(100),
                cassette: Some(100),
                sound: Some(100),
                rs232: Some(100),
                printer: Some(100),
            },
            paused: false,
        };
        for which in Which::ALL {
            let got = lit(which, &cfg, &d, &c, &SerialView::default(), live);
            if got.level == Level::Absent {
                assert!(!got.flashing, "{which:?} is absent and flashing");
            }
        }
        // And the two that can never be absent on this machine do flash, so the assertion
        // above is not vacuously true of the whole row.
        assert!(lit(Which::Cassette, &cfg, &d, &c, &SerialView::default(), live).flashing);
        assert!(lit(Which::Sound, &cfg, &d, &c, &SerialView::default(), live).flashing);
    }

    /// A paused machine flashes nothing.
    ///
    /// Its clock is stopped, so `now` never advances: whatever was lit at the moment of the
    /// pause would stay lit for ever, and the clock lamp would freeze mid-blink or mid-gap
    /// depending on where the pause fell. A still row is the honest picture of a still
    /// machine, and the toolbar's Pause button already says why.
    #[test]
    fn a_paused_machine_flashes_nothing() {
        let mut cfg = MachineConfig::ei_48k_disk();
        cfg.ei.as_mut().unwrap().rs232 = true;
        let d = DiskView {
            fitted: true,
            ..DiskView::default()
        };
        let c = CassetteView::default();
        let live = Live {
            now: 0,
            activity: Activity {
                floppy: Some(0),
                cassette: Some(0),
                sound: Some(0),
                rs232: Some(0),
                printer: Some(0),
            },
            paused: true,
        };
        for which in Which::ALL {
            assert!(
                !lit(which, &cfg, &d, &c, &SerialView::default(), live).flashing,
                "{which:?} flashed on a paused machine"
            );
        }
        // Running, the same machine at the same instant flashes — otherwise this test would
        // pass with the flash never implemented at all.
        let running = Live {
            paused: false,
            ..live
        };
        assert!(lit(Which::Floppy, &cfg, &d, &c, &SerialView::default(), running).flashing);
        assert!(lit(Which::Clock, &cfg, &d, &c, &SerialView::default(), running).flashing);
    }

    /// The lowercase lamp never flashes: it is solder, and there is nothing to access.
    #[test]
    fn a_soldered_modification_has_no_traffic() {
        let cfg = MachineConfig {
            lowercase_mod: true,
            ..bare()
        };
        let (d, c) = (DiskView::default(), CassetteView::default());
        let got = lit(
            Which::Lowercase,
            &cfg,
            &d,
            &c,
            &SerialView::default(),
            Live {
                now: 0,
                activity: Activity {
                    floppy: Some(0),
                    cassette: Some(0),
                    sound: Some(0),
                    rs232: Some(0),
                    printer: Some(0),
                },
                paused: false,
            },
        );
        assert_eq!(got.level, Level::Idle, "it is still fitted");
        assert!(!got.flashing);
    }

    /// The level is untouched by activity, which is what makes the flash a second channel.
    ///
    /// `Level` gained no variant for this. A dirty disk stays `Attention` while it is being
    /// written, so "look at this" and "this is moving" are both visible at once instead of
    /// one overwriting the other.
    #[test]
    fn a_flash_never_moves_the_level() {
        let cfg = disked();
        let mut d = DiskView {
            fitted: true,
            ..DiskView::default()
        };
        d.drives[0] = Some(slot("trsdos.dsk", true));
        let c = CassetteView::default();
        let live = Live {
            now: 500,
            activity: Activity {
                floppy: Some(500),
                ..Activity::default()
            },
            paused: false,
        };
        let got = lit(Which::Floppy, &cfg, &d, &c, &SerialView::default(), live);
        assert_eq!(got.level, Level::Attention, "the flash ate the level");
        assert!(got.flashing);
        assert_eq!(
            got.level,
            level(Which::Floppy, &cfg, &d, &c, &SerialView::default())
        );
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
            // The flash is held to the same floor, and this is the assertion that chose its
            // shade. A drive light is yellow, and pure yellow is 1.01:1 against the light
            // panel — invisible. `#FFD700` is 1.32:1 and `#E6A800` is 1.98:1; both fail.
            let ratio = contrast(flash(&v), bg);
            assert!(
                ratio >= 3.0,
                "{name}: the flash is only {ratio:.2}:1 against the panel — pure yellow is \
                 1.01:1 on the light one, which is why this is amber"
            );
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
            // And the flash separates from every level it can paint over. It replaces the
            // colour rather than blending with it, so a flashing `Live` lamp that measured
            // the same as a steady one would be a flash nobody could see — which is the
            // failure mode with no visible symptom, since the icon would still be there.
            let flashing = luminance(over(flash(&v), bg));
            for (level, at) in [
                (Level::Idle, idle),
                (Level::Live, live),
                (Level::Attention, attention),
            ] {
                assert!(
                    (flashing - at).abs() > 0.02,
                    "{name}: the flash {flashing:.4} and {level:?} {at:.4} are luminance \
                     twins, so that lamp would not visibly flash"
                );
            }
        }
    }
}
