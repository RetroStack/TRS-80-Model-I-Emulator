//! The two double-density adapters, which are the same idea reached two ways.
//!
//! Both boards plug into the FD1771's socket with the 1771 plugged into them, add an
//! FD1791 alongside, and multiplex the drive signals between the two with a 74LS157.
//! Everything on the Expansion Interface's floppy sheet stays true: the drive-select
//! latch, the motor one-shot, `READY` from `Z46A` and `J5` are all inherited.
//!
//! They differ only in how software says which chip should answer. The Percom board
//! steals two opcodes the FD1771 does not define; the Radio Shack board watches the
//! sector register for values no real sector number reaches.

use super::{Controller, Fdc};
use crate::config::Doubler;

/// Written to `37EC`. Both are undefined FD1771 opcodes, which is why the board can
/// take them — but they sit inside the Write Track opcode space, so the intercept has
/// to be tested before the command is dispatched and a real `FORMAT` must still get
/// through.
pub const PERCOM_1771: u8 = 0xFE;
pub const PERCOM_1791: u8 = 0xFF;

/// Written to `37EE`, and decoded from the top three bits only.
///
/// A Model I sector number never exceeds `0x12`, so anything from `0x40` up is free to
/// carry a command: bits 7 and 6 pick the function, bit 5 its value, and bits 4 through
/// 0 reach nothing. That last part is not a guess — TRSDOS 2.7 on a Radio Shack doubler
/// selects the FD1791 by writing `0x81`, and a decoder that insisted on `0x80` would
/// leave it reading double-density tracks with a single-density controller.
pub const TANDY_SIDE0: u8 = 0x40;
pub const TANDY_SIDE1: u8 = 0x60;
pub const TANDY_1791: u8 = 0x80;
pub const TANDY_1771: u8 = 0xA0;
pub const TANDY_NO_PRECOMP: u8 = 0xC0;
pub const TANDY_PRECOMP: u8 = 0xE0;

/// The function a write to the sector register carries, or `None` for a sector number.
const fn tandy_function(value: u8) -> Option<u8> {
    match value >> 5 {
        // 000 and 001 are sector numbers 0x00-0x3F, which is every number a Model I
        // disk actually uses.
        0b000 | 0b001 => None,
        f => Some(f),
    }
}

impl Fdc {
    /// A write to the command register that the Percom board takes for itself.
    ///
    /// Returns whether the controller should be spared it. The board's decode watches
    /// the bus directly and does not care whether the FD1771 is busy.
    pub(super) fn percom_intercept(&mut self, value: u8) -> bool {
        if self.doubler != Doubler::Percom {
            return false;
        }
        match value {
            PERCOM_1771 => self.set_controller(Controller::Fd1771),
            PERCOM_1791 => self.set_controller(Controller::Fd1791),
            _ => return false,
        }
        true
    }

    /// A write to the sector register that the Radio Shack board acts on.
    ///
    /// It does not swallow it: the board watches the bus and the controller still
    /// latches the byte, so a program that wrote `0x80` meaning a sector number would
    /// find both things had happened.
    pub(super) fn tandy_intercept(&mut self, value: u8) {
        if self.doubler != Doubler::RadioShack {
            return;
        }
        let Some(f) = tandy_function(value) else {
            return;
        };
        match f << 5 {
            TANDY_SIDE0 => self.set_side(0),
            TANDY_SIDE1 => self.set_side(1),
            TANDY_1791 => self.set_controller(Controller::Fd1791),
            TANDY_1771 => self.set_controller(Controller::Fd1771),
            // Write precompensation shifts pulses a few hundred nanoseconds to counter
            // bit crowding on inner tracks. On an emulator that stores bytes rather
            // than flux it has no observable effect; it is tracked only because
            // software sets it and a front-end can honestly report what it asked for.
            TANDY_NO_PRECOMP => self.precompensation = false,
            TANDY_PRECOMP => self.precompensation = true,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::fdc::tests::{fdc_with, SEL0};
    use crate::disk::fdc::{status, REG_COMMAND, REG_SECTOR};
    use trs80_disk::Density;

    #[test]
    fn the_percom_board_switches_chips_from_the_command_register() {
        let mut f = fdc_with(Doubler::Percom);
        assert_eq!(f.density(), Density::Single);
        f.write(REG_COMMAND, PERCOM_1791, 0, SEL0);
        assert_eq!(f.controller(), Controller::Fd1791);
        assert_eq!(f.density(), Density::Double);
        f.write(REG_COMMAND, PERCOM_1771, 0, SEL0);
        assert_eq!(f.controller(), Controller::Fd1771);
    }

    /// `FE` and `FF` live inside the Write Track opcode space, so the one thing that
    /// must keep working is a real format.
    #[test]
    fn a_real_write_track_still_reaches_the_controller() {
        let mut f = fdc_with(Doubler::Percom);
        f.write(REG_COMMAND, 0xF4, 0, SEL0);
        assert!(
            f.status(0, SEL0) & status::BUSY != 0,
            "Write Track was swallowed by the doubler decode"
        );
    }

    /// Without the board fitted the FD1771 sees them, and does nothing with them.
    #[test]
    fn without_a_doubler_the_opcodes_reach_the_chip() {
        let mut f = fdc_with(Doubler::None);
        f.write(REG_COMMAND, PERCOM_1791, 0, SEL0);
        assert_eq!(f.controller(), Controller::Fd1771);
    }

    #[test]
    fn the_tandy_board_switches_chips_from_the_sector_register() {
        let mut f = fdc_with(Doubler::RadioShack);
        f.write(REG_SECTOR, TANDY_1791, 0, SEL0);
        assert_eq!(f.controller(), Controller::Fd1791);
        // And the controller latched the byte anyway: the board only watches.
        assert_eq!(f.sector(), TANDY_1791);
        f.write(REG_SECTOR, TANDY_1771, 0, SEL0);
        assert_eq!(f.controller(), Controller::Fd1771);
    }

    /// `J5` has no side-select line, so this is the only route to side 1 on a Model I.
    #[test]
    fn the_tandy_board_is_the_only_way_to_reach_side_one() {
        let mut f = fdc_with(Doubler::RadioShack);
        assert_eq!(f.side(), 0);
        f.write(REG_SECTOR, TANDY_SIDE1, 0, SEL0);
        assert_eq!(f.side(), 1);
        f.write(REG_SECTOR, TANDY_SIDE0, 0, SEL0);
        assert_eq!(f.side(), 0);

        // The Percom board has no such channel.
        let mut p = fdc_with(Doubler::Percom);
        p.write(REG_SECTOR, TANDY_SIDE1, 0, SEL0);
        assert_eq!(p.side(), 0);
        assert_eq!(p.sector(), TANDY_SIDE1, "it is just a sector number here");
    }

    #[test]
    fn precompensation_is_remembered_and_changes_nothing() {
        let mut f = fdc_with(Doubler::RadioShack);
        f.write(REG_SECTOR, TANDY_PRECOMP, 0, SEL0);
        assert!(f.precompensation());
        f.write(REG_SECTOR, TANDY_NO_PRECOMP, 0, SEL0);
        assert!(!f.precompensation());
    }

    /// `/SYSRES` reaches the board's flip-flop, so a reset is single density again.
    #[test]
    fn a_reset_returns_the_board_to_the_1771() {
        let mut f = fdc_with(Doubler::RadioShack);
        f.write(REG_SECTOR, TANDY_1791, 0, SEL0);
        f.write(REG_SECTOR, TANDY_SIDE1, 0, SEL0);
        f.reset(SEL0);
        assert_eq!(f.controller(), Controller::Fd1771);
        assert_eq!(f.side(), 0);
    }

    /// An ordinary sector number is never mistaken for a command.
    #[test]
    fn real_sector_numbers_pass_through_untouched() {
        let mut f = fdc_with(Doubler::RadioShack);
        for s in 0..0x40u8 {
            f.write(REG_SECTOR, s, 0, SEL0);
            assert_eq!(f.sector(), s);
            assert_eq!(f.controller(), Controller::Fd1771);
            assert_eq!(f.side(), 0);
        }
    }

    /// Only the top three bits are decoded. TRSDOS 2.7 writes `81` where the
    /// documentation says `80`, and a board that insisted on the documented value would
    /// leave it reading MFM tracks with an FM controller.
    #[test]
    fn the_low_bits_of_a_tandy_command_reach_nothing() {
        let mut f = fdc_with(Doubler::RadioShack);
        f.write(REG_SECTOR, 0x81, 0, SEL0);
        assert_eq!(f.controller(), Controller::Fd1791);
        assert_eq!(
            f.sector(),
            0x81,
            "and the controller still latched the byte"
        );
        f.write(REG_SECTOR, 0xBF, 0, SEL0);
        assert_eq!(f.controller(), Controller::Fd1771);
        f.write(REG_SECTOR, 0x7E, 0, SEL0);
        assert_eq!(f.side(), 1);
    }
}
