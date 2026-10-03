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
//!
//! Nothing here touches the files on disk. Writes land in the drive's overlay, which is
//! discarded when the machine is dropped.
//!
//! # What this has actually established
//!
//! Run against real media, both tests pass on NEWDOS/80 v2.0 for the Model I: it boots,
//! and `real_system_disks_take_a_write` saves a program, reloads it and lists it back.
//! That is the emulator's disk *write* path proven end to end against a real DOS, which
//! is what a report of "SAVE answers DISK I/O ERROR" needs disproving with.
//!
//! A TRSDOS 2.3 image boots to `DOS READY` and then answers `HIT READ ERROR` on a save.
//! Before reading that as an emulator bug, check how full the disk is: the image this
//! was seen on was 97% occupied, against 50% free on the NEWDOS disk that saves fine.
//! Every drive holds a whole 35- or 80-track image, so a system disk with no room left
//! is the ordinary case rather than the odd one, and a roomier image is the first thing
//! to try.
//!
//! Put only *bootable* images in the directory. `real_system_disks_boot` requires every
//! file it finds to reach an operating system prompt, so a data or program disk in there
//! fails the test for the wrong reason.

use std::sync::Arc;
use trs80_core::{
    CellRect, DiskConfig, Doubler, EiConfig, InputSource, Machine, MachineConfig, Roms, Stop,
    StopReason, StopSet, TextEncoding, TypingTiming,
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

/// Every disk in the directory, with the doubler its name asks for.
fn each_image(mut f: impl FnMut(&str, Doubler, trs80_disk::DiskImage)) {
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
        let Ok((_, image)) = trs80_disk::detect::parse(&bytes) else {
            continue;
        };
        seen += 1;
        f(&name, doubler_for(&name), image);
    }
    assert!(seen > 0, "no images found in {dir}");
}

/// A 48K machine with the doubler fitted and the disk in drive 0, run far enough that
/// the ROM has handed over to the boot sector.
fn boot(name: &str, doubler: Doubler, image: trs80_disk::DiskImage) -> Machine {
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
    let out = m.run_until(
        &StopSet::new().with(Stop::Pc(0x4200)),
        Machine::ms_to_cycles(4000.0),
    );
    assert!(
        matches!(out.reason, StopReason::Condition(_)),
        "{name}: the ROM never reached the boot sector"
    );
    m
}

/// Every image named as the catalogue names a system is recognised as that system by its
/// bytes, which is what lets a disk from anywhere else be fitted for the system it holds.
#[test]
fn catalogued_systems_are_recognised_by_their_bytes() {
    let Some(dir) = std::env::var_os("TRS80_TEST_DISKS") else {
        eprintln!("TRS80_TEST_DISKS not set; skipping");
        return;
    };
    for dos in trs80_core::Dos::ALL {
        let path = std::path::Path::new(&dir).join(dos.filename());
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        assert_eq!(
            trs80_core::Dos::recognise(&bytes),
            Some(dos),
            "{}",
            path.display()
        );
        println!("{}: recognised", path.display());
    }
}

#[test]
fn real_system_disks_boot() {
    each_image(|name, doubler, image| {
        // The loader is entered, and then the system it loads settles at its prompt.
        let mut m = boot(name, doubler, image);
        m.run_until(
            &StopSet::new().with(Stop::Idle {
                quiet_cycles: trs80_core::CYCLES_PER_FRAME * 30,
            }),
            m.cycles() + Machine::ms_to_cycles(20_000.0),
        );

        let screen = m.text(CellRect::FULL, TextEncoding::Ascii, true);
        eprintln!("--- {name} ({doubler:?}) ---\n{screen}");
        // Whatever it is, it must not have fallen over on the way in.
        assert!(
            !screen.contains("DISK ERROR") && !screen.contains("NOT A SYSTEM DISK"),
            "{name}: {doubler:?}\n{screen}"
        );
        assert!(
            screen.contains("TRSDOS") || screen.contains("DOS") || screen.contains("READY"),
            "{name}: nothing that looks like an operating system came up\n{screen}"
        );
    });
}

/// TRSDOS holds a key far longer than Level II does before its driver sees it, and
/// DISK BASIC takes seconds of emulated time to load between prompts.
fn type_line(m: &mut Machine, line: &str) {
    let timing = TypingTiming {
        hold: Machine::ms_to_cycles(300.0),
        gap: Machine::ms_to_cycles(240.0),
        shift_lead: trs80_core::CYCLES_PER_FRAME * 2,
    };
    let end = m.type_text(line, &timing, InputSource::Script);
    let now = m.cycles();
    m.run_cycles(end - now + 1000);
    m.run_ms(9000.0);
}

/// Write a file from DISK BASIC, read it back, and see the program again.
///
/// This is the assertion the unit tests cannot make. TRSDOS 2.7's write loop hands the
/// controller one byte, runs a settle loop, and only then streams the remaining 255 — a
/// shape that only works because the WD1791 asks for its first byte when it takes the
/// command rather than when the sector comes round. Every sector write in the suite
/// passed while `SAVE` on a real disk still failed with LOST DATA.
#[test]
fn real_system_disks_take_a_write() {
    each_image(|name, doubler, image| {
        if image.write_protected() {
            eprintln!("--- {name}: write protected, skipping ---");
            return;
        }
        let mut m = boot(name, doubler, image);
        m.run_until(
            &StopSet::new().with(Stop::Idle {
                quiet_cycles: trs80_core::CYCLES_PER_FRAME * 30,
            }),
            m.cycles() + Machine::ms_to_cycles(20_000.0),
        );

        // Into DISK BASIC, past HOW MANY FILES? and MEM SIZE?, then a one-line program.
        for line in ["BASIC\n", "\n", "\n", "10 PRINT\"HI\"\n"] {
            type_line(&mut m, line);
        }
        // Save it, lose it, and get it back off the surface. The drive is named because
        // TRSDOS 2.3 puts a new file on the *second* drive by default, and the second
        // drive is fitted and empty — on which a real machine fails the same way, since
        // the controller's READY comes from the drive-select latch and not from a disk.
        for line in [
            "SAVE\"PROOF/BAS:0\"\n",
            "NEW\n",
            "LOAD\"PROOF/BAS:0\"\n",
            "LIST\n",
        ] {
            type_line(&mut m, line);
        }

        let screen = m.text(CellRect::FULL, TextEncoding::Ascii, true);
        eprintln!("--- {name} ({doubler:?}) ---\n{screen}");
        assert!(
            !screen.contains("ERROR"),
            "{name}: {doubler:?} could not write and read it back\n{screen}"
        );
        assert!(
            screen.contains("10 PRINT\"HI\""),
            "{name}: the program did not come back off the disk\n{screen}"
        );
        assert!(
            m.hw.fdc.as_ref().unwrap().drives[0].dirty(),
            "{name}: nothing was written"
        );
    });
}
