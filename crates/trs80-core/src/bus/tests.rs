use super::*;
use crate::config::{EiConfig, RamSize, VideoConfig};
use crate::roms::CHAR_ROM_LEN;

/// Sheet 4: the Expansion Interface decodes `/E8` for eight ports, and `U5A` on the
/// card qualifies them on `A2`.
#[test]
fn the_internal_expansion_connector_decodes_eight_ports() {
    let mut cfg = MachineConfig::ei_48k();
    cfg.ei.as_mut().unwrap().rs232 = true;
    let mut h = hw(cfg);
    // An idle UART reports its transmitter empty. Returning zero here is the one
    // value that deadlocks a driver polling for readiness.
    assert!(h.io_read(0xEA) & crate::serial::status::TX_BUFFER_EMPTY != 0);
    // E9 has no read strobe at all.
    assert_eq!(h.io_read(0xE9), FLOATING);
    // And the upper four are decoded by the board but driven by nothing.
    for p in 0xEC..=0xEFu16 {
        assert_eq!(h.io_read(p), FLOATING, "{p:02X}");
    }
}

#[test]
fn without_the_card_the_serial_ports_float() {
    let mut h = hw(MachineConfig::ei_48k());
    for p in 0xE8..=0xEFu16 {
        assert_eq!(h.io_read(p), FLOATING, "{p:02X}");
    }
}

/// The FD1771's four registers, and the mirror `A4` being undecoded produces.
#[test]
fn the_controller_answers_where_the_decode_says_it_does() {
    let mut h = hw(MachineConfig::ei_48k_disk());
    // No drive selected: Z46A holds READY low and the chip says NOT READY. That is
    // also what the ROM's probe at 0696 needs to see — INC A / CP 02 wants a value
    // that is neither 00 nor FF.
    assert_eq!(h.peek(0x37EC), 0x80);
    assert_eq!(
        h.peek(0x37FC),
        0x80,
        "A4 reaches nothing, so 37FC mirrors 37EC"
    );

    // The track, sector and data registers are the other three addresses.
    h.poke(0x37ED, 12);
    h.poke(0x37EE, 34);
    assert_eq!(h.peek(0x37ED), 12);
    assert_eq!(h.peek(0x37EE), 34);
    assert_eq!(h.peek(0x37FE), 34, "and they mirror too");
}

#[test]
fn without_a_controller_the_disk_registers_float() {
    let h = hw(MachineConfig::ei_48k());
    assert_eq!(h.peek(0x37EC), FLOATING);
    assert_eq!(h.peek(0x37EF), FLOATING);
}

/// `Z47` is what tells the controller a drive is there; the one-shot is what takes
/// it away again.
#[test]
fn selecting_a_drive_makes_the_controller_ready() {
    let mut h = hw(MachineConfig::ei_48k_disk());
    h.poke(0x37E0, 0x01);
    assert_eq!(
        h.peek(0x37EC) & 0x80,
        0,
        "a selected drive is a ready drive"
    );
    h.cycle = crate::CYCLES_PER_MOTOR_ONESHOT;
    assert_eq!(
        h.peek(0x37EC) & 0x80,
        0x80,
        "the one-shot expired, Z47 cleared, and READY went with it"
    );
}

/// Sheet 1: `Z49E` puts the timer on `D7` and `Z49F` puts the FD1771 on `D6`.
#[test]
fn both_interrupt_sources_show_in_the_latch_and_on_the_int_line() {
    let mut h = hw(MachineConfig::ei_48k_disk());
    assert_eq!(h.peek(0x37E0), irq_status::UNDRIVEN);
    assert!(!h.irq_asserted());

    // Ask the controller for a Restore and let it finish.
    h.poke(0x37E0, 0x01);
    h.poke(0x37EC, 0x03);
    h.cycle = 1_000;
    assert_eq!(h.peek(0x37E0) & irq_status::FLOPPY, irq_status::FLOPPY);
    assert!(h.irq_asserted(), "Z34E pulls /INT low for the floppy too");

    // And the timer arrives on the other bit.
    h.ei.as_mut().unwrap().timer_intrq = true;
    assert_eq!(
        h.peek(0x37E0),
        irq_status::UNDRIVEN | irq_status::TIMER | irq_status::FLOPPY
    );

    // Reading 37E0 acknowledges the timer and nothing else: Z49F is a buffer, and
    // only the controller's own status register can drop INTRQ.
    h.read_bus(0x37E0);
    assert_eq!(h.peek(0x37E0), irq_status::UNDRIVEN | irq_status::FLOPPY);
    h.read_bus(0x37EC);
    assert_eq!(h.peek(0x37E0), irq_status::UNDRIVEN);
    assert!(!h.irq_asserted());
}

fn hw(cfg: MachineConfig) -> Hardware {
    Hardware::new(cfg, &crate::roms::Roms::embedded())
}

/// A snapshot whose hardware does not hang together is refused before anything is
/// replaced, and the machine goes on running. `restore` checked only the version and the
/// file's own fingerprint field and then copied everything in: a top of RAM past the RAM,
/// a short RAM, or a clock at the end of time panicked the machine thread at its first
/// access, which on Android aborts the app.
#[test]
fn a_snapshot_that_does_not_hang_together_is_refused() {
    let mut m =
        crate::Machine::new(MachineConfig::base_16k(), crate::roms::Roms::embedded()).unwrap();
    let good = m.snapshot();

    let mut snap = good.clone();
    snap.hw.ram_top = 0xFFFF;
    assert!(matches!(
        m.restore(&snap),
        Err(crate::SnapshotError::Invalid(_))
    ));

    let mut snap = good.clone();
    snap.hw.ram.truncate(100);
    assert!(matches!(
        m.restore(&snap),
        Err(crate::SnapshotError::Invalid(_))
    ));

    let mut snap = good.clone();
    snap.cpu.cycles = u64::MAX - 1;
    assert!(matches!(
        m.restore(&snap),
        Err(crate::SnapshotError::Invalid(_))
    ));

    // A machine whose own description has a floppy controller it does not carry.
    let mut snap = good.clone();
    snap.hw.cfg = MachineConfig::ei_48k_disk();
    assert!(m.restore(&snap).is_err());

    // Still the machine it was, and still running.
    assert_eq!(m.peek(0xFFFF), m.peek(0xFFFF));
    m.run_cycles(10_000);
    assert!(m.restore(&good).is_ok(), "a good snapshot still restores");
}

/// What falls off the front of the event queue is counted. It used to go without a
/// word, and with it printer output when a program wrote to ports nothing answers.
#[test]
fn events_pushed_past_the_queue_are_counted_as_dropped() {
    let mut h = hw(MachineConfig::base_16k());
    for value in 0..5000u32 {
        h.push_event(MachineEvent::UnknownPortWrite {
            port: 0,
            value: value as u8,
        });
    }
    assert_eq!(h.events.len(), 4096);
    assert_eq!(h.events_dropped.0, 904);
}

/// **`region` is checked against the bus, not against a table.**
///
/// The whole point of putting it in this file is that it describes the same map
/// `poke` dispatches on. A test listing the boundaries again would pass happily while
/// both descriptions were wrong together. So this pokes a byte into every region of
/// every RAM size and asks the machine what stuck, then compares that against
/// `Region::writable()`.
#[test]
fn region_matches_the_bus() {
    use crate::config::RamSize;

    for ram in [RamSize::K4, RamSize::K16, RamSize::K32, RamSize::K48] {
        let top = ram.top();
        // 32K and 48K are physically on the Expansion Interface bus, so they are not
        // legal on a bare keyboard unit.
        let mut cfg = if ram.needs_ei() {
            MachineConfig::ei_48k()
        } else {
            MachineConfig::base_16k()
        };
        cfg.ram = ram;

        let mut expected = alloc::vec![
            (0x0000u16, Region::Rom),
            (ROM_END, Region::Rom),
            (0x3000, Region::Unmapped),
            (EI_BASE - 1, Region::Unmapped),
            (EI_BASE, Region::EiLatch),
            (EI_END, Region::EiLatch),
            (KEYBOARD_BASE, Region::Keyboard),
            (KEYBOARD_END, Region::Keyboard),
            (VRAM_BASE, Region::Video),
            (VRAM_BASE + VRAM_LEN as u16 - 1, Region::Video),
            (RAM_BASE, Region::Ram),
            (top, Region::Ram),
        ];
        // 48K reaches FFFF, so there is nothing above it to ask about.
        if top < u16::MAX {
            expected.push((top + 1, Region::AboveRam));
            expected.push((u16::MAX, Region::AboveRam));
        }

        for (addr, want) in expected {
            assert_eq!(region(addr, top), want, "{addr:04X} on a {ram:?} machine");

            // A value the hardware is unlikely to be showing on its own — the floppy
            // controller answers 80 with no drive selected, and an idle keyboard row
            // reads 00 — and, not by accident, one with **bit 6 set**. Video RAM is
            // seven bits wide without the lowercase mod: `Video::write` drops D6 and
            // `Video::read` puts it back, so a probe with bit 6 clear would read back
            // changed and this test would call video RAM unwritable.
            const PROBE: u8 = 0x5A;
            assert_eq!(PROBE & 0x40, 0x40, "see the comment above");
            let mut h = hw(cfg.clone());
            h.poke(addr, PROBE);
            let stuck = h.peek(addr) == PROBE;
            assert_eq!(
                stuck,
                want.writable(),
                "{addr:04X} on a {ram:?} machine is {want:?}, which claims \
                 writable() == {}, but poking it {} stick",
                want.writable(),
                if stuck { "did" } else { "did not" }
            );
        }
    }
}

/// An expanded machine with every card fitted, for the activity tests below.
fn expanded() -> Hardware {
    let mut cfg = MachineConfig::ei_48k_disk();
    let ei = cfg.ei.as_mut().unwrap();
    ei.rs232 = true;
    ei.printer_port = true;
    cfg.printer = PrinterConfig::Capture;
    hw(cfg)
}

/// **The property the whole activity feature rests on: the debugger lights nothing.**
///
/// `peek` was already `&self`, so it could not have. `poke` is the one that could: the
/// memory editor, the disassembler's data view and the agent's `trs80_mem` all write
/// through it, and before the split `Bus::write` *was* `poke`. Someone typing `37EC`
/// into the memory editor to see what the controller does would have made the drive
/// light come on — an observation changing what it observes, which is exactly what the
/// read path was split to prevent.
#[test]
fn the_debugger_does_not_light_a_lamp() {
    let devices = [0x37E0u16, 0x37E4, 0x37E8, 0x37EC];
    let mut h = expanded();
    h.cycle = 5_000;

    for addr in devices {
        h.peek(addr);
        h.poke(addr, 0x01);
    }
    assert_eq!(
        (
            h.activity.floppy,
            h.activity.cassette,
            h.activity.printer,
            h.activity.rs232,
            h.activity.sound
        ),
        (None, None, None, None, None),
        "looking at the machine lit a lamp"
    );

    // And the CPU's own paths, over the same addresses, do. Asserting only the first
    // half would pass with the stamping deleted entirely.
    for addr in devices {
        h.read_bus(addr);
        h.write_bus(addr, 0x01);
    }
    assert_eq!(h.activity.floppy, Some(5_000));
    assert_eq!(h.activity.cassette, Some(5_000));
    assert_eq!(h.activity.printer, Some(5_000));
}

/// A read of `37E0` is the interrupt acknowledge, not the drive.
///
/// The 40 Hz handler reads it forty times a second on a machine whose controller is
/// idle — or absent — so stamping it would hold the floppy lamp lit for as long as the
/// clock was fitted and mean nothing at all.
#[test]
fn acknowledging_the_timer_is_not_disk_activity() {
    let mut h = expanded();
    h.cycle = 1_000;
    h.read_bus(0x37E0);
    assert_eq!(h.activity.floppy, None, "the interrupt ack lit the drive");
    // The write to the same address is `Z47`, which selects a drive and starts its
    // motor. That is activity.
    h.write_bus(0x37E0, 0x01);
    assert_eq!(h.activity.floppy, Some(1_000));
}

/// Port `FF` is two devices on one latch, and the motor relay tells them apart.
///
/// Without a discriminator every game with sound would flash the cassette lamp and
/// every tape load would flash the speaker, and neither lamp would carry information.
/// The relay is the one the machine has: it is what routes the DAC to the tape.
#[test]
fn the_cassette_port_and_the_speaker_are_told_apart() {
    // Relay open, level changing: a program using the port as a speaker.
    let mut h = expanded();
    h.cycle = 10;
    h.io_write(0xFF, 0x01);
    assert_eq!(h.activity.sound, Some(10), "a DAC change was not heard");
    assert_eq!(h.activity.cassette, None, "and it is not a tape");

    // Relay closed: the same writes are a tape being saved.
    let mut h = expanded();
    h.cycle = 20;
    h.io_write(0xFF, port_ff::MOTOR);
    assert_eq!(h.activity.cassette, Some(20));
    assert_eq!(h.activity.sound, None, "the motor was on, so this is tape");
    // Including the levels that follow, which on real hardware you can hear.
    h.cycle = 30;
    h.io_write(0xFF, port_ff::MOTOR | 0x02);
    assert_eq!(h.activity.cassette, Some(30));
    assert_eq!(h.activity.sound, None);

    // And reading it: `0241` reads this port twice per bit while loading.
    h.cycle = 40;
    h.io_read(0xFF);
    assert_eq!(h.activity.cassette, Some(40), "a tape read was not noticed");
    // With the relay open the same read is the mode-select readback, which the ROM
    // does while nothing is moving.
    h.io_write(0xFF, 0x00);
    h.cycle = 50;
    h.io_read(0xFF);
    assert_eq!(h.activity.cassette, Some(40), "a readback is not a tape");
}

/// The printer's *status poll* counts, not only the strobe.
///
/// This is the one lamp whose honesty depends on a read. A machine with a printer port
/// and nothing listening reads `FF` for ever, and the ROM's routine at `05D1` sits in
/// that poll — no byte is ever strobed, so a lamp wired only to the strobe would stay
/// dark while the machine was wedged printing. Flashing is the truest thing it can say.
#[test]
fn the_printer_strobe_is_noticed_even_when_nothing_captures_it() {
    let mut cfg = MachineConfig::ei_48k();
    cfg.ei.as_mut().unwrap().printer_port = true;
    cfg.printer = PrinterConfig::Off;
    let mut h = hw(cfg);
    h.cycle = 700;
    h.write_bus(0x37E8, b'A');
    assert_eq!(h.activity.printer, Some(700), "the strobe was not noticed");
    h.cycle = 800;
    h.read_bus(0x37E8);
    assert_eq!(
        h.activity.printer,
        Some(800),
        "the ready poll was not noticed"
    );
}

/// The printer lamp lights only with a printer port fitted: without one, `37E8` reaches
/// nothing. It lit on any access.
#[test]
fn the_printer_lamp_stays_dark_without_a_printer_port() {
    let mut cfg = MachineConfig::ei_48k();
    cfg.ei.as_mut().unwrap().printer_port = false;
    let mut h = hw(cfg);
    h.cycle = 700;
    h.write_bus(0x37E8, b'A');
    h.read_bus(0x37E8);
    assert_eq!(h.activity.printer, None);
}

/// The cassette unit is a latch on the Expansion Interface, which `/SYSRES` does not
/// reach, so after a reset the deck the machine reads is still the one `37E4` says. The
/// cassette went back to unit 1 while the latch went on saying 2.
#[test]
fn a_reset_keeps_the_cassette_unit_the_interface_latched() {
    let mut h = hw(MachineConfig::ei_48k());
    h.write_bus(0x37E4, 1);
    assert_eq!(h.cassette.unit(), 1);
    h.cassette.reset(h.cycle);
    assert_eq!(h.cassette.unit(), h.ei.as_ref().unwrap().cassette_unit);
}

/// The RS-232 ports stamp only when a card is there to answer them.
#[test]
fn the_serial_ports_only_count_with_a_card_fitted() {
    let mut bare = hw(MachineConfig::ei_48k());
    bare.cycle = 99;
    bare.io_read(0xE8);
    bare.io_write(0xE9, 0x41);
    assert_eq!(
        bare.activity.rs232, None,
        "an empty socket reported traffic"
    );

    let mut h = expanded();
    h.cycle = 99;
    h.io_read(0xEA);
    assert_eq!(h.activity.rs232, Some(99));
    h.cycle = 123;
    h.io_write(0xE9, 0x41);
    assert_eq!(h.activity.rs232, Some(123));
}

/// The stamp only moves forwards.
///
/// Two devices can be touched in either order within one slice, and a lamp asking "how
/// long ago" needs the most recent answer rather than the last one written.
#[test]
fn a_stamp_never_goes_backwards() {
    let mut h = expanded();
    h.cycle = 900;
    h.write_bus(0x37EC, 0x03);
    h.cycle = 100;
    h.write_bus(0x37EC, 0x03);
    assert_eq!(h.activity.floppy, Some(900));
}

/// A machine with no controller has nothing on that cable to light.
#[test]
fn without_a_controller_the_disk_registers_light_nothing() {
    let mut h = hw(MachineConfig::ei_48k());
    h.cycle = 400;
    h.read_bus(0x37EC);
    h.write_bus(0x37EC, 0x03);
    h.write_bus(0x37E0, 0x01);
    assert_eq!(h.activity.floppy, None);
}

#[test]
fn rom_is_readable_and_ignores_writes() {
    let mut h = hw(MachineConfig::base_16k());
    // The reset vector: DI / XOR A / JP 0674h.
    assert_eq!(h.peek(0x0000), 0xF3);
    assert_eq!(h.peek(0x0001), 0xAF);
    assert_eq!(h.peek(0x0002), 0xC3);
    h.write(0x0000, 0x00);
    assert_eq!(h.peek(0x0000), 0xF3, "writes to ROM are silently dropped");
}

#[test]
fn rom_b_contributes_only_its_first_four_kilobytes() {
    let h = hw(MachineConfig::base_16k());
    // An instruction straddles the ROM A/ROM B seam: CP 2Dh, opcode at 1FFF and
    // operand at 2000. If the split were anywhere else this would not hold.
    assert_eq!(h.peek(0x1FFF), 0xFE);
    assert_eq!(h.peek(0x2000), 0x2D);
    // 3000 onwards is the unmapped hole, not more ROM.
    assert_eq!(h.peek(0x3000), FLOATING);
}
