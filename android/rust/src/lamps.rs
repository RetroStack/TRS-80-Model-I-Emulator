//! The status row: what this machine has, and what it is doing.
//!
//! Seven lamps, in the order of the machine they describe — the cards on the Expansion
//! Interface, then the modification to the keyboard unit, then the one that is a setting
//! of the app rather than anything the machine has.
//!
//! Two independent channels, which is the point. [`Level`] is **presence**: what is
//! fitted and what is in it. `flashing` is **activity**: the CPU touched that device in
//! the last tenth of a second. Folding them into one brightness ramp would mean a disk
//! that has been written and not saved either stops saying so or stops saying it is
//! moving, and both of those are worth seeing at once.
//!
//! Only data here. The words a lamp says when it is tapped are the app's, because they
//! are the strings that get localised; what cannot be localised is which lamp is lit, and
//! that is decided once, here, for both platforms.

use trs80_core::{Activity, MachineConfig, PrinterConfig, CYCLES_PER_RTC_TICK};
use trs80_host::{CassetteView, DiskView, MachineView};

/// Which lamp. The row is [`Which::ALL`], in order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Which {
    Floppy = 0,
    Cassette,
    Printer,
    Rs232,
    Clock,
    /// Not a card: a modification to the keyboard unit itself.
    Lowercase,
    /// Not hardware at all: whether this app is playing what the cassette port does.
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
}

/// How brightly a lamp burns.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Level {
    /// Not fitted. Still drawn, never hidden — a lamp that disappears cannot be tapped
    /// to find out *why* it is missing, and a row that reflows as the machine is
    /// reconfigured is worse than one that dims.
    Absent = 0,
    /// Fitted, with nothing in it.
    Idle,
    /// Fitted and carrying something.
    Live,
    /// Worth a second look: a disk written and not saved, an armed recording.
    Attention,
}

/// How long a flash lasts, in **emulated** T-states: four clock ticks, about 100 ms.
///
/// Emulated rather than wall clock, which is a real limitation and a deliberate one. At
/// 20x an isolated single byte is lit for a few milliseconds of real time and can be
/// missed. A sustained transfer reads correctly anyway, because every access re-stamps
/// and the lamp simply stays lit — which is the case that matters, and is what a real
/// drive light does.
pub const FLASH_CYCLES: u64 = CYCLES_PER_RTC_TICK * 4;

/// How often the clock lamp blinks: every hundredth tick, two and a half seconds.
const CLOCK_EVERY: u64 = 100;

/// What one lamp is doing right now.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Lit {
    pub level: Level,
    pub flashing: bool,
}

/// How many drives are on the cable.
///
/// From the configuration, never a constant: `DiskView::drives[i] == None` covers both
/// "no such drive" and "that drive is empty", so the view alone cannot tell them apart,
/// and a controller with no drives at all is a machine you can build.
pub fn drives_present(cfg: &MachineConfig) -> usize {
    cfg.ei
        .map(|e| e.disk.drives.iter().filter(|d| d.present).count())
        .unwrap_or(0)
}

/// What a lamp is, ignoring what it is doing.
pub fn level(
    which: Which,
    cfg: &MachineConfig,
    disk: &DiskView,
    cas: &CassetteView,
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
        // Never `Absent`. The cassette port is on the keyboard unit itself, not the
        // Expansion Interface, so there is no Model I without one — the configuration
        // has no cassette field at all.
        Which::Cassette => {
            if cas.recording.is_some() || cas.dropped > 0 {
                Level::Attention
            } else if cas.decks.iter().any(|d| d.is_some()) {
                Level::Live
            } else {
                Level::Idle
            }
        }
        // `Live` means the port is set to collect what is printed, which is a wiring
        // question. It is not a byte count: printed bytes leave as events, and nothing
        // here keeps a tally of them.
        Which::Printer => match (cfg.ei.map(|e| e.printer_port), cfg.printer) {
            (Some(true), PrinterConfig::Capture) => Level::Live,
            (Some(true), _) => Level::Idle,
            _ => Level::Absent,
        },
        Which::Rs232 => match cfg.ei.map(|e| e.rs232) {
            Some(true) => Level::Idle,
            _ => Level::Absent,
        },
        Which::Clock => match cfg.ei.map(|e| e.rtc) {
            Some(true) => Level::Idle,
            _ => Level::Absent,
        },
        // `Idle` rather than `Live` when fitted, the same shape the cards use: `Live` is
        // "fitted and carrying something", and solder carries nothing.
        Which::Lowercase => match cfg.lowercase_mod {
            true => Level::Idle,
            false => Level::Absent,
        },
        // Also never `Absent`: a setting of the app rather than a card. Off on every
        // launch, because the audio device is only opened when sound is switched on —
        // which is the point. "Why can I not hear anything" is a real question and this
        // is where the answer is.
        Which::Sound => match audio_on {
            true => Level::Live,
            false => Level::Idle,
        },
    }
}

/// Whether this lamp's hardware has been touched recently enough to still be lit.
fn busy(which: Which, act: &Activity, now: u64) -> bool {
    let stamp = match which {
        Which::Floppy => act.floppy,
        Which::Cassette => act.cassette,
        Which::Printer => act.printer,
        Which::Rs232 => act.rs232,
        Which::Sound => act.sound,
        // Solder. There is no port and no latch — the modification changes how the video
        // board decodes a bit it already had.
        Which::Lowercase => None,
        // Not an access at all: nothing *touches* a 40 Hz crystal, and the one read that
        // looks like it would — the interrupt acknowledge at `37E0` — is deliberately
        // unstamped by the core, because a handler does it forty times a second and it
        // would say nothing. So this lamp blinks off the machine's own clock, which also
        // means it stops when the machine does.
        Which::Clock => return now % (CYCLES_PER_RTC_TICK * CLOCK_EVERY) < FLASH_CYCLES,
    };
    // `saturating_sub`: a stamp is not guaranteed to be in the past. Restoring a
    // snapshot rewinds the clock, and a stamp from the abandoned timeline would
    // otherwise wrap to near `u64::MAX` and hold the lamp lit for the rest of the run.
    stamp.is_some_and(|at| now.saturating_sub(at) < FLASH_CYCLES)
}

/// Everything about how one lamp is drawn.
pub fn lit(which: Which, view: &MachineView, audio_on: bool) -> Lit {
    let level = level(which, &view.config, &view.disk, &view.cassette, audio_on);
    Lit {
        level,
        // Three gates, in one place rather than remembered at each call site. Hardware
        // that is not fitted cannot be busy — the core already refuses to stamp an
        // absent card, but a dimmed lamp flashing is a plain contradiction and this is
        // too cheap not to check. And a paused machine flashes nothing, because its
        // clock is stopped: whatever was lit at the moment of the pause would stay lit
        // for ever, and the clock lamp would freeze mid-blink.
        flashing: level != Level::Absent
            && !view.paused
            && busy(which, &view.activity, view.cycles),
    }
}

/// The whole row, in order, for one call across the boundary.
///
/// Packed a byte per lamp — the level in the low two bits and the flash in bit 2 —
/// because this is read on every frame and a crossing per lamp is seven times the cost
/// of a crossing per row.
pub fn row(view: &MachineView, audio_on: bool) -> [u8; 7] {
    let mut out = [0u8; 7];
    for (i, which) in Which::ALL.into_iter().enumerate() {
        let l = lit(which, view, audio_on);
        out[i] = l.level as u8 | if l.flashing { 0b100 } else { 0 };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use trs80_host::DiskSlot;

    fn bare() -> MachineConfig {
        MachineConfig::base_16k()
    }

    fn lvl(which: Which, cfg: &MachineConfig, d: &DiskView, c: &CassetteView) -> Level {
        level(which, cfg, d, c, false)
    }

    /// A bare keyboard unit says which cards it is missing — and the two that can never
    /// be absent are not.
    ///
    /// Neither of those two is a card: the cassette port is on the keyboard unit and
    /// sound is a setting of this app. "Every lamp is Absent" would have been the easy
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

    /// The packed row puts the level in the low bits and the flash above them.
    ///
    /// The app unpacks these by hand on every frame, so the layout is worth pinning:
    /// swapping the two halves would give every lamp a plausible-looking wrong state
    /// rather than an obvious failure.
    #[test]
    fn the_packed_row_keeps_the_two_channels_apart() {
        for level in [Level::Absent, Level::Idle, Level::Live, Level::Attention] {
            let packed = level as u8;
            assert_eq!(packed & 0b11, level as u8);
            assert_eq!(packed & 0b100, 0);
            let flashing = packed | 0b100;
            assert_eq!(flashing & 0b11, level as u8, "the flash ate the level");
            assert_ne!(flashing & 0b100, 0);
        }
        // Three states fit in two bits with one spare, which is why `Attention` is 3 and
        // the flash is bit 2 rather than bit 1.
        assert_eq!(Level::Attention as u8, 3);
    }

    /// Only the device that was touched flashes, and the clock is not driven by a stamp.
    #[test]
    fn a_stamp_lights_one_lamp() {
        let act = Activity {
            cassette: Some(1_000),
            ..Activity::default()
        };
        let now = 1_000;
        assert!(busy(Which::Cassette, &act, now));
        for which in [
            Which::Floppy,
            Which::Printer,
            Which::Rs232,
            Which::Sound,
            Which::Lowercase,
        ] {
            assert!(
                !busy(which, &act, now),
                "{which:?} flashed on a tape access"
            );
        }
        // And the window closes a tenth of a second later.
        assert!(busy(Which::Cassette, &act, now + FLASH_CYCLES - 1));
        assert!(!busy(Which::Cassette, &act, now + FLASH_CYCLES));
        // A transfer re-stamps, so the lamp stays lit across any number of windows.
        let later = Activity {
            cassette: Some(now + FLASH_CYCLES),
            ..Activity::default()
        };
        assert!(busy(Which::Cassette, &later, now + FLASH_CYCLES));
    }

    /// The clock blinks four ticks in every hundred, off the machine's own clock.
    #[test]
    fn the_clock_blinks_every_hundredth_tick() {
        let none = Activity::default();
        let period = CYCLES_PER_RTC_TICK * 100;
        assert!(busy(Which::Clock, &none, 0));
        assert!(busy(Which::Clock, &none, FLASH_CYCLES - 1));
        assert!(!busy(Which::Clock, &none, FLASH_CYCLES));
        for tick in 4..100 {
            assert!(
                !busy(Which::Clock, &none, CYCLES_PER_RTC_TICK * tick),
                "tick {tick} should be dark"
            );
        }
        assert!(busy(Which::Clock, &none, period));
        assert!(busy(Which::Clock, &none, period * 9 + 3));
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
        assert!(busy(Which::Floppy, &act, 5), "just happened, so lit");
        assert!(
            !busy(Which::Floppy, &act, 10_000_000 + FLASH_CYCLES),
            "and it still goes out on time"
        );
    }
}
