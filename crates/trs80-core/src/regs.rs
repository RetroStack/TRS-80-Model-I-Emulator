//! What the processor is doing, as data rather than as a sentence.
//!
//! There were four formatters for this before: the desktop debugger window built its own
//! three-line string, the agent's `trs80_state` built another, the agent's `call` built a third
//! for its result line, and both phones asked the agent for the second because writing a third
//! copy in Kotlin and a fourth in Swift was obviously wrong. None of the four decoded the flag
//! bits, which is the single thing a person stepping through code most wants to see, and no two
//! of them could be extended together.
//!
//! So this is the record, and one rendering of it. The record is what crosses the boundaries —
//! it rides in `MachineView`, so a front end reads the registers without interrupting the
//! machine thread — and the rendering is for the places that still want a line of text.
//!
//! Everything here is ASCII. A string produced in this crate is drawn by the desktop window and
//! is *not* covered by the test that checks the window's own literals against the font, so a
//! prettier arrow or a box-drawing character would ship as a tofu box with nothing to catch it.

use crate::Machine;
use serde::{Deserialize, Serialize};

/// How many words of stack travel with the registers.
///
/// A return address and a handful of pushes, which is what a stack window is for: enough to see
/// a lost `PUSH` or a `RET` about to go somewhere wrong. Anything deeper is a memory browser's
/// job at address SP, and this record is cloned by every reader on every frame.
pub const STACK_WORDS: usize = 8;

/// The flag bits, spelled out.
///
/// The Z80's `F` register is the one place where reading hex is genuinely harder than reading
/// the answer: deciding whether a `JR NZ` will be taken from `AF=0193` means knowing that bit 6
/// is zero, and nobody does that at a glance.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Flags {
    /// Bit 7. Set when the last result was negative.
    pub s: bool,
    /// Bit 6. Set when the last result was zero.
    pub z: bool,
    /// Bit 5. Undocumented, and carried because a debugger should not lie about what is there.
    pub f5: bool,
    /// Bit 4. Half carry, for the decimal adjust.
    pub h: bool,
    /// Bit 3. Undocumented, as bit 5.
    pub f3: bool,
    /// Bit 2. Parity after logic, overflow after arithmetic — the Z80 uses one bit for both.
    pub pv: bool,
    /// Bit 1. Set after a subtraction.
    pub n: bool,
    /// Bit 0. Carry.
    pub c: bool,
}

impl Flags {
    pub fn of(f: u8) -> Flags {
        Flags {
            s: f & 0x80 != 0,
            z: f & 0x40 != 0,
            f5: f & 0x20 != 0,
            h: f & 0x10 != 0,
            f3: f & 0x08 != 0,
            pv: f & 0x04 != 0,
            n: f & 0x02 != 0,
            c: f & 0x01 != 0,
        }
    }

    /// Eight characters, bit 7 first: the letter when set, `.` when clear.
    ///
    /// A fixed width so a column of them can be read down, and `.` rather than a space so that
    /// trailing clear flags are still visible at the end of a line.
    pub fn text(&self) -> alloc::string::String {
        let bit = |on: bool, c: char| if on { c } else { '.' };
        [
            bit(self.s, 'S'),
            bit(self.z, 'Z'),
            bit(self.f5, '5'),
            bit(self.h, 'H'),
            bit(self.f3, '3'),
            bit(self.pv, 'P'),
            bit(self.n, 'N'),
            bit(self.c, 'C'),
        ]
        .iter()
        .collect()
    }
}

/// Every register, the flags decoded, the shadow set, and the top of the stack.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Registers {
    pub pc: u16,
    pub sp: u16,
    pub af: u16,
    pub bc: u16,
    pub de: u16,
    pub hl: u16,
    /// The alternate set, after `EX AF,AF'` / `EXX`. Interrupt handlers live here, so a program
    /// that looks like it has lost `HL` has often only swapped it.
    pub af_alt: u16,
    pub bc_alt: u16,
    pub de_alt: u16,
    pub hl_alt: u16,
    pub ix: u16,
    pub iy: u16,
    pub i: u8,
    pub r: u8,
    pub im: u8,
    pub iff1: bool,
    pub iff2: bool,
    pub halted: bool,
    pub flags: Flags,
    /// Words at `sp` upward, lowest address first.
    ///
    /// Read with [`Machine::peek`], which is side-effect free — so a register readout that
    /// refreshes while the machine runs cannot consume the floppy controller's data register by
    /// looking at it.
    pub stack: [u16; STACK_WORDS],
}

impl Registers {
    pub fn of(m: &Machine) -> Registers {
        let c = &m.cpu;
        let mut stack = [0u16; STACK_WORDS];
        for (i, word) in stack.iter_mut().enumerate() {
            let at = c.sp.wrapping_add((i * 2) as u16);
            *word = u16::from_le_bytes([m.peek(at), m.peek(at.wrapping_add(1))]);
        }
        Registers {
            pc: c.pc,
            sp: c.sp,
            af: c.af(),
            bc: c.bc(),
            de: c.de(),
            hl: c.hl(),
            af_alt: u16::from_be_bytes([c.a2, c.f2]),
            bc_alt: u16::from_be_bytes([c.b2, c.c2]),
            de_alt: u16::from_be_bytes([c.d2, c.e2]),
            hl_alt: u16::from_be_bytes([c.h2, c.l2]),
            ix: c.ix,
            iy: c.iy,
            i: c.i,
            r: c.r,
            im: c.im,
            iff1: c.iff1,
            iff2: c.iff2,
            halted: c.halted,
            flags: Flags::of(c.f),
            stack,
        }
    }

    /// Three lines: the registers, the flags and the shadow set, then the stack.
    ///
    /// **The first line is byte-for-byte what `trs80_state what:["cpu"]` has always printed.**
    /// Its wording is asserted by tests and quoted in the agent's guide, and a debugger's
    /// convenience is not a reason to break a caller that has been parsing it.
    pub fn text(&self) -> alloc::string::String {
        use alloc::format;
        let mut out = format!(
            "PC={:04X} SP={:04X} AF={:04X} BC={:04X} DE={:04X} HL={:04X} \
             IX={:04X} IY={:04X} I={:02X} R={:02X} IM={} IFF1={} halted={}",
            self.pc,
            self.sp,
            self.af,
            self.bc,
            self.de,
            self.hl,
            self.ix,
            self.iy,
            self.i,
            self.r,
            self.im,
            self.iff1 as u8,
            self.halted as u8
        );
        out.push_str(&format!(
            "\nF={} AF'={:04X} BC'={:04X} DE'={:04X} HL'={:04X} IFF2={}",
            self.flags.text(),
            self.af_alt,
            self.bc_alt,
            self.de_alt,
            self.hl_alt,
            self.iff2 as u8
        ));
        out.push_str("\nstack");
        for w in self.stack {
            out.push_str(&format!(" {w:04X}"));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MachineConfig, Roms};

    fn machine() -> Machine {
        Machine::new(MachineConfig::base_16k(), Roms::embedded()).unwrap()
    }

    /// Every flag bit lands where the Z80 puts it.
    #[test]
    fn the_flag_bits_are_where_the_processor_keeps_them() {
        assert_eq!(Flags::of(0x00).text(), "........");
        assert_eq!(Flags::of(0xFF).text(), "SZ5H3PNC");
        // Zero and carry together, which is the pair anybody actually looks for.
        assert_eq!(Flags::of(0x41).text(), ".Z.....C");
        assert!(Flags::of(0x80).s);
        assert!(Flags::of(0x40).z);
        assert!(Flags::of(0x04).pv);
        assert!(Flags::of(0x02).n);
    }

    /// The record agrees with the processor it was read from, field by field.
    #[test]
    fn the_record_agrees_with_the_processor() {
        let mut m = machine();
        m.cpu.pc = 0x7D00;
        m.cpu.sp = 0x7FF0;
        m.cpu.a = 0x12;
        m.cpu.f = 0x41;
        m.cpu.b = 0x34;
        m.cpu.c = 0x56;
        m.cpu.ix = 0xBEEF;
        m.cpu.i = 0x7F;
        m.cpu.im = 2;
        m.cpu.iff1 = true;

        let r = Registers::of(&m);
        assert_eq!(r.pc, 0x7D00);
        assert_eq!(r.sp, 0x7FF0);
        assert_eq!(r.af, m.cpu.af());
        assert_eq!(r.bc, 0x3456);
        assert_eq!(r.ix, 0xBEEF);
        assert_eq!(r.i, 0x7F);
        assert_eq!(r.im, 2);
        assert!(r.iff1);
        assert!(r.flags.z, "F=41 has zero set");
        assert!(r.flags.c, "F=41 has carry set");
        assert!(!r.flags.s);
    }

    /// The stack window reads upward from SP, little-endian, and does not disturb anything.
    #[test]
    fn the_stack_window_reads_upward_from_sp() {
        let mut m = machine();
        m.cpu.sp = 0x7F00;
        // A return address and one pushed word, written the way the processor would.
        m.write_bytes(0x7F00, &[0x34, 0x12, 0x78, 0x56]);

        let r = Registers::of(&m);
        assert_eq!(r.stack[0], 0x1234, "the word at SP, little-endian");
        assert_eq!(r.stack[1], 0x5678, "the next word up");
        assert_eq!(r.stack.len(), STACK_WORDS);
    }

    /// The first line is the one the agent has always printed.
    ///
    /// Pinned by its exact shape rather than by eye: `trs80_state what:["cpu"]` is a documented
    /// readout, and this record took over producing it.
    #[test]
    fn the_first_line_is_the_readout_the_agent_already_had() {
        let mut m = machine();
        m.cpu.pc = 0x03E3;
        m.cpu.sp = 0x7FB5;
        let text = Registers::of(&m).text();
        let first = text.lines().next().unwrap();

        assert!(first.starts_with("PC=03E3 SP=7FB5 AF="), "{first}");
        assert!(first.contains(" IM=0 IFF1=0 halted=0"), "{first}");
        assert_eq!(first.matches('=').count(), 13, "thirteen fields, as before");

        // And the new lines are additions below it, not changes to it.
        let mut lines = text.lines();
        lines.next();
        assert!(lines.next().unwrap().starts_with("F="));
        assert!(lines.next().unwrap().starts_with("stack "));
        assert!(lines.next().is_none(), "three lines, no more");
    }
}
