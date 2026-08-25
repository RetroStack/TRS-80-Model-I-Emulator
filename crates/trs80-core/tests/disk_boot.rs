//! Booting from a floppy, against the real Level II ROM.
//!
//! One test here exercises the drive-select latch, the motor one-shot, `Z46A`'s
//! synthesised READY, the FD1771's Restore, the BUSY poll, Read Sector, the data
//! request poll and the data register — all of it driven by the ROM rather than by
//! this file, which is the only way to find out whether the timing is right.

use std::sync::Arc;
use trs80_core::keyboard::InputSource;
use trs80_core::{
    CellRect, DiskConfig, EiConfig, Key, Machine, MachineConfig, Roms, Stop, StopReason, StopSet,
    TextEncoding,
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
    m.hw.fdc.as_mut().expect("a controller is fitted").drives[0].insert(Arc::new(image));
    m
}

fn screen(m: &Machine) -> String {
    m.text(CellRect::FULL, TextEncoding::Ascii, true)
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
    m.hw.fdc.as_mut().unwrap().drives[1].insert(Arc::new(sector_disk(&BOOT_SECTOR)));
    let stops = StopSet::new().with(Stop::ScreenContains {
        rect: CellRect::FULL,
        needle: "BOOTED".into(),
    });
    let out = m.run_until(&stops, Machine::ms_to_cycles(3000.0));
    assert!(matches!(out.reason, StopReason::Deadline));
}
