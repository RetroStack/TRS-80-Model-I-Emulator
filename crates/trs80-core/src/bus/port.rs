//! Port `FF` and the ports the machine decodes: the cassette, the screen width, the character
//! generator, and the serial card.

use super::*;

/// Port `FF` bit assignments.
pub mod port_ff {
    /// Write: 32 double-width columns. The board takes this from the latch's *inverted*
    /// output, so the `MODESEL` line it drives is low here and high in 64-column mode.
    /// Read: bit 6 buffers `MODESEL` straight back onto the bus, so a set bit here
    /// reads back as a clear bit 6.
    pub const WIDE: u8 = 0x08;
    /// Cassette motor relay.
    pub const MOTOR: u8 = 0x04;
    /// The two-bit cassette output level.
    pub const CAS_LEVEL: u8 = 0x03;
    /// Write: the D input of the Japanese machine's character-generator flip-flop.
    /// Not part of the four-bit latch below — a separate 74LS74 on the same strobe.
    pub const CHARGEN: u8 = 0x80;
    /// Read: `MODESEL`, the mode-select line, buffered back onto the bus.
    pub const MODESEL_IN: u8 = 0x40;
    /// Read: the Expansion Interface, inverted — a clear bit means one is fitted.
    pub const EI_IN: u8 = 0x20;
    /// Read: the cassette input flip-flop.
    pub const CASSETTE_IN: u8 = 0x80;
}

impl Hardware {
    pub(super) fn read_port(&mut self, port: u16) -> u8 {
        match port as u8 {
            0xFF => {
                // Bit 5 reports the Expansion Interface — inverted, so 0 means
                // present. Bits 0-4 are undriven and float high, which is why a bare
                // machine in 64-column mode reads 7F with no tape signal.
                let mut v = FLOATING;
                if self.cfg.has_ei() {
                    v &= !port_ff::EI_IN;
                }
                // Bit 6 is `MODESEL` buffered back onto the bus by a 74LS367 that the
                // port-FF read decode enables. `MODESEL` is the latch's inverted bit 3,
                // so it is high in 64-column mode and low in 32 — the schematic labels
                // the net "0 = 32 characters/line, 1 = 64 characters/line". Read from
                // the latch rather than `video.wide`, because the wire leaves the latch
                // whether or not this configuration honours it for rendering.
                if self.port_ff & port_ff::WIDE != 0 {
                    v &= !port_ff::MODESEL_IN;
                }
                // Bit 7 is the cassette input flip-flop, not a live comparator level:
                // a tape pulse sets it and any OUT to this port clears it.
                let cycle = self.cycle;
                if !self.cassette.sample(cycle) {
                    v &= !port_ff::CASSETTE_IN;
                }
                // Reading this port with the relay closed is a tape being read — `0241`
                // does it twice per bit. With the relay open it is the mode-select
                // readback, and no tape is moving. Read from the latch rather than from
                // `Cassette`, for the same reason bit 6 above is: the wire leaves the
                // latch whatever the deck does with it.
                if self.port_ff & port_ff::MOTOR != 0 {
                    Activity::touch(&mut self.activity.cassette, cycle);
                }
                v
            }
            // The Expansion Interface decodes eight ports here, E8-EF; the card
            // qualifies them on A2 and answers on the lower four. The upper four are
            // decoded by the board and driven by nothing.
            p if Serial::decodes(p) => {
                let cycle = self.cycle;
                match &mut self.serial {
                    Some(s) => {
                        let v = s.read(p, cycle);
                        Activity::touch(&mut self.activity.rs232, cycle);
                        v
                    }
                    // Nothing to stamp: the board decodes the port but no card answers it.
                    None => FLOATING,
                }
            }
            _ => FLOATING,
        }
    }

    pub(super) fn write_port(&mut self, port: u16, value: u8) {
        match port as u8 {
            0xFF => {
                let old = self.port_ff;
                self.port_ff = value & 0x0F;
                let cycle = self.cycle;

                // Every write to this port clears the cassette input flip-flop,
                // whether or not the value changed. The ROM depends on it: `021E` is
                // `LD HL,0FF00h` falling into the port-FF writer, rewriting the port
                // unchanged purely for this side effect, and the read-bit routine at
                // `0241` calls it twice per bit. Note the deliberately different
                // predicate from the level log below — that records changes only.
                self.cassette.clear_latch(cycle);

                if (old ^ value) & port_ff::WIDE != 0 {
                    let wide = value & port_ff::WIDE != 0;
                    self.video.wide = wide;
                    self.push_event(MachineEvent::WidthChanged { wide });
                }
                if (old ^ value) & port_ff::MOTOR != 0 {
                    let on = value & port_ff::MOTOR != 0;
                    self.cassette.set_motor(cycle, on);
                    self.push_event(MachineEvent::CassetteMotor { cycle, on });
                }
                if (old ^ value) & port_ff::CAS_LEVEL != 0 {
                    self.cassette.set_level(cycle, value & port_ff::CAS_LEVEL);
                }

                // Two devices share this latch, and the relay is the discriminator the
                // machine itself has. Closed, this is tape: `CSAVE` lights the cassette
                // lamp alone — and `CSAVE` also drives the DAC, which is right, because on
                // real hardware you can hear a save through the speaker. Open, a changing
                // level is a program using the port as a speaker, which is what almost
                // every game with sound does. Without a discriminator the two lamps would
                // flash together for ever and neither would mean anything.
                if value & port_ff::MOTOR != 0 {
                    Activity::touch(&mut self.activity.cassette, cycle);
                } else if (old ^ value) & port_ff::CAS_LEVEL != 0 {
                    Activity::touch(&mut self.activity.sound, cycle);
                }

                // The character-generator flip-flop is a separate 74LS74 clocked by the
                // same write strobe, not part of the four-bit latch above — which is
                // why the edge is detected against its own state rather than against
                // `old`, whose bit 7 was masked away.
                if self.cfg.video.chargen == CharGenJumper::Switchable {
                    let alt = value & port_ff::CHARGEN != 0;
                    if alt != self.video.alt_charset {
                        self.video.alt_charset = alt;
                        self.push_event(MachineEvent::CharGenChanged { alt });
                    }
                }
            }
            p if Serial::decodes(p) && self.serial.is_some() => {
                let cycle = self.cycle;
                self.serial.as_mut().unwrap().write(p, value, cycle);
                Activity::touch(&mut self.activity.rs232, cycle);
            }
            _ => self.push_event(MachineEvent::UnknownPortWrite { port, value }),
        }
    }
}
