//! The FD1771, and the FD1791 a doubler adds beside it.
//!
//! This module is the chip's control plane: its four registers, the status byte it
//! assembles fresh on every read, and the head-positioning commands. The data path —
//! everything that moves bytes between the surface and the CPU — is in `transfer`.
//!
//! # Everything is answered from the cycle counter
//!
//! The controller schedules nothing. `BUSY` is a comparison against a deadline, the
//! data request is arithmetic on how many byte-times have passed since a transfer
//! began, and the index pulse is `cycle % revolution`. That is not an optimisation —
//! it is the only arrangement that works here, because a command is armed by a CPU
//! write *inside* the run loop's instruction batch, and the loop only looks at its
//! schedule between batches. A data request hung off the schedule would arrive up to
//! 29,568 T-states late against a byte time of 113.
//!
//! The one thing that does need a wake is `INTRQ`, so a machine sitting in a `HALT`
//! with interrupts enabled notices a command finishing. [`Fdc::next_wake`] reports that
//! deadline and the run loop bounds its slice on it.
//!
//! # Two chips, not one chip with a flag
//!
//! A doubler carries an FD1771 *and* an FD1791 with a 74LS157 multiplexing the drive
//! signals, so each keeps its own registers and a density switch does not carry them
//! across. The head position is in the [`Drive`], not in either chip, so software that
//! switches has to seek again — which is what the hardware does.

pub mod doubler;
mod transfer;

use super::drive::{Drive, DriveSpec};
use crate::config::Doubler;
use serde::{Deserialize, Serialize};
use transfer::Transfer;
use trs80_disk::Density;

/// Register selects, from `A1`/`A0`.
pub const REG_COMMAND: u8 = 0;
pub const REG_TRACK: u8 = 1;
pub const REG_SECTOR: u8 = 2;
pub const REG_DATA: u8 = 3;

/// Status bits. The low five mean the same thing after every command; the top three
/// depend on which kind was last issued.
pub mod status {
    pub const BUSY: u8 = 0x01;
    /// Type I only: the index hole is under the sensor.
    pub const INDEX: u8 = 0x02;
    /// Type II and III: the controller wants a byte moved.
    pub const DRQ: u8 = 0x02;
    /// Type I only.
    pub const TRACK_ZERO: u8 = 0x04;
    /// Type II and III: the CPU was too slow and a byte went past.
    pub const LOST_DATA: u8 = 0x04;
    pub const CRC_ERROR: u8 = 0x08;
    /// Type I only: the verify could not find the track it sought.
    pub const SEEK_ERROR: u8 = 0x10;
    /// Type II and III: no sector with that number came round.
    pub const NOT_FOUND: u8 = 0x10;
    /// Type I only.
    pub const HEAD_ENGAGED: u8 = 0x20;
    /// The record type, from the data address mark that was found.
    pub const RECORD_TYPE: u8 = 0x60;
    pub const WRITE_PROTECT: u8 = 0x40;
    pub const NOT_READY: u8 = 0x80;
}

/// Head-step rates for the FD1771 at the Expansion Interface's 1 MHz clock.
///
/// The ROM's boot loader uses `r = 11`, the slowest, which is why a 40-track restore
/// takes 0.8 s and still fits inside the 2.97 s motor one-shot.
const STEP_MS: [u64; 4] = [6, 6, 10, 20];

/// Settling time after a head load, when the `E` bit asks for it.
const SETTLE_MS: u64 = 15;

const fn ms(n: u64) -> u64 {
    crate::CPU_HZ * n / 1000
}

/// Which chip is answering.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Controller {
    /// FM only. What the Expansion Interface ships with.
    #[default]
    Fd1771,
    /// FM and MFM. What a doubler adds.
    Fd1791,
}

/// One chip's registers.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
struct Regs {
    command: u8,
    track: u8,
    sector: u8,
    data: u8,
    /// The settled part of the status byte. The moving parts — busy, the data request,
    /// the index hole — are or'd in when it is read.
    status: u8,
    /// Whether the last command was a Type I, which decides how the top bits read.
    type1: bool,
    /// Which way the head last moved, for a bare `Step`.
    stepped_in: bool,
    /// `HLD`, the chip's own head-load output.
    ///
    /// Set by the `h` flag of a Type I command, and by a verify — which cannot read
    /// anything with the head lifted. Type I status bit 5 is `HLD` **and** `HLT`, and
    /// the two come from different places: `HLT` is an input, wired on this board to
    /// "any drive is selected" (sheet 5, `Z46A`), while `HLD` is the chip's. Reporting
    /// the input alone made the bit say "a drive is selected", which it already says
    /// through `READY`.
    head_loaded: bool,
}

impl Regs {
    /// How the chip comes up. Taking `/MR` low and back high makes a WD controller
    /// execute a Restore, so its very first status read is a Type I one — which is
    /// what the ROM's probe at `0696` is looking at.
    const fn restored() -> Regs {
        Regs {
            command: 0,
            track: 0,
            sector: 0,
            data: 0,
            status: 0,
            type1: true,
            stepped_in: false,
            // `/MR` low and back high runs a Restore with the head loaded.
            head_loaded: true,
        }
    }
}

/// The controller.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Fdc {
    chips: [Regs; 2],
    active: Controller,
    /// Only a doubler can reach side 1 — `J5` has no side line.
    side: u8,
    /// Which adapter, if any, sits in the FD1771's socket.
    doubler: Doubler,
    /// Whether write precompensation was asked for. Nothing here depends on it.
    precompensation: bool,
    /// When the current command ends of its own accord: a seek arriving, or a transfer
    /// running out of revolution. `0` when idle.
    busy_until: u64,
    /// When `INTRQ` rises. `u64::MAX` when nothing is pending.
    intrq_at: u64,
    transfer: Option<Transfer>,
    pub drives: [Drive; 4],
}

impl Fdc {
    /// Whether a transfer decoded from a snapshot can go on: see [`crate::bus::Hardware`]'s check.
    pub(crate) fn check(&self) -> Result<(), &'static str> {
        match &self.transfer {
            Some(t) => t.check(),
            None => Ok(()),
        }
    }

    pub fn new(specs: [DriveSpec; 4], doubler: Doubler) -> Fdc {
        Fdc {
            chips: [Regs::restored(); 2],
            active: Controller::Fd1771,
            side: 0,
            doubler,
            precompensation: false,
            busy_until: 0,
            intrq_at: u64::MAX,
            transfer: None,
            drives: specs.map(Drive::new),
        }
    }

    fn chip(&self) -> &Regs {
        &self.chips[self.active as usize]
    }

    fn chip_mut(&mut self) -> &mut Regs {
        &mut self.chips[self.active as usize]
    }

    pub fn controller(&self) -> Controller {
        self.active
    }

    /// Switch chips. A doubler's flip-flop does this; the registers do not travel.
    pub fn set_controller(&mut self, c: Controller) {
        self.active = c;
    }

    pub fn density(&self) -> Density {
        match self.active {
            Controller::Fd1771 => Density::Single,
            Controller::Fd1791 => Density::Double,
        }
    }

    /// Which surface the head is on.
    ///
    /// This is the only thing that decides it, which is what makes side 1 unreachable
    /// without the Radio Shack doubler: `J5` on the Expansion Interface has no
    /// side-select line, and the Percom board does not add one — so nothing else in the
    /// machine can call [`set_side`](Self::set_side). Whether a *drive* is double-sided
    /// is therefore not a thing worth configuring: the image either has a second side or
    /// it does not, and the doubler either can reach it or cannot.
    pub fn side(&self) -> u8 {
        self.side
    }

    /// Select a surface. Reached only from the Radio Shack doubler's decode of a write
    /// to the sector register, which is the one channel the hardware provides.
    pub fn set_side(&mut self, side: u8) {
        self.side = side & 1;
    }

    pub fn doubler(&self) -> Doubler {
        self.doubler
    }

    pub fn precompensation(&self) -> bool {
        self.precompensation
    }

    /// `/MR` from `/SYSRES`. The chip resets, and its Restore homes the drives the select
    /// latch has selected, `select`: a reset leaves that latch alone, and a drive it does not
    /// select never sees the steps.
    pub fn reset(&mut self, select: u8) {
        self.chips = [Regs::restored(); 2];
        self.active = Controller::Fd1771;
        self.side = 0;
        self.precompensation = false;
        self.busy_until = 0;
        self.intrq_at = u64::MAX;
        self.transfer = None;
        for (n, d) in self.drives.iter_mut().enumerate() {
            if select & (1 << n) != 0 {
                d.seek_to(0);
            }
        }
    }

    /// Which drive the Expansion Interface's latch has selected, if any.
    pub fn selected(&self, select: u8) -> Option<usize> {
        (0..4).find(|&i| select & (1 << i) != 0)
    }

    /// `INTRQ`, which the Expansion Interface buffers onto `D6` of `37E0`.
    #[inline]
    pub fn intrq(&self, cycle: u64) -> bool {
        cycle >= self.intrq_at
    }

    /// The next moment anything observable changes, for the run loop to bound on.
    pub fn next_wake(&self) -> u64 {
        self.intrq_at
    }

    /// When INTRQ next rises for a Force Interrupt waiting on the index (`I2`): the start of
    /// the selected drive's next pulse. Never, when the last command was not one, or there is
    /// no disk turning under a selected head to pulse.
    fn on_index(&self, cycle: u64, select: u8) -> u64 {
        let cmd = self.chip().command;
        if cmd & 0xF0 != 0xD0 || cmd & 0x04 == 0 {
            return u64::MAX;
        }
        match self.selected(select).map(|n| &self.drives[n]) {
            Some(d) if d.spec.present && d.loaded() => {
                cycle - d.angle(cycle) + crate::disk::CYCLES_PER_REVOLUTION
            }
            _ => u64::MAX,
        }
    }

    fn busy(&self, cycle: u64) -> bool {
        cycle < self.busy_until
    }

    pub fn sector(&self) -> u8 {
        self.chip().sector
    }

    pub fn track_register(&self) -> u8 {
        self.chip().track
    }

    // ---- the bus face -----------------------------------------------------------

    /// Read a register without disturbing anything — for the debugger and the agent.
    pub fn peek(&self, reg: u8, cycle: u64, select: u8) -> u8 {
        match reg {
            REG_COMMAND => self.status(cycle, select),
            REG_TRACK => self.chip().track,
            REG_SECTOR => self.chip().sector,
            _ => self.peek_data(cycle).unwrap_or(self.chip().data),
        }
    }

    /// Read a register as the CPU does.
    pub fn read(&mut self, reg: u8, cycle: u64, select: u8) -> u8 {
        self.expire(cycle, select);
        match reg {
            REG_COMMAND => {
                // Reading the status register clears INTRQ. This is the WD contract and
                // the only thing that stops a handler re-entering for ever, because the
                // Expansion Interface's own D6 buffer is not a latch and cannot clear
                // anything itself. A Force Interrupt on the index raises it again at the
                // next pulse.
                self.intrq_at = self.on_index(cycle, select);
                self.status(cycle, select)
            }
            REG_TRACK => self.chip().track,
            REG_SECTOR => self.chip().sector,
            _ => self.read_data(cycle, select),
        }
    }

    pub fn write(&mut self, reg: u8, value: u8, cycle: u64, select: u8) {
        self.expire(cycle, select);
        match reg {
            REG_COMMAND => {
                if !self.percom_intercept(value) {
                    self.command(value, cycle, select);
                }
            }
            REG_TRACK => self.chip_mut().track = value,
            REG_SECTOR => {
                self.tandy_intercept(value);
                self.chip_mut().sector = value;
            }
            _ => self.write_data(value, cycle, select),
        }
    }

    /// The status byte, assembled fresh each time it is asked for.
    pub fn status(&self, cycle: u64, select: u8) -> u8 {
        let regs = self.chip();
        let mut s = regs.status;

        // Z46A on the Expansion Interface: READY is "any drive selected". The 34-pin bus
        // has no ready line of its own, so with nothing selected — including after the
        // motor one-shot has expired and cleared the latch — the chip reports NOT READY.
        // That is also what makes the ROM's power-on probe see a controller at all:
        // 0x80 is neither 0x00 nor 0xFF.
        let Some(n) = self.selected(select) else {
            return s | status::NOT_READY;
        };
        let drive = &self.drives[n];

        if self.busy(cycle) {
            s |= status::BUSY;
        }
        if regs.type1 {
            if drive.at_track_zero() {
                s |= status::TRACK_ZERO;
            }
            if drive.index(cycle) {
                s |= status::INDEX;
            }
            // Bit 5 is `HLD` AND `HLT`. Reaching here means a drive is selected, which
            // is `HLT` on this board (sheet 5: `Z46A` drives `HLT` and `READY` from the
            // same "any drive selected" term). `HLD` is the chip's own, set by the `h`
            // flag or a verify — so a `Step` with the head lifted now reads as lifted
            // instead of engaged.
            if regs.head_loaded {
                s |= status::HEAD_ENGAGED;
            }
            if drive.write_protected() {
                s |= status::WRITE_PROTECT;
            }
        } else if let Some(t) = &self.transfer {
            if self.drq(t, cycle) {
                s |= status::DRQ;
            }
        }
        s
    }

    // ---- commands ---------------------------------------------------------------

    fn command(&mut self, cmd: u8, cycle: u64, select: u8) {
        // Type IV terminates whatever is running, and is the only command accepted
        // while the chip is busy.
        if cmd & 0xF0 == 0xD0 {
            self.transfer = None;
            self.busy_until = 0;
            let regs = self.chip_mut();
            regs.command = cmd;
            regs.type1 = true;
            regs.status &= !(status::BUSY | status::DRQ);
            // The low nibble picks conditions to interrupt on; with none set the command
            // simply stops the controller without raising anything. `I3` is now; `I2` is
            // each index pulse, not now. The ready transitions `I1` and `I0` are taken as
            // now. On this board READY is the drive-select latch (`Z46A`), which the
            // controller sees only as each access hands it `select`, so it has no edge of its
            // own to wait for; a driver that asks for one is answered at once.
            self.intrq_at = if cmd & 0x0B != 0 {
                cycle
            } else {
                self.on_index(cycle, select)
            };
            return;
        }
        if self.busy(cycle) {
            return;
        }
        self.chip_mut().command = cmd;
        self.intrq_at = u64::MAX;

        match cmd & 0xF0 {
            0x00..=0x70 => self.type1(cmd, cycle, select),
            0x80 | 0x90 | 0xA0 | 0xB0 => self.type2(cmd, cycle, select),
            0xC0 | 0xE0 | 0xF0 => self.type3(cmd, cycle, select),
            _ => {}
        }
    }

    /// Restore, Seek and the three Steps.
    fn type1(&mut self, cmd: u8, cycle: u64, select: u8) {
        let rate = ms(STEP_MS[(cmd & 3) as usize]);
        let update = cmd & 0x10 != 0;
        let verify = cmd & 0x04 != 0;
        // `h` (bit 3) asks for the head at the start of the command; a verify needs it
        // too, because it has to read an ID field to check where it landed. A Type I
        // with neither leaves the head lifted, which is the whole point of the flag —
        // stepping with the head up is quieter and does not wear the surface.
        let head = cmd & 0x08 != 0 || verify;

        let Some(n) = self.selected(select) else {
            let r = self.chip_mut();
            r.type1 = true;
            r.head_loaded = head;
            r.status = 0;
            self.busy_until = 0;
            self.intrq_at = cycle;
            return;
        };

        // A drive that is not on the cable has no track-zero sensor to answer, so a Restore
        // never finds home. Its steps go nowhere, and nothing ever reads where they went.
        let present = self.drives[n].spec.present;
        let steps: u64;
        // Seek steps from what the track register says towards the data register, one step
        // at a time; it never knows where the head really is.
        let (track_reg, target) = {
            let r = &self.chips[self.active as usize];
            (r.track, r.data)
        };
        {
            let was_inwards = self.chips[self.active as usize].stepped_in;
            let drive = &mut self.drives[n];
            match cmd & 0xF0 {
                0x00 if !present => {
                    // The chip gives up after 255 steps with no TR00, and says so.
                    steps = 255;
                }
                0x00 => {
                    // Restore: outwards until the track-zero sensor fires, however wrong
                    // the track register happens to be.
                    steps = drive.head() as u64;
                    drive.seek_to(0);
                }
                0x10 => {
                    steps = u64::from(target.abs_diff(track_reg));
                    for _ in 0..steps {
                        drive.step(target > track_reg);
                    }
                }
                0x20 | 0x30 => {
                    steps = 1;
                    drive.step(was_inwards);
                }
                0x40 | 0x50 => {
                    steps = 1;
                    drive.step(true);
                }
                _ => {
                    steps = 1;
                    drive.step(false);
                }
            }
        }

        let was_inwards = self.chips[self.active as usize].stepped_in;
        {
            let r = self.chip_mut();
            r.type1 = true;
            r.head_loaded = head;
            r.status = 0;
            match cmd & 0xF0 {
                0x00 if !present => {
                    r.stepped_in = false;
                    r.status |= status::SEEK_ERROR;
                }
                0x00 => {
                    r.stepped_in = false;
                    r.track = 0;
                }
                0x10 => {
                    if target != track_reg {
                        r.stepped_in = target > track_reg;
                    }
                    r.track = r.data;
                }
                0x40 | 0x50 => {
                    r.stepped_in = true;
                    if update {
                        r.track = r.track.wrapping_add(1);
                    }
                }
                0x60 | 0x70 => {
                    r.stepped_in = false;
                    if update {
                        r.track = r.track.wrapping_sub(1);
                    }
                }
                _ if update => {
                    r.track = if was_inwards {
                        r.track.wrapping_add(1)
                    } else {
                        r.track.wrapping_sub(1)
                    };
                }
                _ => {}
            }
        }

        let mut elapsed = steps * rate;
        if verify {
            elapsed += ms(SETTLE_MS);
            // A verify reads ID fields, at the density this controller reads, until one names
            // the track the register claims. An empty drive fails, which is one way software
            // finds out there is nothing to read, and so does a track in the other density:
            // an FD1771 cannot read MFM at all. It took the first ID field whatever its
            // density.
            let want = self.chips[self.active as usize].track;
            let side = self.side;
            let density = self.density();
            let ok = present
                && self.drives[n].track(side).is_some_and(|t| {
                    (0..t.idams.len())
                        .filter_map(|i| t.sector_at(i))
                        .any(|f| f.density == density && !f.id_crc_error && f.id.track == want)
                });
            if !ok {
                self.chip_mut().status |= status::SEEK_ERROR;
            }
        }
        self.busy_until = cycle + elapsed.max(1);
        self.intrq_at = self.busy_until;
    }
}

impl Default for Fdc {
    fn default() -> Self {
        Fdc::new([DriveSpec::NONE; 4], Doubler::None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::drive::CYCLES_PER_REVOLUTION;
    use alloc::sync::Arc;
    use trs80_disk::jv1;

    pub(super) const SEL0: u8 = 0x01;

    pub(super) fn fdc() -> Fdc {
        fdc_with(crate::config::Doubler::None)
    }

    pub(super) fn fdc_with(doubler: crate::config::Doubler) -> Fdc {
        let mut f = Fdc::new(
            [
                DriveSpec::FITTED,
                DriveSpec::NONE,
                DriveSpec::NONE,
                DriveSpec::NONE,
            ],
            doubler,
        );
        f.drives[0].insert(Arc::new(jv1::blank(35)));
        f
    }

    /// Where the command would end on its own, the way a poll loop waits it out.
    pub(super) fn settle(f: &Fdc, cycle: u64) -> u64 {
        f.busy_until.max(cycle)
    }

    /// A drive that is not on the cable answers nothing: no index pulses, no track-zero
    /// sensor, no sectors.
    ///
    /// `DriveSpec::present` was read only by the settings screens. The controller treated
    /// any selected drive as a working one, so a missing drive 2 pulsed INDEX like a
    /// spinning disk, reported TRACK ZERO, and a Restore on it succeeded. A DOS probing
    /// for drives took it for one with a disk in.
    #[test]
    fn a_drive_not_on_the_cable_answers_nothing() {
        const SEL2: u8 = 0x04;
        let mut f = fdc();
        f.write(REG_COMMAND, 0x03, 0, SEL2);
        let done = settle(&f, 0);
        let s = f.status(done, SEL2);
        assert!(
            s & status::SEEK_ERROR != 0,
            "a Restore found track zero: {s:02X}"
        );
        assert_eq!(s & status::TRACK_ZERO, 0, "{s:02X}");
        assert_eq!(
            s & status::NOT_READY,
            0,
            "READY comes from the select latch"
        );
        for cycle in (done..done + 2 * CYCLES_PER_REVOLUTION).step_by(500) {
            assert_eq!(
                f.status(cycle, SEL2) & status::INDEX,
                0,
                "an index pulse at {cycle}"
            );
        }

        // Even with a disk somehow in it, nothing can be read from it.
        f.drives[2].insert(Arc::new(jv1::blank(35)));
        let at = done + 2 * CYCLES_PER_REVOLUTION;
        f.write(REG_SECTOR, 0, at, SEL2);
        f.write(REG_COMMAND, 0x8C, at, SEL2);
        let read = settle(&f, at);
        assert!(f.status(read, SEL2) & status::NOT_FOUND != 0);
    }

    /// An empty drive sends no index pulses either, because there is no disk for the hole
    /// to be in, but its track-zero sensor still works: that is the head carriage, not the
    /// disk.
    #[test]
    fn an_empty_drive_turns_no_index_past_the_sensor() {
        const SEL1: u8 = 0x02;
        let mut f = Fdc::new([DriveSpec::FITTED; 4], Doubler::None);
        f.write(REG_COMMAND, 0x03, 0, SEL1);
        let done = settle(&f, 0);
        let s = f.status(done, SEL1);
        assert!(s & status::TRACK_ZERO != 0, "{s:02X}");
        assert_eq!(s & status::SEEK_ERROR, 0, "{s:02X}");
        for cycle in (done..done + 2 * CYCLES_PER_REVOLUTION).step_by(500) {
            assert_eq!(
                f.status(cycle, SEL1) & status::INDEX,
                0,
                "an index pulse at {cycle}"
            );
        }
        // A drive with a disk in still pulses, once a revolution.
        f.drives[1].insert(Arc::new(jv1::blank(35)));
        let pulses = (done..done + 2 * CYCLES_PER_REVOLUTION)
            .step_by(500)
            .filter(|&c| f.status(c, SEL1) & status::INDEX != 0)
            .count();
        assert!(pulses > 0, "a loaded drive stopped pulsing");
    }

    /// Type I status bit 5 is `HLD` AND `HLT`, and only `HLT` was modelled — so the bit
    /// said "a drive is selected", which `READY` already says, and a `Step` issued with
    /// the head deliberately lifted read as though it were down.
    ///
    /// `HLT` on this board is "any drive is selected" (sheet 5: `Z46A` drives `HLT` and
    /// `READY` from the same term), so the drive-select half was right; the chip's own
    /// `HLD` was missing.
    #[test]
    fn the_head_load_bit_follows_the_command_that_asked_for_it() {
        let mut f = fdc();
        // Seek with h clear and no verify: step with the head lifted.
        f.write(REG_COMMAND, 0x10, 0, SEL0);
        let at = settle(&f, 0);
        assert_eq!(
            f.status(at, SEL0) & status::HEAD_ENGAGED,
            0,
            "a Type I with h clear leaves the head up"
        );

        // The same seek with h set loads it.
        f.write(REG_COMMAND, 0x18, at, SEL0);
        let at = settle(&f, at);
        assert_eq!(
            f.status(at, SEL0) & status::HEAD_ENGAGED,
            status::HEAD_ENGAGED,
            "h asks for the head and the bit should say so"
        );

        // And a verify needs the head whatever h says, because it has to read an ID.
        f.write(REG_COMMAND, 0x14, at, SEL0);
        let at = settle(&f, at);
        assert_eq!(
            f.status(at, SEL0) & status::HEAD_ENGAGED,
            status::HEAD_ENGAGED,
            "a verify cannot read with the head lifted"
        );
    }

    /// INTRQ rises when BUSY drops, never before. A multiple-record read that runs off
    /// the end of a track is where the two came apart: the retry spends five revolutions
    /// looking for a sector that is not there, `fail` defers INTRQ by exactly that, and
    /// `finish_transfer` then overwrote the deferral while leaving BUSY alone.
    ///
    /// The chip reported status 0x11 — BUSY and RECORD NOT FOUND at once, which cannot
    /// happen on real hardware — and held BUSY for a further second of emulated time. A
    /// driver waiting on INTRQ read a contradictory byte; one polling BUSY spun.
    #[test]
    fn interrupt_and_busy_never_overlap_when_a_multiple_read_runs_out() {
        let mut f = fdc();
        // A blank JV1 track has ten sectors, 0..=9. Start a multiple Read Sector at the
        // last one, so the continuation has nowhere to go.
        f.write(REG_SECTOR, 9, 0, SEL0);
        f.write(REG_COMMAND, 0x9C, 0, SEL0);

        // Drive it the way the ROM does: poll, and take every byte the moment it is
        // offered. Without draining, LOST DATA is set and the continuation — which is
        // where the defect lives — never runs at all.
        let mut at = 0u64;
        let end = crate::disk::CYCLES_PER_REVOLUTION * 12;
        let mut worst: Option<(u64, u8)> = None;
        while at < end {
            let s = f.status(at, SEL0);
            if s & status::DRQ != 0 {
                let _ = f.read(REG_DATA, at, SEL0);
            }
            if s & status::BUSY != 0 && f.intrq(at) {
                worst = Some((at, s));
                break;
            }
            at += 16;
        }
        assert!(
            worst.is_none(),
            "INTRQ rose while BUSY was still asserted: at cycle {}, status {:02X}. \
             The chip raises one as it drops the other; a driver waiting on INTRQ then \
             reads a status byte that says the command is still running.",
            worst.unwrap().0,
            worst.unwrap().1
        );
    }

    #[test]
    fn with_no_drive_selected_the_chip_reports_not_ready() {
        let f = fdc();
        assert_eq!(f.status(0, 0), status::NOT_READY);
        // Which is exactly what makes the ROM's probe conclude a controller is present:
        // LD A,(37EC) / INC A / CP 02 needs something that is neither 00 nor FF.
        assert!(
            f.status(0, 0).wrapping_add(1) >= 2,
            "the ROM would decide there is no controller"
        );
    }

    #[test]
    fn restore_drives_the_head_to_track_zero() {
        let mut f = fdc();
        f.drives[0].seek_to(20);
        f.write(REG_COMMAND, 0x03, 0, SEL0);
        assert!(f.status(0, SEL0) & status::BUSY != 0, "a seek takes time");
        let done = settle(&f, 0);
        assert_eq!(f.drives[0].head(), 0);
        assert_eq!(f.track_register(), 0);
        assert!(f.status(done, SEL0) & status::TRACK_ZERO != 0);
        assert!(f.intrq(done), "a completed command raises INTRQ");
    }

    /// Thirty-nine steps at the rate the ROM asks for, which has to fit in the one-shot.
    #[test]
    fn a_restore_takes_twenty_milliseconds_a_step() {
        let mut f = fdc();
        f.drives[0].seek_to(39);
        f.write(REG_COMMAND, 0x03, 0, SEL0);
        assert_eq!(f.busy_until, ms(20) * 39);
        assert!(
            f.busy_until < crate::CYCLES_PER_MOTOR_ONESHOT,
            "a restore must finish inside one motor one-shot"
        );
    }

    #[test]
    fn reading_the_status_register_clears_intrq() {
        let mut f = fdc();
        f.write(REG_COMMAND, 0x03, 0, SEL0);
        let done = settle(&f, 0);
        assert!(f.intrq(done));
        f.read(REG_COMMAND, done, SEL0);
        assert!(!f.intrq(done), "the status read did not clear INTRQ");
    }

    #[test]
    fn seek_moves_to_the_track_in_the_data_register() {
        let mut f = fdc();
        f.write(REG_DATA, 17, 0, SEL0);
        f.write(REG_COMMAND, 0x13, 0, SEL0);
        assert_eq!(f.drives[0].head(), 17);
        assert_eq!(f.track_register(), 17);
    }

    /// Seek steps the head by the difference between the data and track registers. The chip
    /// never knows where the head is, only what its track register says, so a register that
    /// is wrong takes the head somewhere else, and a verify then says so.
    ///
    /// The head went straight to the data register's track, so a lying track register was
    /// quietly put right.
    #[test]
    fn seek_steps_by_the_difference_between_the_registers() {
        let mut f = fdc();
        f.drives[0].seek_to(17);
        f.write(REG_TRACK, 0, 0, SEL0);
        f.write(REG_DATA, 17, 0, SEL0);
        f.write(REG_COMMAND, 0x10, 0, SEL0);
        assert_eq!(
            f.drives[0].head(),
            34,
            "the head went to the register's track"
        );
        assert_eq!(f.track_register(), 17);
    }

    /// A Step goes the way the last Seek or Restore went, as well as the last Step In or Step
    /// Out. Those two never set it, so after a Restore a Step carried on inwards.
    #[test]
    fn seek_and_restore_set_the_direction_a_step_takes() {
        let mut f = fdc();
        f.write(REG_COMMAND, 0x40, 0, SEL0); // step in
        let t = settle(&f, 0);
        f.write(REG_COMMAND, 0x00, t, SEL0); // restore
        let t = settle(&f, t);
        f.write(REG_COMMAND, 0x20, t, SEL0); // step, against the outer stop
        assert_eq!(f.drives[0].head(), 0, "a step after a restore went inwards");

        let t = settle(&f, t);
        f.drives[0].seek_to(20);
        f.write(REG_TRACK, 20, t, SEL0);
        f.write(REG_COMMAND, 0x50, t, SEL0); // step in, to 21
        let t = settle(&f, t);
        f.write(REG_DATA, 10, t, SEL0);
        f.write(REG_COMMAND, 0x10, t, SEL0); // seek outwards, to 10
        let t = settle(&f, t);
        f.write(REG_COMMAND, 0x20, t, SEL0); // step: outwards again
        assert_eq!(
            f.drives[0].head(),
            9,
            "a step after an outward seek went inwards"
        );
    }

    /// Force Interrupt with `I2` set interrupts at each index pulse; `I3` is the immediate
    /// one. Any condition bit raised INTRQ the moment the command was written.
    #[test]
    fn force_interrupt_on_index_waits_for_the_pulse() {
        let mut f = fdc();
        let mid = CYCLES_PER_REVOLUTION / 2;
        f.write(REG_COMMAND, 0xD4, mid, SEL0);
        assert!(!f.intrq(mid), "INTRQ rose mid-revolution");
        assert!(!f.intrq(CYCLES_PER_REVOLUTION - 1));
        assert!(
            f.intrq(CYCLES_PER_REVOLUTION),
            "the index pulse raised nothing"
        );
        assert_eq!(f.next_wake(), CYCLES_PER_REVOLUTION);
        // Every pulse: reading the status clears it until the next one.
        f.read(REG_COMMAND, CYCLES_PER_REVOLUTION, SEL0);
        assert!(!f.intrq(CYCLES_PER_REVOLUTION + 1));
        assert!(
            f.intrq(2 * CYCLES_PER_REVOLUTION),
            "only the first pulse interrupted"
        );

        let later = 2 * CYCLES_PER_REVOLUTION + mid;
        f.write(REG_COMMAND, 0xD8, later, SEL0);
        assert!(f.intrq(later), "I3 is immediate");
    }

    #[test]
    fn step_in_and_out_remember_the_direction() {
        let mut f = fdc();
        f.write(REG_COMMAND, 0x53, 0, SEL0); // step in, update
        assert_eq!(f.drives[0].head(), 1);
        assert_eq!(f.track_register(), 1);
        let t = settle(&f, 0);
        f.write(REG_COMMAND, 0x33, t, SEL0); // a bare step goes the same way again
        assert_eq!(f.drives[0].head(), 2);
        let t = settle(&f, t);
        f.write(REG_COMMAND, 0x73, t, SEL0); // step out
        assert_eq!(f.drives[0].head(), 1);
    }

    /// A verify on an empty drive fails, and on a real one does not.
    #[test]
    fn a_verified_seek_checks_the_id_field() {
        let mut f = fdc();
        f.write(REG_DATA, 5, 0, SEL0);
        f.write(REG_COMMAND, 0x17, 0, SEL0);
        let done = settle(&f, 0);
        assert_eq!(f.status(done, SEL0) & status::SEEK_ERROR, 0);

        f.drives[0].eject();
        f.write(REG_DATA, 5, done, SEL0);
        f.write(REG_COMMAND, 0x17, done, SEL0);
        let done = settle(&f, done);
        assert!(f.status(done, SEL0) & status::SEEK_ERROR != 0);
    }

    /// The index hole comes round five times a second, and the sensor sees it briefly.
    #[test]
    fn the_index_pulse_shows_in_the_type_one_status() {
        let mut f = fdc();
        f.write(REG_COMMAND, 0x03, 0, SEL0);
        let rev = super::super::CYCLES_PER_REVOLUTION;
        assert!(f.status(rev, SEL0) & status::INDEX != 0);
        assert_eq!(f.status(rev / 2, SEL0) & status::INDEX, 0);
    }

    /// Type IV stops whatever is running, which is how a driver recovers.
    #[test]
    fn force_interrupt_terminates_a_command() {
        let mut f = fdc();
        f.drives[0].seek_to(30);
        f.write(REG_COMMAND, 0x03, 0, SEL0);
        assert!(f.status(0, SEL0) & status::BUSY != 0);
        f.write(REG_COMMAND, 0xD8, 0, SEL0);
        assert_eq!(f.status(0, SEL0) & status::BUSY, 0);
        assert!(f.intrq(0), "D8 asks for an immediate interrupt");

        // D0 with no condition bits stops the controller without raising anything.
        f.write(REG_COMMAND, 0x03, 0, SEL0);
        f.write(REG_COMMAND, 0xD0, 0, SEL0);
        assert!(!f.intrq(0));
    }

    /// The registers belong to the chip; the head belongs to the drive.
    #[test]
    fn the_two_chips_keep_separate_registers() {
        let mut f = fdc();
        f.write(REG_TRACK, 11, 0, SEL0);
        f.set_controller(Controller::Fd1791);
        assert_eq!(f.track_register(), 0, "the 1791 has its own track register");
        f.write(REG_TRACK, 22, 0, SEL0);
        f.set_controller(Controller::Fd1771);
        assert_eq!(f.track_register(), 11);
        assert_eq!(f.drives[0].head(), 0);
    }

    #[test]
    fn a_reset_restores_the_head_and_the_registers() {
        let mut f = fdc();
        f.drives[0].seek_to(12);
        f.write(REG_TRACK, 12, 0, SEL0);
        f.set_controller(Controller::Fd1791);
        f.reset(SEL0);
        assert_eq!(f.controller(), Controller::Fd1771);
        assert_eq!(f.track_register(), 0);
        assert_eq!(f.drives[0].head(), 0);
    }

    /// `/MR` makes the chip run a Restore, and a Restore steps only the drive the select latch
    /// has selected, which a reset leaves alone. Every head was sent home.
    #[test]
    fn a_reset_homes_only_the_selected_drive() {
        let mut f = Fdc::new([DriveSpec::FITTED; 4], Doubler::None);
        f.drives[0].seek_to(12);
        f.drives[1].seek_to(20);
        f.reset(0x02);
        assert_eq!(f.drives[1].head(), 0);
        assert_eq!(
            f.drives[0].head(),
            12,
            "a drive the latch had not selected moved"
        );
    }

    #[test]
    fn the_status_of_an_idle_chip_is_believable() {
        let f = fdc();
        let s = f.status(0, SEL0);
        assert_eq!(s & status::BUSY, 0);
        assert_ne!(s, 0xFF);
    }
}
