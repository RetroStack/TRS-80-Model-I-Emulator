//! Boot real operating systems, if any are to hand.
//!
//! TRSDOS, NEWDOS and LDOS images are not redistributable, so they cannot live in the
//! repository. Point `TRS80_TEST_DISKS` at a directory of them and this runs; leave it
//! unset and it skips, which is what CI does.
//!
//! ```sh
//! TRS80_TEST_DISKS=~/disks cargo test -p trs80-core --test real_disks -- --nocapture
//! ```
//!
//! The name says which doubler a disk wants, because nothing on the disk does: `-p`
//! for Percom, `-r` or `-t` for the Radio Shack board, and neither otherwise. TRSDOS
//! 2.7 comes in exactly those two builds and they are not interchangeable.

use std::sync::Arc;
use trs80_core::{
    CellRect, DiskConfig, Doubler, EiConfig, Machine, MachineConfig, Roms, Stop, StopReason,
    StopSet, TextEncoding,
};

fn doubler_for(name: &str) -> Doubler {
    let n = name.to_ascii_lowercase();
    let stem = n
        .rsplit_once('.')
        .map_or(n.as_str(), |(s, _)| s)
        .to_string();
    if stem.ends_with('p') {
        Doubler::Percom
    } else if stem.ends_with('r') || stem.ends_with('t') {
        Doubler::RadioShack
    } else {
        Doubler::None
    }
}

#[test]
fn real_system_disks_boot() {
    let Ok(dir) = std::env::var("TRS80_TEST_DISKS") else {
        eprintln!("TRS80_TEST_DISKS not set; skipping");
        return;
    };
    let mut seen = 0;
    for entry in std::fs::read_dir(&dir).expect("readable directory") {
        let path = entry.expect("entry").path();
        if !path.is_file() {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&path).expect("readable file");
        let Ok((format, image)) = trs80_disk::detect::parse(&bytes) else {
            continue;
        };
        seen += 1;

        let doubler = doubler_for(&name);
        let cfg = MachineConfig {
            ei: Some(EiConfig {
                disk: DiskConfig {
                    doubler,
                    ..DiskConfig::TWO_DRIVES
                },
                ..EiConfig::default()
            }),
            ..MachineConfig::ei_48k()
        };
        let mut m = Machine::new(cfg, Roms::embedded()).expect("valid configuration");
        m.insert_disk(0, Arc::new(image));

        // The loader is entered, and then the system it loads settles at its prompt.
        let out = m.run_until(
            &StopSet::new().with(Stop::Pc(0x4200)),
            Machine::ms_to_cycles(4000.0),
        );
        assert!(
            matches!(out.reason, StopReason::Condition(_)),
            "{name}: the ROM never reached the boot sector"
        );
        m.run_until(
            &StopSet::new().with(Stop::Idle {
                quiet_cycles: trs80_core::CYCLES_PER_FRAME * 30,
            }),
            m.cycles() + Machine::ms_to_cycles(20_000.0),
        );

        let screen = m.text(CellRect::FULL, TextEncoding::Ascii, true);
        eprintln!("--- {name} ({}, {doubler:?}) ---\n{screen}", format.name());
        // Whatever it is, it must not have fallen over on the way in.
        assert!(
            !screen.contains("DISK ERROR") && !screen.contains("NOT A SYSTEM DISK"),
            "{name}: {doubler:?}\n{screen}"
        );
        assert!(
            screen.contains("TRSDOS") || screen.contains("DOS") || screen.contains("READY"),
            "{name}: nothing that looks like an operating system came up\n{screen}"
        );
    }
    assert!(seen > 0, "no images found in {dir}");
}
