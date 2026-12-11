//! A saved machine: its format's version, the fingerprint of the configuration and ROMs it
//! belongs to, and why one would not restore.

use super::*;

pub const SNAPSHOT_VERSION: u16 = 3;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub version: u16,
    /// Hash of the configuration and ROM images, so a snapshot cannot be restored
    /// into a machine it does not describe.
    pub fingerprint: u64,
    pub cpu: Cpu,
    pub hw: Hardware,
    pub(super) inputs: Vec<ScheduledInput>,
    pub(super) sched: Schedule,
}

impl core::fmt::Debug for Snapshot {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "Snapshot(v{}, {} cycles, fp {:#018X})",
            self.version, self.cpu.cycles, self.fingerprint
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SnapshotError {
    Version(u16),
    ConfigMismatch,
    /// The snapshot does not hang together, and running it would fail at its first access:
    /// a damaged or crafted file. Says what is wrong.
    Invalid(&'static str),
}

impl core::fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            SnapshotError::Version(v) if *v < SNAPSHOT_VERSION => write!(
                f,
                "snapshot format v{v} is from an older build; this build reads \
                 v{SNAPSHOT_VERSION}"
            ),
            SnapshotError::Version(v) => write!(
                f,
                "snapshot format v{v} is from a newer build; this build reads \
                 v{SNAPSHOT_VERSION}, so update to restore it"
            ),
            SnapshotError::ConfigMismatch => f.write_str(
                "snapshot was taken on a machine with a different configuration or ROM set; \
                 restore it on one with the same RAM, interface, drives, doubler, printer and \
                 ROMs",
            ),
            SnapshotError::Invalid(why) => write!(f, "snapshot cannot be restored: {why}"),
        }
    }
}

impl core::error::Error for SnapshotError {}

pub(super) fn fingerprint(cfg: &MachineConfig, roms: &Roms) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    let mut eat = |b: u8| {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01B3);
    };
    eat(cfg.ram as u8);
    eat(cfg.lowercase_mod as u8);
    eat(cfg.ei.is_some() as u8);
    if let Some(ei) = cfg.ei {
        eat(ei.rtc as u8);
        eat(ei.disk.fitted as u8);
        eat(ei.printer_port as u8);
        eat(ei.rs232 as u8);
    }
    eat(cfg.video.chargen as u8);
    for b in roms
        .system
        .iter()
        .chain(roms.charset.iter())
        .chain(roms.charset_alt.iter().flatten())
    {
        eat(*b);
    }
    h
}
