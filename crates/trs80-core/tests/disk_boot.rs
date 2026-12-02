//! Booting from a floppy, against the real Level II ROM.
//!
//! One test here exercises the drive-select latch, the motor one-shot, `Z46A`'s
//! synthesised READY, the FD1771's Restore, the BUSY poll, Read Sector, the data
//! request poll and the data register — all of it driven by the ROM rather than by
//! this file, which is the only way to find out whether the timing is right.

use std::sync::Arc;
use trs80_core::keyboard::InputSource;
mod common;
use common::screen;
use trs80_core::{
    CellRect, DiskConfig, EiConfig, Key, Machine, MachineConfig, Roms, Stop, StopReason, StopSet,
};
use trs80_disk::{jv1, Density, DiskImage};

/// A 35-track single-density disk with `code` written into track 0, sector 0 — which is
/// the sector the ROM's boot loader reads into 4200 and jumps to.
fn sector_disk(code: &[u8]) -> DiskImage {
    let mut image = jv1::blank(35);
    let track = image.track_mut(0, 0).expect("track 0");
    let found = track
        .find(0, 0, None, Density::Single)
        .expect("a blank JV1 has sector 0");
    let mut data = vec![0u8; 256];
    data[..code.len()].copy_from_slice(code);
    track.write_sector_data(&found, &data);
    image
}

/// Write "BOOTED" to the top-left of the screen and then spin.
///
/// Hand-assembled rather than run through the assembler crate, because the point is
/// that these exact 256 bytes came off the disk surface and were executed.
const BOOT_SECTOR: [u8; 25] = [
    0x21, 0x00, 0x3C, // 4200  LD HL,3C00
    0x11, 0x12, 0x42, // 4203  LD DE,4212
    0x1A, //             4206  LD A,(DE)
    0xB7, //             4207  OR A
    0x28, 0x06, //       4208  JR Z,4210
    0x77, //             420A  LD (HL),A
    0x23, //             420B  INC HL
    0x13, //             420C  INC DE
    0x18, 0xF7, //       420D  JR 4206
    0x00, //             420F  NOP
    0x18, 0xFE, //       4210  JR 4210
    b'B', b'O', b'O', b'T', b'E', b'D', 0x00,
];

fn disk_machine(image: DiskImage) -> Machine {
    let cfg = MachineConfig::ei_48k_disk();
    let mut m = Machine::new(cfg, Roms::embedded()).expect("valid configuration");
    assert!(m.hw.fdc.is_some(), "a controller is fitted");
    // Through the machine, not straight into the drive: a checkpoint restores the write
    // overlay only onto the disk the machine knows is in there.
    m.insert_disk(0, Arc::new(image));
    m
}

/// The whole boot path, end to end.
#[test]
fn the_rom_boot_loader_reads_sector_zero_into_4200_and_jumps_to_it() {
    let mut m = disk_machine(sector_disk(&BOOT_SECTOR));
    let stops = StopSet::new().with(Stop::ScreenContains {
        rect: CellRect::FULL,
        needle: "BOOTED".into(),
    });
    let out = m.run_until(&stops, Machine::ms_to_cycles(4000.0));
    assert!(
        matches!(out.reason, StopReason::Condition(_)),
        "the boot sector never ran. PC={:#06X} after {} cycles, 4200={:#04X}. Screen:\n{}",
        m.cpu.pc,
        out.cycles_run,
        m.hw.peek(0x4200),
        screen(&m)
    );
    // And it really came off the disk, byte for byte.
    for (i, b) in BOOT_SECTOR.iter().enumerate() {
        assert_eq!(m.hw.peek(0x4200 + i as u16), *b, "byte {i} of the sector");
    }
}

/// The boot loader has to finish inside one 2.97 s motor one-shot, or the drive-select
/// latch clears under it and the read reports NOT READY.
#[test]
fn the_boot_finishes_inside_one_motor_one_shot() {
    let mut m = disk_machine(sector_disk(&BOOT_SECTOR));
    let stops = StopSet::new().with(Stop::ScreenContains {
        rect: CellRect::FULL,
        needle: "BOOTED".into(),
    });
    m.run_until(&stops, Machine::ms_to_cycles(4000.0));
    assert!(
        m.cycles() < trs80_core::CYCLES_PER_MOTOR_ONESHOT,
        "the boot took {} cycles, past the {} the one-shot lasts",
        m.cycles(),
        trs80_core::CYCLES_PER_MOTOR_ONESHOT
    );
}

/// With a controller fitted and nothing in the drive, the ROM polls the data register
/// for ever. That is what the real machine does, and pinning it here keeps it from
/// quietly turning into a panic or a false pass.
#[test]
fn an_empty_drive_leaves_the_machine_waiting() {
    let cfg = MachineConfig::ei_48k_disk();
    let mut m = Machine::new(cfg, Roms::embedded()).expect("valid configuration");
    let stops = StopSet::new().with(Stop::ScreenContains {
        rect: CellRect::FULL,
        needle: "MEM SIZE".into(),
    });
    let out = m.run_until(&stops, Machine::ms_to_cycles(3000.0));
    assert!(
        matches!(out.reason, StopReason::Deadline),
        "a disk machine with no disk must not reach BASIC. Screen:\n{}",
        screen(&m)
    );
}

/// Holding BREAK at power-on skips the disk boot, which is how you get to BASIC on a
/// disk machine without a system disk.
#[test]
fn holding_break_skips_the_disk_boot() {
    let cfg = MachineConfig::ei_48k_disk();
    let mut m = Machine::new(cfg, Roms::embedded()).expect("valid configuration");
    m.hw.keyboard.set(InputSource::Agent, Key::Break, true);
    let stops = StopSet::new().with(Stop::ScreenContains {
        rect: CellRect::FULL,
        needle: "MEM SIZE".into(),
    });
    let out = m.run_until(&stops, Machine::ms_to_cycles(3000.0));
    assert!(
        matches!(out.reason, StopReason::Condition(_)),
        "BREAK did not skip the boot. Screen:\n{}",
        screen(&m)
    );
}

/// The RESET button probes for a controller. With one fitted it cold-boots from disk
/// rather than warm-starting BASIC.
#[test]
fn the_reset_button_boots_the_disk_when_a_controller_is_fitted() {
    let mut m = disk_machine(sector_disk(&BOOT_SECTOR));
    let stops = StopSet::new().with(Stop::ScreenContains {
        rect: CellRect::FULL,
        needle: "BOOTED".into(),
    });
    m.run_until(&stops, Machine::ms_to_cycles(4000.0));
    for a in 0x3C00..0x4000u16 {
        m.hw.poke(a, b' ');
    }

    m.reset_button();
    let out = m.run_until(&stops, m.cycles() + Machine::ms_to_cycles(4000.0));
    assert!(
        matches!(out.reason, StopReason::Condition(_)),
        "the RESET button did not re-boot from disk. Screen:\n{}",
        screen(&m)
    );
}

/// Every drive the cable can reach, not just the first.
#[test]
fn a_disk_can_boot_from_drive_zero_only() {
    let cfg = MachineConfig {
        ei: Some(EiConfig {
            disk: DiskConfig::TWO_DRIVES,
            ..EiConfig::default()
        }),
        ..MachineConfig::ei_48k()
    };
    let mut m = Machine::new(cfg, Roms::embedded()).expect("valid configuration");
    // The ROM writes 01 to the select latch: drive 1 is never asked.
    m.insert_disk(1, Arc::new(sector_disk(&BOOT_SECTOR)));
    let stops = StopSet::new().with(Stop::ScreenContains {
        rect: CellRect::FULL,
        needle: "BOOTED".into(),
    });
    let out = m.run_until(&stops, Machine::ms_to_cycles(3000.0));
    assert!(matches!(out.reason, StopReason::Deadline));
}

/// The write overlay is part of a checkpoint, which is what makes the agent's
/// save-try-restore loop safe to point at a disk.
#[test]
fn a_written_sector_survives_a_checkpoint_and_a_restore_undoes_it() {
    let mut m = disk_machine(sector_disk(&BOOT_SECTOR));

    let scribble = |m: &mut Machine, sector: u8, byte: u8| {
        let track = m.hw.fdc.as_mut().unwrap().drives[0].track_mut(0).unwrap();
        let found = track.find(0, sector, None, Density::Single).unwrap();
        track.write_sector_data(&found, &[byte; 256]);
    };
    let read = |m: &Machine, sector: u8| -> u8 {
        let track = m.hw.fdc.as_ref().unwrap().drives[0].track(0).unwrap();
        let found = track.find(0, sector, None, Density::Single).unwrap();
        track.read_sector_data(&found).unwrap()[0]
    };

    scribble(&mut m, 4, 0x11);
    let snap = m.snapshot();
    scribble(&mut m, 4, 0x22);
    scribble(&mut m, 5, 0x33);
    assert_eq!(read(&m, 4), 0x22);

    m.restore(&snap).expect("restore");
    assert_eq!(read(&m, 4), 0x11, "the checkpoint did not carry the write");
    assert_eq!(
        read(&m, 5),
        trs80_disk::geometry::FORMAT_FILL,
        "a write after the checkpoint survived it"
    );
    assert!(m.disk_dirty(0), "the surviving write is still a write");
}

/// A drive records which disk its patches belong to, so a checkpoint taken with one
/// disk in the drive cannot replay its writes onto another.
#[test]
fn swapping_the_disk_under_a_restored_drive_drops_the_overlay() {
    let mut m = disk_machine(sector_disk(&BOOT_SECTOR));
    {
        let track = m.hw.fdc.as_mut().unwrap().drives[0].track_mut(0).unwrap();
        let found = track.find(0, 6, None, Density::Single).unwrap();
        track.write_sector_data(&found, &[0xEE; 256]);
    }
    let snap = m.snapshot();

    // A different disk goes in, and then the checkpoint comes back.
    m.insert_disk(0, Arc::new(sector_disk(&[0x76])));
    m.restore(&snap).expect("restore");

    let track = m.hw.fdc.as_ref().unwrap().drives[0].track(0).unwrap();
    let found = track.find(0, 6, None, Density::Single).unwrap();
    assert_eq!(
        track.read_sector_data(&found).unwrap()[0],
        trs80_disk::geometry::FORMAT_FILL,
        "one disk's writes were replayed onto another"
    );
    assert!(!m.disk_dirty(0));
}

/// A saved disk takes the identity of what it now holds, so a snapshot written to a file after
/// the save restores with every write made since, the head where it was.
///
/// Saving folds the drive's writes into a new image, and `rebase` installed that image while
/// keeping the old one's identity. A `.state` file written afterwards carried the stale id, so
/// restoring it found no match, dropped every write made since the save and rewound the head:
/// a game saved after a disk write-back came back without its later progress. In-process
/// checkpoints hid it, because they keep the very same `Arc` and never compare ids.
#[test]
fn a_state_file_written_after_a_disk_save_keeps_the_writes_since() {
    let mut m = disk_machine(jv1::blank(35));
    let scribble = |m: &mut Machine, sector: u8, byte: u8| {
        let track = m.hw.fdc.as_mut().unwrap().drives[0].track_mut(0).unwrap();
        let found = track.find(3, sector, None, Density::Single).unwrap();
        track.write_sector_data(&found, &[byte; 256]);
    };
    m.hw.fdc.as_mut().unwrap().drives[0].seek_to(3);
    scribble(&mut m, 4, 0x11);
    m.mark_disk_saved(0);
    assert!(!m.disk_dirty(0), "a saved disk is not dirty");
    scribble(&mut m, 5, 0x22);

    // Through bytes, as a `.state` file is: nothing of this process's comes back with it.
    let bytes = postcard::to_allocvec(&m.snapshot()).expect("encode");
    let snap: trs80_core::Snapshot = postcard::from_bytes(&bytes).expect("decode");
    m.restore(&snap).expect("restore");

    let drive = &m.hw.fdc.as_ref().unwrap().drives[0];
    let track = drive.track(0).unwrap();
    let found = track.find(3, 5, None, Density::Single).unwrap();
    assert_eq!(
        track.read_sector_data(&found).unwrap()[0],
        0x22,
        "the write made after the save was dropped"
    );
    assert!(
        m.disk_dirty(0),
        "and it is still a write the file does not have"
    );
    assert_eq!(drive.head(), 3, "the head stayed where it was");
}
