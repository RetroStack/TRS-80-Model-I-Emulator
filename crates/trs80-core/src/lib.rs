//! A TRS-80 Model I, modelled as a pure function of time.
//!
//! This crate contains the machine and nothing else: no window, no file I/O, no
//! threads, and above all no clock. [`Machine`] advances to absolute cycle targets
//! and reports what happened; deciding how fast that should map onto wall-clock
//! seconds belongs to the host.
//!
//! The `no_std` attribute below is the enforcement mechanism, not a portability
//! aspiration — it makes `std::time::Instant`, `thread::sleep` and `std::fs`
//! unnameable inside the emulator, so the determinism the agent interface and the
//! test suite both rely on cannot quietly erode.
//!
//! ```no_run
//! use trs80_core::{Machine, MachineConfig, Roms, Stop, StopSet, CellRect, TextEncoding};
//!
//! let mut m = Machine::new(MachineConfig::base_16k(), Roms::embedded()).unwrap();
//! m.run_until(
//!     &StopSet::new().with(Stop::ScreenContains {
//!         rect: CellRect::FULL,
//!         needle: "MEM SIZE".into(),
//!     }),
//!     Machine::ms_to_cycles(4000.0),
//! );
//! print!("{}", m.text(CellRect::FULL, TextEncoding::Unicode, true));
//! ```

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

#[cfg(any(test, feature = "std"))]
extern crate std;

pub mod bus;
pub mod cassette;
pub mod config;
pub mod debug;
pub mod disk;
pub mod keyboard;
pub mod machine;
pub mod serial;
pub mod video;

pub use bus::{MachineEvent, WatchHit, Watchpoints};
pub use cassette::{CasEvent, Cassette, Deck, TapeImage, LEVEL_MV, REST_MV};
pub use config::{
    CharGenJumper, CharSet, ConfigError, DiskConfig, Doubler, EiConfig, MachineConfig,
    PrinterConfig, RamFill, RamSize, RomSet, Roms, VideoConfig,
};
pub use debug::{Breakpoints, Trace, TraceEntry};
pub use disk::{Controller, Drive, DriveSpec, Fdc};
pub use keyboard::{InputSource, Key, Keyboard, TypingTiming};
pub use machine::{
    InputKind, Machine, RunOutcome, ScheduledInput, Snapshot, SnapshotError, Stop, StopReason,
    StopSet,
};
pub use trs80_disk::{Density, DiskImage};
pub use trs80_z80::{disasm, Bus, Cpu};
pub use video::{
    render_ram, Bitmap, CellRect, CharGen, CharRom, TextEncoding, Video, COLS, ROWS, VRAM_BASE,
    VRAM_LEN,
};

/// The Model I's Z80A clock, 1.774 MHz.
///
/// This is a constant, not configuration. Emulation speed is a host-side pacing
/// ratio: if "4x speed" were implemented by changing this, the real-time clock
/// divisor and the cassette bit cell would move with it, and a tape saved at 4x would
/// be unreadable at 1x.
pub const CPU_HZ: u32 = 1_774_080;

/// T-states per video frame at 60 Hz. Divides exactly.
pub const CYCLES_PER_FRAME: u64 = CPU_HZ as u64 / 60; // 29,568

/// T-states between real-time clock heartbeats. The Expansion Interface's crystal
/// clock ticks at 40 Hz (every 25 ms), and this divides exactly too.
pub const CYCLES_PER_RTC_TICK: u64 = CPU_HZ as u64 / 40; // 44,352

/// How long the Expansion Interface's drive motors run after a write to `37E0`.
///
/// `Z33B` is a 74LS123 with `R25` = 200k and `C62` = 33 uF, and the part's pulse width
/// is `0.45 x R x C` — **2.97 seconds**, not the round three the emulator used to
/// assume. It matters because the ROM's disk boot has to finish a restore and a sector
/// read inside one pulse: `CALL 0060h` spins for about 0.96 s and a 40-track restore at
/// the ROM's 20 ms step rate takes 0.80 s, so the margin is real but not generous.
pub const CYCLES_PER_MOTOR_ONESHOT: u64 = CPU_HZ as u64 * 297 / 100; // 5,269,017

/// Serialisation helper for the fixed-size video RAM array.
///
/// serde only derives array impls up to 32 elements, and a `Vec` here would cost an
/// allocation on every snapshot.
pub(crate) mod serde_bytes_1k {
    use alloc::vec::Vec;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &[u8; 1024], s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(v.iter())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 1024], D::Error> {
        let v = Vec::<u8>::deserialize(d)?;
        v.try_into()
            .map_err(|_| serde::de::Error::custom("video RAM must be 1024 bytes"))
    }
}

/// Serialisation helper for the breakpoint bitmap, for the same reason.
pub(crate) mod serde_u64_array {
    use alloc::vec::Vec;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &[u64; 1024], s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(v.iter())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u64; 1024], D::Error> {
        let v = Vec::<u64>::deserialize(d)?;
        v.try_into()
            .map_err(|_| serde::de::Error::custom("breakpoint map must be 1024 words"))
    }
}

impl Roms {
    /// The Level II v1.3 ROMs and character generator shipped with this crate.
    ///
    /// Having them built in means every binary and every test can construct a working
    /// machine with no file paths to get wrong. Callers that want a different ROM set
    /// build [`Roms`] themselves.
    #[cfg(feature = "embedded-roms")]
    pub fn embedded() -> Roms {
        Roms::from_split(
            include_bytes!("../../../roms/rom_a_L2_v13.bin"),
            include_bytes!("../../../roms/rom_b_L2_v13.bin"),
            include_bytes!("../../../roms/character_set_16.bin"),
        )
        .expect("the built-in ROM images are the right size")
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use crate::config::Roms;

    pub fn test_roms() -> Roms {
        Roms::embedded()
    }
}
