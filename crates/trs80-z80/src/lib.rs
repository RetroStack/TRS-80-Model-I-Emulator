//! A Zilog Z80 CPU core.
//!
//! Scope and accuracy:
//!
//! * Every documented and undocumented opcode, including the `IXH`/`IXL`/`IYH`/`IYL`
//!   half-registers, `SLL`, the `ED` duplicates, and the `DD CB`/`FD CB` forms with
//!   their register-copy side effect.
//! * The undocumented `X` (bit 3) and `Y` (bit 5) flags, including the `Q` register
//!   behaviour of `SCF`/`CCF` and the `MEMPTR`/`WZ` behaviour of `BIT b,(HL)`.
//! * Exact T-state totals, accumulated per bus access and per internal operation
//!   rather than read from a table, so the arithmetic is visible at the use site.
//!
//! Timing is **instruction-granular, not M-cycle-granular**: [`Cpu::step`] runs one
//! whole instruction (prefix chains included) and reports its total cost. That is a
//! deliberate choice for the TRS-80 Model I, which has no memory contention, no wait
//! states and no beam-racing video, so nothing in the machine can observe where
//! within an instruction a bus cycle falls. It keeps a per-cycle callback out of the
//! hot loop entirely.

#![no_std]

extern crate alloc;

pub mod disasm;
mod exec;

/// Carry.
pub const CF: u8 = 0x01;
/// Add/Subtract.
pub const NF: u8 = 0x02;
/// Parity/Overflow.
pub const PF: u8 = 0x04;
/// Undocumented, copy of bit 3 of the result.
pub const XF: u8 = 0x08;
/// Half carry.
pub const HF: u8 = 0x10;
/// Undocumented, copy of bit 5 of the result.
pub const YF: u8 = 0x20;
/// Zero.
pub const ZF: u8 = 0x40;
/// Sign.
pub const SF: u8 = 0x80;

/// The two undocumented flags, which are copied around together often enough to
/// deserve a name.
pub const XYF: u8 = XF | YF;

/// Everything the CPU needs from the outside world.
///
/// All four methods take `&mut self` so an implementation can count accesses, trip
/// breakpoints, or mark video memory dirty.
pub trait Bus {
    fn read(&mut self, addr: u16) -> u8;
    fn write(&mut self, addr: u16, val: u8);
    fn io_read(&mut self, port: u16) -> u8;
    fn io_write(&mut self, port: u16, val: u8);

    /// The byte the interrupting device places on the data bus during an interrupt
    /// acknowledge cycle. Only consulted in interrupt modes 0 and 2.
    ///
    /// The TRS-80 Model I has no vector hardware at all — nothing drives the bus, so
    /// it floats high and the CPU reads `0xFF`, which in mode 0 is `RST 38h`. That is
    /// the same address mode 1 uses, and the same 13 T-states, which is why the machine
    /// works identically in either mode.
    fn irq_vector(&mut self) -> u8 {
        0xFF
    }
}

/// Which 16-bit register the current instruction means by "HL".
///
/// A `DD` prefix substitutes `IX` and a `FD` prefix substitutes `IY`, both for the
/// register pair itself and for its two halves.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Index {
    #[default]
    Hl,
    Ix,
    Iy,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Cpu {
    pub a: u8,
    pub f: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub h: u8,
    pub l: u8,

    pub a2: u8,
    pub f2: u8,
    pub b2: u8,
    pub c2: u8,
    pub d2: u8,
    pub e2: u8,
    pub h2: u8,
    pub l2: u8,

    pub ix: u16,
    pub iy: u16,
    pub sp: u16,
    pub pc: u16,

    pub i: u8,
    pub r: u8,

    pub iff1: bool,
    pub iff2: bool,
    /// Interrupt mode, 0..=2.
    pub im: u8,
    pub halted: bool,

    /// The internal `WZ` register, usually called `MEMPTR`. It is not architecturally
    /// visible, but `BIT b,(HL)` leaks its high byte into the X and Y flags, so it has
    /// to be modelled to pass any serious conformance suite.
    pub wz: u16,

    /// The value the previous instruction wrote to `F`, or zero if it did not write
    /// `F` at all. `SCF` and `CCF` derive their X and Y flags from this; see
    /// `scf_ccf_xy` in `exec.rs`.
    pub q: u8,

    /// Set by `EI`, which defers interrupt acceptance until after the following
    /// instruction so that `EI / RET` cannot be interrupted between the two.
    pub ei_pending: bool,

    /// Total T-states since power-on. Free-running; the machine derives all of its
    /// timing from this.
    pub cycles: u64,
}

impl Default for Cpu {
    fn default() -> Self {
        Self::new()
    }
}

impl Cpu {
    pub fn new() -> Self {
        // Power-on state: everything set, which is what a real Z80's registers hold
        // after reset asserts (reset only clears PC, I, R, IFF and the interrupt mode).
        Cpu {
            a: 0xFF,
            f: 0xFF,
            b: 0xFF,
            c: 0xFF,
            d: 0xFF,
            e: 0xFF,
            h: 0xFF,
            l: 0xFF,
            a2: 0xFF,
            f2: 0xFF,
            b2: 0xFF,
            c2: 0xFF,
            d2: 0xFF,
            e2: 0xFF,
            h2: 0xFF,
            l2: 0xFF,
            ix: 0xFFFF,
            iy: 0xFFFF,
            sp: 0xFFFF,
            pc: 0,
            i: 0,
            r: 0,
            iff1: false,
            iff2: false,
            im: 0,
            halted: false,
            wz: 0,
            q: 0,
            ei_pending: false,
            cycles: 0,
        }
    }

    /// Assert `RESET`. Clears `PC`, `I`, `R`, both interrupt flip-flops and the
    /// interrupt mode, as the real chip does, and leaves every other register alone. It also
    /// brings the chip out of `HALT`, drops an `EI` still waiting to take effect, and clears the hidden
    /// `WZ` and `Q`, which a reset starts the chip without.
    pub fn reset(&mut self) {
        self.pc = 0;
        self.i = 0;
        self.r = 0;
        self.iff1 = false;
        self.iff2 = false;
        self.im = 0;
        self.halted = false;
        self.ei_pending = false;
        self.wz = 0;
        self.q = 0;
    }

    // ---- register pair accessors ------------------------------------------------

    #[inline]
    pub fn af(&self) -> u16 {
        u16::from_be_bytes([self.a, self.f])
    }
    #[inline]
    pub fn bc(&self) -> u16 {
        u16::from_be_bytes([self.b, self.c])
    }
    #[inline]
    pub fn de(&self) -> u16 {
        u16::from_be_bytes([self.d, self.e])
    }
    #[inline]
    pub fn hl(&self) -> u16 {
        u16::from_be_bytes([self.h, self.l])
    }

    /// The shadow `AF'`, high byte first like [`af`](Self::af).
    #[inline]
    pub fn af2(&self) -> u16 {
        u16::from_be_bytes([self.a2, self.f2])
    }
    /// The shadow `BC'`.
    #[inline]
    pub fn bc2(&self) -> u16 {
        u16::from_be_bytes([self.b2, self.c2])
    }
    /// The shadow `DE'`.
    #[inline]
    pub fn de2(&self) -> u16 {
        u16::from_be_bytes([self.d2, self.e2])
    }
    /// The shadow `HL'`.
    #[inline]
    pub fn hl2(&self) -> u16 {
        u16::from_be_bytes([self.h2, self.l2])
    }

    /// Used only by `POP AF`, which loads `F` wholesale rather than computing it.
    /// That does not latch `Q`: only an instruction that *calculates* flags does.
    #[inline]
    pub fn set_af(&mut self, v: u16) {
        self.a = (v >> 8) as u8;
        self.f = v as u8;
    }
    #[inline]
    pub fn set_bc(&mut self, v: u16) {
        self.b = (v >> 8) as u8;
        self.c = v as u8;
    }
    #[inline]
    pub fn set_de(&mut self, v: u16) {
        self.d = (v >> 8) as u8;
        self.e = v as u8;
    }
    #[inline]
    pub fn set_hl(&mut self, v: u16) {
        self.h = (v >> 8) as u8;
        self.l = v as u8;
    }

    /// Every write to `F` goes through here so that `Q` stays correct without the
    /// call sites having to remember it.
    #[inline]
    pub(crate) fn set_f(&mut self, v: u8) {
        self.f = v;
        self.q = v;
    }

    #[inline]
    pub(crate) fn flag(&self, mask: u8) -> bool {
        self.f & mask != 0
    }

    #[inline]
    pub(crate) fn index_reg(&self, idx: Index) -> u16 {
        match idx {
            Index::Hl => self.hl(),
            Index::Ix => self.ix,
            Index::Iy => self.iy,
        }
    }

    #[inline]
    pub(crate) fn set_index_reg(&mut self, idx: Index, v: u16) {
        match idx {
            Index::Hl => self.set_hl(v),
            Index::Ix => self.ix = v,
            Index::Iy => self.iy = v,
        }
    }

    // ---- bus helpers ------------------------------------------------------------
    //
    // Each of these charges the T-states its bus cycle costs, so instruction timing
    // falls out of the code path rather than a parallel table that can drift.

    /// M1 opcode fetch: 4 T-states, advances `PC`, bumps the refresh counter.
    ///
    /// Every M1 cycle also resets `Q` — including the M1 of a `DD`/`FD`/`ED`/`CB`
    /// prefix, which is why a prefixed `SCF` sees a cleared `Q` and therefore takes
    /// its undocumented flags from `A | F` where the unprefixed form takes them from
    /// `A` alone.
    #[inline]
    pub(crate) fn fetch_op<B: Bus>(&mut self, bus: &mut B) -> u8 {
        self.q = 0;
        let v = bus.read(self.pc);
        self.pc = self.pc.wrapping_add(1);
        self.bump_r();
        self.cycles += 4;
        v
    }

    /// The refresh counter increments once per M1 cycle, and bit 7 is not part of the
    /// counter — software that reads `R` for entropy relies on both halves of that.
    #[inline]
    pub(crate) fn bump_r(&mut self) {
        self.r = (self.r & 0x80) | (self.r.wrapping_add(1) & 0x7F);
    }

    /// Operand byte fetch: 3 T-states, advances `PC`, does *not* bump `R`.
    #[inline]
    pub(crate) fn imm8<B: Bus>(&mut self, bus: &mut B) -> u8 {
        let v = bus.read(self.pc);
        self.pc = self.pc.wrapping_add(1);
        self.cycles += 3;
        v
    }

    #[inline]
    pub(crate) fn imm16<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let lo = self.imm8(bus) as u16;
        let hi = self.imm8(bus) as u16;
        (hi << 8) | lo
    }

    #[inline]
    pub(crate) fn read8<B: Bus>(&mut self, bus: &mut B, addr: u16) -> u8 {
        self.cycles += 3;
        bus.read(addr)
    }

    #[inline]
    pub(crate) fn write8<B: Bus>(&mut self, bus: &mut B, addr: u16, v: u8) {
        self.cycles += 3;
        bus.write(addr, v);
    }

    #[inline]
    pub(crate) fn read16<B: Bus>(&mut self, bus: &mut B, addr: u16) -> u16 {
        let lo = self.read8(bus, addr) as u16;
        let hi = self.read8(bus, addr.wrapping_add(1)) as u16;
        (hi << 8) | lo
    }

    #[inline]
    pub(crate) fn write16<B: Bus>(&mut self, bus: &mut B, addr: u16, v: u16) {
        self.write8(bus, addr, v as u8);
        self.write8(bus, addr.wrapping_add(1), (v >> 8) as u8);
    }

    /// I/O cycles are 4 T-states: 3 plus the automatic wait state the Z80 always
    /// inserts for `IN`/`OUT`.
    #[inline]
    pub(crate) fn io_in<B: Bus>(&mut self, bus: &mut B, port: u16) -> u8 {
        self.cycles += 4;
        bus.io_read(port)
    }

    #[inline]
    pub(crate) fn io_out<B: Bus>(&mut self, bus: &mut B, port: u16, v: u8) {
        self.cycles += 4;
        bus.io_write(port, v);
    }

    /// Internal (no bus activity) cycles.
    #[inline]
    pub(crate) fn internal(&mut self, n: u64) {
        self.cycles += n;
    }

    #[inline]
    pub(crate) fn push16<B: Bus>(&mut self, bus: &mut B, v: u16) {
        self.sp = self.sp.wrapping_sub(1);
        self.write8(bus, self.sp, (v >> 8) as u8);
        self.sp = self.sp.wrapping_sub(1);
        self.write8(bus, self.sp, v as u8);
    }

    #[inline]
    pub(crate) fn pop16<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let lo = self.read8(bus, self.sp) as u16;
        self.sp = self.sp.wrapping_add(1);
        let hi = self.read8(bus, self.sp) as u16;
        self.sp = self.sp.wrapping_add(1);
        (hi << 8) | lo
    }

    // ---- interrupts -------------------------------------------------------------

    /// True when a maskable interrupt would be accepted right now.
    #[inline]
    pub fn irq_accepted(&self) -> bool {
        self.iff1 && !self.ei_pending
    }

    /// Offer a maskable interrupt. Returns the T-states consumed, or 0 if the CPU
    /// refused it (interrupts disabled, or the previous instruction was `EI`).
    pub fn irq<B: Bus>(&mut self, bus: &mut B) -> u32 {
        if !self.irq_accepted() {
            return 0;
        }
        let start = self.cycles;
        self.halted = false;
        self.iff1 = false;
        self.iff2 = false;
        self.bump_r();
        self.q = 0;

        match self.im {
            // Mode 0 executes whatever instruction the device puts on the bus. In
            // practice that is always a single-byte RST, which is the only form
            // hardware of this era used and the only one we support; anything else
            // falls back to RST 38h, matching a floating bus.
            0 => {
                let op = bus.irq_vector();
                // The `RST` fetched off the bus takes 11, and the acknowledge adds two wait
                // states: 13 in all, the same as mode 1. Charging 6 here made it 12.
                self.cycles += 7;
                let target = if op & 0xC7 == 0xC7 {
                    (op & 0x38) as u16
                } else {
                    0x38
                };
                self.push16(bus, self.pc);
                self.pc = target;
                self.wz = target;
            }
            1 => {
                self.cycles += 7;
                self.push16(bus, self.pc);
                self.pc = 0x0038;
                self.wz = 0x0038;
            }
            _ => {
                let vec = bus.irq_vector();
                self.cycles += 7;
                self.push16(bus, self.pc);
                let addr = ((self.i as u16) << 8) | vec as u16;
                let target = self.read16(bus, addr);
                self.pc = target;
                self.wz = target;
            }
        }
        (self.cycles - start) as u32
    }

    /// Assert the non-maskable interrupt. On a Model I this is the RESET button.
    ///
    /// Unlike `INT`, this cannot be refused; `IFF1` is cleared but preserved in
    /// `IFF2` so that `RETN` can restore it.
    pub fn nmi<B: Bus>(&mut self, bus: &mut B) -> u32 {
        let start = self.cycles;
        self.halted = false;
        self.iff2 = self.iff1;
        self.iff1 = false;
        self.ei_pending = false;
        self.bump_r();
        self.q = 0;
        self.cycles += 5;
        self.push16(bus, self.pc);
        self.pc = 0x0066;
        self.wz = 0x0066;
        (self.cycles - start) as u32
    }

    /// Execute exactly one instruction, including any `DD`/`FD`/`ED`/`CB` prefixes,
    /// and return its cost in T-states.
    ///
    /// While halted this executes an internal `NOP` (4 T-states) without advancing
    /// `PC`, exactly as the real chip does between `HALT` and the interrupt that
    /// releases it.
    pub fn step<B: Bus>(&mut self, bus: &mut B) -> u32 {
        let start = self.cycles;
        if self.halted {
            // A halted CPU still runs M1 cycles — it just executes internal NOPs.
            self.q = 0;
            self.bump_r();
            self.cycles += 4;
            return (self.cycles - start) as u32;
        }
        // `EI` sets this; clearing it here means the deferral lasts exactly one
        // instruction, so `EI / RET` executes the `RET` before any interrupt lands.
        self.ei_pending = false;
        exec::execute(self, bus);
        (self.cycles - start) as u32
    }
}

/// Parity of each byte value, pre-shifted into the P/V flag position.
pub(crate) static PARITY: [u8; 256] = {
    let mut t = [0u8; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut bits = 0u8;
        let mut v = i as u8;
        while v != 0 {
            bits ^= v & 1;
            v >>= 1;
        }
        t[i] = if bits == 0 { PF } else { 0 };
        i += 1;
    }
    t
};

#[cfg(test)]
mod tests {
    use super::*;

    /// The shadow pairs read as the main ones do, high byte first. The core's readout built them
    /// by hand from the eight shadow registers.
    #[test]
    fn the_shadow_pairs_read_high_byte_first() {
        let mut c = Cpu::new();
        (c.a2, c.f2, c.b2, c.c2, c.d2, c.e2, c.h2, c.l2) = (1, 2, 3, 4, 5, 6, 7, 8);
        assert_eq!(
            (c.af2(), c.bc2(), c.de2(), c.hl2()),
            (0x0102, 0x0304, 0x0506, 0x0708)
        );
    }

    /// 256 bytes, mirrored across the address space: room for a stack and nothing else.
    struct Small([u8; 256]);

    impl Bus for Small {
        fn read(&mut self, addr: u16) -> u8 {
            self.0[usize::from(addr & 0xFF)]
        }
        fn write(&mut self, addr: u16, val: u8) {
            self.0[usize::from(addr & 0xFF)] = val;
        }
        fn io_read(&mut self, _port: u16) -> u8 {
            0xFF
        }
        fn io_write(&mut self, _port: u16, _val: u8) {}
    }

    /// An interrupt takes 13 T-states in mode 0, as in mode 1. Zilog's mode 0 acknowledge
    /// adds two wait states to the `RST` it fetches off the bus, which on the Model I is the
    /// floating `FF`, `RST 38h`. Mode 0 charged 12.
    #[test]
    fn an_interrupt_in_mode_0_takes_as_long_as_one_in_mode_1() {
        let took = |im| {
            let mut cpu = Cpu::new();
            cpu.im = im;
            cpu.iff1 = true;
            cpu.sp = 0x0080;
            cpu.pc = 0x1234;
            let t = cpu.irq(&mut Small([0; 256]));
            assert_eq!(cpu.pc, 0x0038, "mode {im}");
            t
        };
        assert_eq!(took(1), 13);
        assert_eq!(took(0), 13);
    }
}
