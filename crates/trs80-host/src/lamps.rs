//! The row of lamps: what the machine has, and what it is doing.
//!
//! Seven lamps, in the order of the machine they describe: the cards on the Expansion
//! Interface, then the modification to the keyboard unit, then the one that is a setting of the
//! front end rather than anything the machine has.
//!
//! The desktop window and both phones draw this row, and each used to decide it for itself: the
//! same enums, the same flash length and the same three gates, written in `trs80-gui` and again
//! in the bridge. Here once; each front end keeps what is its own, the icons, the colours and the
//! words a tooltip or a tap says.
//!
//! ## Presence in the level, activity in the flash
//!
//! A lamp's [`Level`] is driven by what is *in* the machine, never by the motor lines. The
//! floppy one-shot and the cassette relay toggle many times a second, so a level wired to them
//! would strobe, and an icon whose brightness meant "a disk is being read" would lose the thing
//! it is there to say, which is "there is a disk".
//!
//! Activity is a second channel: the lamp flashes while the CPU has touched that device in the
//! last tenth of a second. Folding the two into one ramp would mean a disk that has been written
//! and not saved either stops saying so or stops saying it is moving, and both are worth seeing
//! at once. Read [`lit`] for both; [`level`] answers the first on its own.
//!
//! The clock is the one lamp whose flash is not driven by the CPU at all: nothing *accesses* a
//! 40 Hz crystal. It blinks on its own every hundredth tick, which is what makes a fitted clock
//! visibly different from a fitted card that is doing nothing.
//!
//! The arguments are narrow (`&MachineConfig`, `&DiskView` and the rest, not the `MachineView`
//! they come from) because `MachineView` has no `Default` and a kilobyte of video RAM inline,
//! and a test should not have to build a machine to ask whether the RS-232 lamp is lit.

use crate::setup::Printer;
use crate::{CassetteView, DiskView, EndpointKind, MachineView, SerialView};
use trs80_core::{Activity, MachineConfig, CYCLES_PER_RTC_TICK};

/// Which lamp. The row is [`Which::ALL`], in order, and the phones unpack it by that order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Which {
    Floppy = 0,
    Cassette,
    Printer,
    Rs232,
    Clock,
    /// Not a card: a modification to the keyboard unit itself. It sits after the cards on the
    /// Expansion Interface and before `Sound`.
    Lowercase,
    /// Not hardware at all: whether the front end is playing what the cassette port does.
    Sound,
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

/// How brightly a lamp burns.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Level {
    /// Not fitted. Still drawn, never hidden: a lamp that disappears cannot be asked *why* it
    /// is missing, and a row that reflows as the machine is reconfigured is worse than one that
    /// dims.
    Absent = 0,
    /// Fitted, with nothing in it.
    Idle,
    /// Fitted and carrying something.
    Live,
    /// Worth a second look: a disk written and not saved, an armed recording, a dialled peer
    /// that hung up.
    Attention,
}

impl Level {
    /// The state in a word or two, for a screen reader, which cannot hear the colour.
    pub fn word(self) -> &'static str {
        match self {
            Level::Absent => "not fitted",
            Level::Idle => "empty",
            Level::Live => "in use",
            Level::Attention => "needs a look",
        }
    }
}

/// How long a flash lasts, in **emulated** T-states: four clock ticks, about 100 ms.
///
/// Emulated, not wall clock, and that is a deliberate limitation. At Max speed a single isolated
/// byte is lit for well under a millisecond of real time and can be missed. A sustained transfer
/// reads correctly anyway, because every access re-stamps and the lamp stays lit, which is the
/// case that matters and is what a real drive light does.
///
/// Shared with the clock's blink, so every flash in the row is the same length: a lamp that
/// winked faster than the others would read as a different kind of signal.
pub const FLASH_CYCLES: u64 = CYCLES_PER_RTC_TICK * 4;

/// How often the clock lamp blinks: every hundredth tick, two and a half seconds. Counted off
/// the machine's own clock, so two front ends looking at one machine blink together.
const CLOCK_EVERY: u64 = 100;

/// What one lamp is doing right now: what the machine *has*, and what it is *doing*. A dirty
/// disk being written is `Attention` and flashing at once, and neither has to give way.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Lit {
    pub level: Level,
    pub flashing: bool,
}

/// The moving half of a lamp: the machine's clock, what it last touched, and whether it is
/// running. `Live::default()` is a stopped machine that has touched nothing, so a test can ask
/// about a flash without building one.
#[derive(Clone, Copy, Debug, Default)]
pub struct Live {
    /// The machine's cycle count, [`MachineView::cycles`].
    pub now: u64,
    pub activity: Activity,
    pub paused: bool,
}

impl Live {
    /// The moving half of `view`.
    pub fn of(view: &MachineView) -> Live {
        Live {
            now: view.cycles,
            activity: view.activity,
            paused: view.paused,
        }
    }
}

/// How many drives are on the cable.
///
/// From the configuration, never a constant: `DiskView::drives[i] == None` covers both "no such
/// drive" and "that drive is empty", so the view alone cannot tell them apart, and a controller
/// with no drives at all is a machine you can build.
pub fn drives_present(cfg: &MachineConfig) -> usize {
    cfg.ei
        .map(|e| e.disk.drives.iter().filter(|d| d.present).count())
        .unwrap_or(0)
}

/// What a lamp is, ignoring what it is doing.
///
/// `audio_on` is whether the front end is playing the cassette port: the desktop's
/// [`CassetteView::audio_on`], a phone's own switch.
pub fn level(
    which: Which,
    cfg: &MachineConfig,
    disk: &DiskView,
    cas: &CassetteView,
    serial: &SerialView,
    audio_on: bool,
) -> Level {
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
        // Never `Absent`. The cassette port is on the keyboard unit itself, not the Expansion
        // Interface, so there is no Model I without one: the configuration has no cassette
        // field at all.
        Which::Cassette => {
            if cas.recording.is_some() || cas.dropped > 0 {
                Level::Attention
            } else if cas.decks.iter().any(|d| d.is_some()) {
                Level::Live
            } else {
                Level::Idle
            }
        }
        // `Live` means the card is set to capture, which is a wiring question. It is not an
        // activity light: that is the flash's job.
        Which::Printer => match Printer::of(cfg) {
            Printer::None => Level::Absent,
            Printer::Fitted => Level::Idle,
            Printer::Capturing => Level::Live,
        },
        // `Live` when the card is plugged into something that answers, as the printer's is when
        // it captures. A dialled peer that hung up is worth a second look: the line is dead, and
        // what the machine sends now goes nowhere. A card plugged into nothing is `Idle`, which
        // is every phone's, since a phone attaches nothing to it.
        Which::Rs232 => match (cfg.ei.is_some_and(|e| e.rs232), serial.endpoint) {
            (false, _) => Level::Absent,
            (true, EndpointKind::Loopback | EndpointKind::Tcp) => Level::Live,
            (true, EndpointKind::Closed) => Level::Attention,
            (true, EndpointKind::None | EndpointKind::Listening) => Level::Idle,
        },
        Which::Clock => match cfg.ei.map(|e| e.rtc) {
            Some(true) => Level::Idle,
            _ => Level::Absent,
        },
        // `Idle` rather than `Live` when fitted, the same shape the cards use: `Live` is "fitted
        // and carrying something", and solder carries nothing.
        Which::Lowercase => match cfg.lowercase_mod {
            true => Level::Idle,
            false => Level::Absent,
        },
        // Also never `Absent`: a setting of the front end rather than a card. Off on every
        // launch, because the audio device is only opened when sound is switched on, which is
        // the point. "Why can I not hear anything" is a real question and this is where the
        // answer is.
        Which::Sound => match audio_on {
            true => Level::Live,
            false => Level::Idle,
        },
    }
}

/// Everything about how one lamp is drawn: its level, and whether it is flashing.
pub fn lit(
    which: Which,
    cfg: &MachineConfig,
    disk: &DiskView,
    cas: &CassetteView,
    serial: &SerialView,
    audio_on: bool,
    live: Live,
) -> Lit {
    let level = level(which, cfg, disk, cas, serial, audio_on);
    Lit {
        level,
        // Three gates, in one place rather than remembered at each call site. Hardware that is
        // not fitted cannot be busy: the core already refuses to stamp an absent card, but a
        // dimmed lamp flashing is a plain contradiction. And a paused machine flashes nothing,
        // because its clock is stopped: whatever was lit at the moment of the pause would stay
        // lit for ever, and the clock lamp would freeze mid-blink.
        flashing: level != Level::Absent && !live.paused && busy(which, live),
    }
}

/// [`lit`] for a lamp of the machine `view` shows.
pub fn lit_in(which: Which, view: &MachineView, audio_on: bool) -> Lit {
    lit(
        which,
        &view.config,
        &view.disk,
        &view.cassette,
        &view.serial,
        audio_on,
        Live::of(view),
    )
}

/// Whether this lamp's hardware has been touched recently enough to still be lit.
fn busy(which: Which, live: Live) -> bool {
    let a = &live.activity;
    let stamp = match which {
        Which::Floppy => a.floppy,
        Which::Cassette => a.cassette,
        Which::Printer => a.printer,
        Which::Rs232 => a.rs232,
        Which::Sound => a.sound,
        // Solder. There is no port and no latch: the modification changes how the video board
        // decodes a bit it already had.
        Which::Lowercase => None,
        // Not an access at all: the read of `37E0` that acknowledges the clock's interrupt is
        // deliberately not stamped, because a handler does it forty times a second and it would
        // say nothing. So this lamp blinks off the machine's own clock, which also means it
        // stops when the machine does.
        Which::Clock => return live.now % (CYCLES_PER_RTC_TICK * CLOCK_EVERY) < FLASH_CYCLES,
    };
    // `saturating_sub`: a stamp is not guaranteed to be in the past. Restoring a snapshot
    // rewinds the clock, and a stamp from the abandoned timeline would otherwise wrap to near
    // `u64::MAX` and hold the lamp lit for the rest of the run.
    stamp.is_some_and(|at| live.now.saturating_sub(at) < FLASH_CYCLES)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DiskSlot;

    /// [`busy`] at `now`, on a running machine that last touched what `act` says.
    fn busy_at(which: Which, act: &Activity, now: u64) -> bool {
        busy(
            which,
            Live {
                now,
                activity: *act,
                paused: false,
            },
        )
    }

    /// The phones unpack the row by position and the desktop draws it in this order, so the
    /// discriminants are the positions.
    #[test]
    fn each_lamp_is_numbered_by_its_place_in_the_row() {
        for (i, which) in Which::ALL.into_iter().enumerate() {
            assert_eq!(which as usize, i, "{which:?}");
        }
        // Three states fit in two bits with one spare: the phones pack the flash in bit 2.
        assert_eq!(Level::Attention as u8, 3);
    }

    fn bare() -> MachineConfig {
        MachineConfig::base_16k()
    }

    fn lvl(which: Which, cfg: &MachineConfig, d: &DiskView, c: &CassetteView) -> Level {
        level(which, cfg, d, c, &SerialView::default(), false)
    }

    /// A bare keyboard unit says which cards it is missing — and the two that can never
    /// be absent are not.
    ///
    /// Neither of those two is a card: the cassette port is on the keyboard unit and
    /// sound is a setting of the front end. "Every lamp is Absent" would have been the easy
    /// assertion and the wrong one.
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

    /// A fitted controller with empty drives is `Idle`, not `Absent`.
    ///
    /// These are the two states the row exists to tell apart. "You have no disk system"
    /// and "you have one and have put nothing in it" send you to completely different
    /// places, and the machine behaves identically in both — it waits for a boot sector
    /// for ever.
    #[test]
    fn a_controller_with_no_disk_is_idle_rather_than_absent() {
        let cfg = MachineConfig::ei_48k_disk();
        let d = DiskView {
            fitted: true,
            ..DiskView::default()
        };
        assert_eq!(
            lvl(Which::Floppy, &cfg, &d, &CassetteView::default()),
            Level::Idle
        );
    }

    /// A disk written and not saved asks to be looked at, and keeps asking while it is
    /// being written.
    #[test]
    fn a_modified_disk_asks_to_be_looked_at_even_while_it_is_busy() {
        let cfg = MachineConfig::ei_48k_disk();
        let mut d = DiskView {
            fitted: true,
            ..DiskView::default()
        };
        d.drives[0] = Some(DiskSlot {
            label: "trsdos.dsk".into(),
            track: 17,
            write_protect: false,
            dirty: true,
        });
        assert_eq!(
            lvl(Which::Floppy, &cfg, &d, &CassetteView::default()),
            Level::Attention,
            "the level must not be spent on activity"
        );
    }

    /// Only the device that was touched flashes, and the clock is not driven by a stamp.
    #[test]
    fn a_stamp_lights_one_lamp() {
        let act = Activity {
            cassette: Some(1_000),
            ..Activity::default()
        };
        let now = 1_000;
        assert!(busy_at(Which::Cassette, &act, now));
        for which in [
            Which::Floppy,
            Which::Printer,
            Which::Rs232,
            Which::Sound,
            Which::Lowercase,
        ] {
            assert!(
                !busy_at(which, &act, now),
                "{which:?} flashed on a tape access"
            );
        }
        // And the window closes a tenth of a second later.
        assert!(busy_at(Which::Cassette, &act, now + FLASH_CYCLES - 1));
        assert!(!busy_at(Which::Cassette, &act, now + FLASH_CYCLES));
        // A transfer re-stamps, so the lamp stays lit across any number of windows.
        let later = Activity {
            cassette: Some(now + FLASH_CYCLES),
            ..Activity::default()
        };
        assert!(busy_at(Which::Cassette, &later, now + FLASH_CYCLES));
    }

    /// The clock blinks four ticks in every hundred, off the machine's own clock.
    #[test]
    fn the_clock_blinks_every_hundredth_tick() {
        let none = Activity::default();
        let period = CYCLES_PER_RTC_TICK * 100;
        assert!(busy_at(Which::Clock, &none, 0));
        assert!(busy_at(Which::Clock, &none, FLASH_CYCLES - 1));
        assert!(!busy_at(Which::Clock, &none, FLASH_CYCLES));
        for tick in 4..100 {
            assert!(
                !busy_at(Which::Clock, &none, CYCLES_PER_RTC_TICK * tick),
                "tick {tick} should be dark"
            );
        }
        assert!(busy_at(Which::Clock, &none, period));
        assert!(busy_at(Which::Clock, &none, period * 9 + 3));
    }

    /// A stamp from the future cannot pin a lamp on.
    ///
    /// Restoring a snapshot rewinds the clock. A plain subtraction would wrap and light
    /// that lamp for the rest of the session, which looks like broken hardware.
    #[test]
    fn a_rewound_clock_does_not_pin_a_lamp_on() {
        let act = Activity {
            floppy: Some(10_000_000),
            ..Activity::default()
        };
        assert!(busy_at(Which::Floppy, &act, 5), "just happened, so lit");
        assert!(
            !busy_at(Which::Floppy, &act, 10_000_000 + FLASH_CYCLES),
            "and it still goes out on time"
        );
    }
}
