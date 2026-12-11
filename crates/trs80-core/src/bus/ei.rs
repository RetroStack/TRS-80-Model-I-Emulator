//! The Expansion Interface: its latches, its interrupt status and the window `Z39` decodes.

use super::*;

/// The four latch groups `Z39` decodes, as [`Hardware::ei_group`] returns them.
const EI_IRQ: u8 = 0x00;
const EI_CASSETTE: u8 = 0x04;
const EI_PRINTER: u8 = 0x08;
const EI_DISK: u8 = 0x0C;

/// What a read of `37E0` reports.
///
/// Sheet 1 of the Rev D drawings: a 74LS367 pair enabled by `/37E0_READ` buffers the
/// two interrupt requests onto the bus — `Z49E` puts the timer on `D7` and `Z49F` the
/// floppy on `D6`. Nothing drives the remaining six bits.
pub mod irq_status {
    /// The Expansion Interface's 40 Hz crystal clock. This is `Z26B`'s `Q`: the tick
    /// sets it and a **read** of `37E0` clears it.
    pub const TIMER: u8 = 0x80;
    /// The floppy controller's `INTRQ` pin, buffered live rather than latched here —
    /// the chip's own rules clear it, by a status read or a new command.
    pub const FLOPPY: u8 = 0x40;
    /// `D5`–`D0` have no buffer behind them, so they float high. An idle read of
    /// `37E0` is `3F`, not `00`.
    pub const UNDRIVEN: u8 = 0x3F;
}

/// Expansion Interface state.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
pub struct Ei {
    /// `Z26B`'s `Q`, the 40 Hz timer's pending interrupt request.
    ///
    /// Sheet 7 wires `/37E0_READ` to `Z26A`'s set and `Z26B`'s clock, and nothing on
    /// that sheet is connected to `/37E0_WRITE` at all — so this is cleared by
    /// *reading* the latch, not by writing it.
    pub timer_intrq: bool,
    /// What `Z47` (74LS175) last latched from `D0`–`D3`.
    ///
    /// Private because it is only half the answer: the one-shot's falling edge is
    /// wired to `Z47`'s `/Mr`, so the latch clears itself when the motor stops. Ask
    /// [`drive_select`](Self::drive_select), which accounts for that.
    latched_select: u8,
    /// Cassette unit 1 or 2, from `37E4` bit 0.
    pub cassette_unit: u8,
    /// The cycle at which `Z33B`'s pulse ends.
    ///
    /// Evaluated lazily rather than scheduled, for the same reason the cassette input
    /// is: it is a deadline compare, so nothing has to be woken up to notice it.
    oneshot_until: u64,
}

impl Ei {
    /// `Z33B`'s output, which drives `MOTOR_ON` on `J5` through `Z41B`.
    ///
    /// Every write to `37E0` retriggers it, which is why a disk system writes the
    /// drive-select latch before each operation rather than once at the start.
    #[inline]
    pub fn motor_on(&self, cycle: u64) -> bool {
        cycle < self.oneshot_until
    }

    /// `Z47`'s outputs — which drives are selected right now.
    ///
    /// Zero once the one-shot has expired, because its falling edge is `Z47`'s `/Mr`.
    #[inline]
    pub fn drive_select(&self, cycle: u64) -> u8 {
        if self.motor_on(cycle) {
            self.latched_select
        } else {
            0
        }
    }

    #[cfg(test)]
    /// `Z46A` (74LS20) NANDs the four inverted latch outputs, so "any drive selected"
    /// is what reaches the FD1771's `READY` and `HLT`.
    ///
    /// The 34-pin Shugart bus has no ready line, so the board synthesises one from the
    /// latch. A controller asked to do anything with no drive selected — or more than
    /// 2.97 s after the last `37E0` write — reports NOT READY.
    #[inline]
    pub fn ready(&self, cycle: u64) -> bool {
        self.drive_select(cycle) != 0
    }
}

impl Hardware {
    /// Note that the CPU touched something in the Expansion Interface window.
    ///
    /// Which lamp depends on the latch group and, for two of them, on the direction —
    /// they are not symmetric on the board.
    pub(super) fn stamp_ei(&mut self, addr: u16, write: bool) {
        // No Expansion Interface, no latches: `Z39` is on that board, and the window
        // floats. `ei_read` and `ei_write` both return early for the same reason.
        if self.ei.is_none() {
            return;
        }
        let cycle = self.cycle;
        match Self::ei_group(addr) {
            // A *read* of `37E0` is the interrupt acknowledge, which a 40 Hz handler does
            // forty times a second on a machine with no controller at all — so it says
            // nothing about the drive. A *write* is `Z47`, the drive-select latch, which
            // also retriggers the motor one-shot.
            EI_IRQ if write && self.fdc.is_some() => {
                Activity::touch(&mut self.activity.floppy, cycle)
            }
            // `37E4` routes the motor relay to a deck. `Z39` pin 6 goes nowhere, so this
            // group has no read strobe to stamp.
            EI_CASSETTE if write => Activity::touch(&mut self.activity.cassette, cycle),
            // Both directions. The write is the byte going out; the read is the ROM's
            // ready poll at `05D1`, and stamping *that* is what makes this lamp honest on
            // a machine with nothing listening — `LPRINT` there hangs in the poll for
            // ever, and a lit lamp is the truest thing such a machine can say.
            EI_PRINTER if self.cfg.ei.is_some_and(|ei| ei.printer_port) => {
                Activity::touch(&mut self.activity.printer, cycle)
            }
            EI_DISK if self.fdc.is_some() => Activity::touch(&mut self.activity.floppy, cycle),
            _ => {}
        }
    }

    /// The Expansion Interface window, read the way the CPU reads it.
    ///
    /// Split from [`ei_read`](Self::ei_read) rather than folded into it because the
    /// value and the side effect are different questions: the debugger asks the first
    /// without wanting the second.
    pub(super) fn ei_read_acknowledging(&mut self, addr: u16) -> u8 {
        match Self::ei_group(addr) {
            EI_IRQ => {
                let value = self.ei_read(addr);
                // `/37E0_READ` is `Z26B`'s clock and its `D` is grounded, so the rising
                // edge at the end of the read clears the request. A *write* does not:
                // sheet 7 has nothing connected to `/37E0_WRITE` at all.
                if let Some(ei) = &mut self.ei {
                    ei.timer_intrq = false;
                }
                value
            }
            // The FD1771's own registers: reading the status clears `INTRQ` and reading
            // the data register takes a byte off the surface.
            EI_DISK if self.fdc.is_some() => {
                let (reg, cycle, select) = self.fdc_access(addr);
                self.fdc.as_mut().unwrap().read(reg, cycle, select)
            }
            _ => self.ei_read(addr),
        }
    }

    /// The three things every FD1771 register access needs: which register, when, and
    /// which drives `Z47` currently has selected.
    pub(super) fn fdc_access(&self, addr: u16) -> (u8, u64, u8) {
        let cycle = self.cycle;
        let select = self.ei.as_ref().map_or(0, |ei| ei.drive_select(cycle));
        ((addr & 3) as u8, cycle, select)
    }

    /// Which of the four latch groups an address falls in.
    ///
    /// `Z39` (74LS155) decodes `A3` and `A2` and nothing else, so `A1` and `A0` make
    /// each *latch* group a four-byte alias, and `A4` reaches nothing on the board at
    /// all — which is why this masks the address down to two bits rather than comparing
    /// it. The controller group is not aliased: the FD1771 has `A1` and `A0` of its own
    /// and decodes four registers from them.
    #[inline]
    pub(super) const fn ei_group(addr: u16) -> u8 {
        (addr as u8) & 0x0C
    }

    pub(super) fn ei_read(&self, addr: u16) -> u8 {
        let Some(ei) = &self.ei else {
            return FLOATING;
        };
        match Self::ei_group(addr) {
            EI_IRQ => {
                // Only two bits have a buffer behind them; the rest float high.
                let mut v = irq_status::UNDRIVEN;
                if ei.timer_intrq {
                    v |= irq_status::TIMER;
                }
                // `Z49F` is a buffer, not a latch: it reports the FD1771's `INTRQ` pin
                // as it stands right now, so nothing here can clear it. Only a read of
                // the controller's own status register does.
                if self.fdc.as_ref().is_some_and(|f| f.intrq(self.cycle)) {
                    v |= irq_status::FLOPPY;
                }
                v
            }
            // `Z39` pin 6 goes nowhere: the cassette-select group has no read strobe.
            EI_CASSETTE => FLOATING,
            EI_PRINTER => match self.cfg.printer {
                // The four 74LS367 buffers put /BUSY, /OUT_OF_PAPER, /UNIT_SELECT and
                // /FAULT on D7..D4; D3..D0 have no buffer and float. The ROM's printer
                // routine at 05D1 is `AND F0 / CP 30`, so ready is 0011 on top and the
                // four floating bits make that 3F. With nothing attached every input
                // floats too, the port reads FF, and LPRINT hangs — as it should.
                PrinterConfig::Capture => 0x3F,
                PrinterConfig::Off => FLOATING,
            },
            // 37EC-37EF: the FD1771 registers, looked at without disturbing them.
            // With no controller card the bus floats and the ROM's probe correctly
            // concludes there is no disk.
            _ => match &self.fdc {
                Some(fdc) => {
                    let (reg, cycle, select) = self.fdc_access(addr);
                    fdc.peek(reg, cycle, select)
                }
                None => FLOATING,
            },
        }
    }

    pub(super) fn ei_write(&mut self, addr: u16, value: u8) {
        if self.ei.is_none() {
            return;
        }
        match Self::ei_group(addr) {
            EI_IRQ => {
                let cycle = self.cycle;
                let ei = self.ei.as_mut().unwrap();
                // `Z47` (74LS175) latches the low four bits, and the same strobe
                // retriggers `Z33B`. The write does *not* acknowledge anything; that is
                // `/37E0_READ`'s job.
                let select = value & 0x0F;
                let changed = ei.drive_select(cycle) != select;
                ei.latched_select = select;
                ei.oneshot_until = cycle + crate::CYCLES_PER_MOTOR_ONESHOT;
                // On change only. A disk system writes this latch on every operation
                // and again just to keep the motor turning, and an unconditional event
                // would evict everything else from the 4096-entry ring within a second
                // of a `DIR`.
                if changed {
                    self.push_event(MachineEvent::DiskSelect(select));
                }
            }
            EI_CASSETTE => {
                let unit = value & 1;
                let cycle = self.cycle;
                self.ei.as_mut().unwrap().cassette_unit = unit;
                self.cassette.set_unit(cycle, unit);
                self.push_event(MachineEvent::CassetteUnit(unit));
            }
            EI_PRINTER if self.cfg.printer == PrinterConfig::Capture => {
                self.push_event(MachineEvent::PrinterByte(value));
            }
            EI_DISK if self.fdc.is_some() => {
                let (reg, cycle, select) = self.fdc_access(addr);
                self.fdc.as_mut().unwrap().write(reg, value, cycle, select);
            }
            _ => {}
        }
    }

    /// True while something is pulling the Z80 `INT` line low.
    ///
    /// Two 7416 open-collector drivers share the line, so this is an OR of the sources.
    /// The timer's request is level-triggered and stays asserted until a handler
    /// *reads* `37E0`; Level II never enables interrupts, so on a cassette system it
    /// simply never fires.
    #[inline]
    pub fn irq_asserted(&self) -> bool {
        self.ei.as_ref().is_some_and(|ei| ei.timer_intrq)
            || self.fdc.as_ref().is_some_and(|f| f.intrq(self.cycle))
    }

    /// When the controller next changes something the CPU could notice, for the run
    /// loop to bound its slice on.
    ///
    /// Only `INTRQ` needs this. Everything else the FD1771 exposes is computed at the
    /// moment it is read, so a machine that is polling sees it without being woken; a
    /// machine sitting in a `HALT` waiting for the interrupt would not.
    ///
    /// A request that has *already* risen is not a wake-up: it stays asserted until a
    /// handler reads the status register, and a boundary in the past would stop the run
    /// loop making any progress at all.
    #[inline]
    pub fn fdc_wake(&self, now: u64) -> u64 {
        match self.fdc.as_ref().map_or(u64::MAX, Fdc::next_wake) {
            at if at > now => at,
            _ => u64::MAX,
        }
    }

    /// The 40 Hz tick sets `Z26B`.
    pub fn raise_timer_irq(&mut self) {
        if let Some(ei) = &mut self.ei {
            ei.timer_intrq = true;
        }
    }
}
