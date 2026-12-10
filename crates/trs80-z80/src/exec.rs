//! Instruction decode and execution.
//!
//! Decoding follows the standard `x/y/z/p/q` bit-field decomposition of the opcode
//! byte (`op = 0bxxyyyzzz`, `p = y >> 1`, `q = y & 1`), which covers the whole
//! instruction set — documented and undocumented alike — without a 256-entry jump
//! table to keep in sync.

use crate::{Bus, Cpu, Index, CF, HF, NF, PARITY, PF, SF, XF, XYF, YF, ZF};

// ---------------------------------------------------------------------------
// Register file access
// ---------------------------------------------------------------------------

/// Read `r[n]` for `n != 6`.
///
/// Under a `DD`/`FD` prefix, `H` and `L` become `IXH`/`IXL` (or `IYH`/`IYL`) — but
/// only for instructions that do *not* also reference `(IX+d)`. Callers that are in
/// the latter case pass [`Index::Hl`] to get the real `H`/`L`.
#[inline]
fn get_reg(cpu: &Cpu, n: usize, idx: Index) -> u8 {
    match n {
        0 => cpu.b,
        1 => cpu.c,
        2 => cpu.d,
        3 => cpu.e,
        4 => match idx {
            Index::Hl => cpu.h,
            Index::Ix => (cpu.ix >> 8) as u8,
            Index::Iy => (cpu.iy >> 8) as u8,
        },
        5 => match idx {
            Index::Hl => cpu.l,
            Index::Ix => cpu.ix as u8,
            Index::Iy => cpu.iy as u8,
        },
        7 => cpu.a,
        _ => unreachable!("r[6] is (HL) and must be handled by the caller"),
    }
}

#[inline]
fn set_reg(cpu: &mut Cpu, n: usize, idx: Index, v: u8) {
    match n {
        0 => cpu.b = v,
        1 => cpu.c = v,
        2 => cpu.d = v,
        3 => cpu.e = v,
        4 => match idx {
            Index::Hl => cpu.h = v,
            Index::Ix => cpu.ix = (cpu.ix & 0x00FF) | ((v as u16) << 8),
            Index::Iy => cpu.iy = (cpu.iy & 0x00FF) | ((v as u16) << 8),
        },
        5 => match idx {
            Index::Hl => cpu.l = v,
            Index::Ix => cpu.ix = (cpu.ix & 0xFF00) | v as u16,
            Index::Iy => cpu.iy = (cpu.iy & 0xFF00) | v as u16,
        },
        7 => cpu.a = v,
        _ => unreachable!("r[6] is (HL) and must be handled by the caller"),
    }
}

/// `rp[p]` = BC, DE, HL/IX/IY, SP.
#[inline]
fn get_rp(cpu: &Cpu, p: usize, idx: Index) -> u16 {
    match p {
        0 => cpu.bc(),
        1 => cpu.de(),
        2 => cpu.index_reg(idx),
        _ => cpu.sp,
    }
}

#[inline]
fn set_rp(cpu: &mut Cpu, p: usize, idx: Index, v: u16) {
    match p {
        0 => cpu.set_bc(v),
        1 => cpu.set_de(v),
        2 => cpu.set_index_reg(idx, v),
        _ => cpu.sp = v,
    }
}

/// `rp2[p]` = BC, DE, HL/IX/IY, AF. Used by `PUSH` and `POP`.
#[inline]
fn get_rp2(cpu: &Cpu, p: usize, idx: Index) -> u16 {
    if p == 3 {
        cpu.af()
    } else {
        get_rp(cpu, p, idx)
    }
}

#[inline]
fn set_rp2(cpu: &mut Cpu, p: usize, idx: Index, v: u16) {
    if p == 3 {
        cpu.set_af(v);
    } else {
        set_rp(cpu, p, idx, v);
    }
}

/// `cc[y]` — the eight branch conditions.
#[inline]
fn cond(cpu: &Cpu, y: usize) -> bool {
    match y {
        0 => !cpu.flag(ZF),
        1 => cpu.flag(ZF),
        2 => !cpu.flag(CF),
        3 => cpu.flag(CF),
        4 => !cpu.flag(PF),
        5 => cpu.flag(PF),
        6 => !cpu.flag(SF),
        _ => cpu.flag(SF),
    }
}

/// Effective address of `r[6]`: plain `HL`, or `IX+d`/`IY+d` with the displacement
/// byte fetched here.
///
/// `extra` is the internal-cycle cost of the address computation, which is 5 for
/// nearly every indexed instruction but 2 for `LD (IX+d),n` — the one form where the
/// operand fetch overlaps the address arithmetic.
#[inline]
fn ea<B: Bus>(cpu: &mut Cpu, bus: &mut B, idx: Index, extra: u64) -> u16 {
    match idx {
        Index::Hl => cpu.hl(),
        _ => {
            let d = cpu.imm8(bus) as i8 as i16 as u16;
            cpu.internal(extra);
            let addr = cpu.index_reg(idx).wrapping_add(d);
            cpu.wz = addr;
            addr
        }
    }
}

// ---------------------------------------------------------------------------
// 8-bit arithmetic and logic
// ---------------------------------------------------------------------------

fn add8(cpu: &mut Cpu, v: u8, carry: bool) {
    let a = cpu.a;
    let c = carry as u16;
    let wide = a as u16 + v as u16 + c;
    let res = wide as u8;
    let mut f = res & (SF | XYF);
    if res == 0 {
        f |= ZF;
    }
    if (a ^ v ^ res) & 0x10 != 0 {
        f |= HF;
    }
    if (a ^ v) & 0x80 == 0 && (a ^ res) & 0x80 != 0 {
        f |= PF;
    }
    if wide > 0xFF {
        f |= CF;
    }
    cpu.a = res;
    cpu.set_f(f);
}

/// Shared core of `SUB`, `SBC` and `CP`. Returns the result without storing it,
/// because `CP` discards it and takes its X/Y flags from the operand instead.
fn sub_core(cpu: &mut Cpu, v: u8, carry: bool) -> u8 {
    let a = cpu.a;
    let c = carry as i16;
    let wide = a as i16 - v as i16 - c;
    let res = wide as u8;
    let mut f = NF | (res & SF);
    if res == 0 {
        f |= ZF;
    }
    if (a ^ v ^ res) & 0x10 != 0 {
        f |= HF;
    }
    if (a ^ v) & 0x80 != 0 && (a ^ res) & 0x80 != 0 {
        f |= PF;
    }
    if wide < 0 {
        f |= CF;
    }
    cpu.set_f(f);
    res
}

fn sub8(cpu: &mut Cpu, v: u8, carry: bool) {
    let res = sub_core(cpu, v, carry);
    cpu.set_f(cpu.f | (res & XYF));
    cpu.a = res;
}

fn cp8(cpu: &mut Cpu, v: u8) {
    sub_core(cpu, v, false);
    // `CP` is the one arithmetic op whose undocumented flags come from the operand
    // rather than the result — the result never reaches a register, so the bus holds
    // the operand at the point the flags latch.
    cpu.set_f(cpu.f | (v & XYF));
}

fn and8(cpu: &mut Cpu, v: u8) {
    cpu.a &= v;
    let mut f = HF | (cpu.a & (SF | XYF)) | PARITY[cpu.a as usize];
    if cpu.a == 0 {
        f |= ZF;
    }
    cpu.set_f(f);
}

fn xor8(cpu: &mut Cpu, v: u8) {
    cpu.a ^= v;
    let mut f = (cpu.a & (SF | XYF)) | PARITY[cpu.a as usize];
    if cpu.a == 0 {
        f |= ZF;
    }
    cpu.set_f(f);
}

fn or8(cpu: &mut Cpu, v: u8) {
    cpu.a |= v;
    let mut f = (cpu.a & (SF | XYF)) | PARITY[cpu.a as usize];
    if cpu.a == 0 {
        f |= ZF;
    }
    cpu.set_f(f);
}

fn alu(cpu: &mut Cpu, op: usize, v: u8) {
    match op {
        0 => add8(cpu, v, false),
        1 => add8(cpu, v, cpu.flag(CF)),
        2 => sub8(cpu, v, false),
        3 => sub8(cpu, v, cpu.flag(CF)),
        4 => and8(cpu, v),
        5 => xor8(cpu, v),
        6 => or8(cpu, v),
        _ => cp8(cpu, v),
    }
}

fn inc8(cpu: &mut Cpu, v: u8) -> u8 {
    let res = v.wrapping_add(1);
    let mut f = (cpu.f & CF) | (res & (SF | XYF));
    if res == 0 {
        f |= ZF;
    }
    if res & 0x0F == 0 {
        f |= HF;
    }
    if res == 0x80 {
        f |= PF;
    }
    cpu.set_f(f);
    res
}

fn dec8(cpu: &mut Cpu, v: u8) -> u8 {
    let res = v.wrapping_sub(1);
    let mut f = (cpu.f & CF) | NF | (res & (SF | XYF));
    if res == 0 {
        f |= ZF;
    }
    if res & 0x0F == 0x0F {
        f |= HF;
    }
    if res == 0x7F {
        f |= PF;
    }
    cpu.set_f(f);
    res
}

// ---------------------------------------------------------------------------
// 16-bit arithmetic
// ---------------------------------------------------------------------------

fn add16(cpu: &mut Cpu, a: u16, b: u16) -> u16 {
    cpu.wz = a.wrapping_add(1);
    let wide = a as u32 + b as u32;
    let res = wide as u16;
    let mut f = (cpu.f & (SF | ZF | PF)) | ((res >> 8) as u8 & XYF);
    if (a ^ b ^ res) & 0x1000 != 0 {
        f |= HF;
    }
    if wide > 0xFFFF {
        f |= CF;
    }
    cpu.set_f(f);
    cpu.internal(7);
    res
}

fn adc16(cpu: &mut Cpu, a: u16, b: u16) -> u16 {
    cpu.wz = a.wrapping_add(1);
    let c = cpu.flag(CF) as u32;
    let wide = a as u32 + b as u32 + c;
    let res = wide as u16;
    let mut f = ((res >> 8) as u8) & (SF | XYF);
    if res == 0 {
        f |= ZF;
    }
    if (a ^ b ^ res) & 0x1000 != 0 {
        f |= HF;
    }
    if (a ^ b) & 0x8000 == 0 && (a ^ res) & 0x8000 != 0 {
        f |= PF;
    }
    if wide > 0xFFFF {
        f |= CF;
    }
    cpu.set_f(f);
    cpu.internal(7);
    res
}

fn sbc16(cpu: &mut Cpu, a: u16, b: u16) -> u16 {
    cpu.wz = a.wrapping_add(1);
    let c = cpu.flag(CF) as i32;
    let wide = a as i32 - b as i32 - c;
    let res = wide as u16;
    let mut f = NF | (((res >> 8) as u8) & (SF | XYF));
    if res == 0 {
        f |= ZF;
    }
    if (a ^ b ^ res) & 0x1000 != 0 {
        f |= HF;
    }
    if (a ^ b) & 0x8000 != 0 && (a ^ res) & 0x8000 != 0 {
        f |= PF;
    }
    if wide < 0 {
        f |= CF;
    }
    cpu.set_f(f);
    cpu.internal(7);
    res
}

// ---------------------------------------------------------------------------
// Rotates and shifts
// ---------------------------------------------------------------------------

/// The accumulator rotate group (`RLCA`/`RRCA`/`RLA`/`RRA`). Unlike their `CB`
/// counterparts these leave S, Z and P/V alone.
fn rot_a(cpu: &mut Cpu, op: usize) {
    let a = cpu.a;
    let old_c = cpu.flag(CF) as u8;
    let (res, carry) = match op {
        0 => (a.rotate_left(1), a >> 7),       // RLCA
        1 => (a.rotate_right(1), a & 1),       // RRCA
        2 => ((a << 1) | old_c, a >> 7),       // RLA
        _ => ((a >> 1) | (old_c << 7), a & 1), // RRA
    };
    cpu.a = res;
    let f = (cpu.f & (SF | ZF | PF)) | (res & XYF) | carry;
    cpu.set_f(f);
}

/// The `CB` rotate/shift group, including the undocumented `SLL` (op 6), which
/// shifts left and feeds a 1 into bit 0.
fn rot_cb(cpu: &mut Cpu, op: usize, v: u8) -> u8 {
    let old_c = cpu.flag(CF) as u8;
    let (res, carry) = match op {
        0 => (v.rotate_left(1), v >> 7),       // RLC
        1 => (v.rotate_right(1), v & 1),       // RRC
        2 => ((v << 1) | old_c, v >> 7),       // RL
        3 => ((v >> 1) | (old_c << 7), v & 1), // RR
        4 => (v << 1, v >> 7),                 // SLA
        5 => ((v >> 1) | (v & 0x80), v & 1),   // SRA
        6 => ((v << 1) | 1, v >> 7),           // SLL
        _ => (v >> 1, v & 1),                  // SRL
    };
    let mut f = (res & (SF | XYF)) | PARITY[res as usize] | carry;
    if res == 0 {
        f |= ZF;
    }
    cpu.set_f(f);
    res
}

/// `BIT b,r`. `xy` supplies the undocumented flags: the operand for the register
/// forms, and the high byte of `WZ` for `(HL)` and `(IX+d)`.
fn bit(cpu: &mut Cpu, b: usize, v: u8, xy: u8) {
    let masked = v & (1 << b);
    let mut f = (cpu.f & CF) | HF | (masked & SF) | (xy & XYF);
    if masked == 0 {
        f |= ZF | PF;
    }
    cpu.set_f(f);
}

// ---------------------------------------------------------------------------
// Odds and ends
// ---------------------------------------------------------------------------

fn daa(cpu: &mut Cpu) {
    let a = cpu.a;
    let mut correction = 0u8;
    let mut carry = cpu.flag(CF);

    if cpu.flag(HF) || (a & 0x0F) > 9 {
        correction |= 0x06;
    }
    if carry || a > 0x99 {
        correction |= 0x60;
        carry = true;
    }

    let sub = cpu.flag(NF);
    let res = if sub {
        a.wrapping_sub(correction)
    } else {
        a.wrapping_add(correction)
    };

    let half = if sub {
        cpu.flag(HF) && (a & 0x0F) < 6
    } else {
        (a & 0x0F) > 9
    };

    let mut f = (cpu.f & NF) | (res & (SF | XYF)) | PARITY[res as usize];
    if res == 0 {
        f |= ZF;
    }
    if half {
        f |= HF;
    }
    if carry {
        f |= CF;
    }
    cpu.a = res;
    cpu.set_f(f);
}

/// `SCF`/`CCF` derive their undocumented flags from `A` OR'd with `F ^ Q`, where `Q`
/// is what the *previous* instruction wrote to `F` (0 if it wrote nothing). When the
/// previous instruction did set flags, `F ^ Q` is zero and the bits come from `A`
/// alone; otherwise they come from `A | F`.
#[inline]
fn scf_ccf_xy(cpu: &Cpu, prev_q: u8) -> u8 {
    (cpu.a | (cpu.f ^ prev_q)) & XYF
}

fn scf(cpu: &mut Cpu, prev_q: u8) {
    let f = (cpu.f & (SF | ZF | PF)) | CF | scf_ccf_xy(cpu, prev_q);
    cpu.set_f(f);
}

fn ccf(cpu: &mut Cpu, prev_q: u8) {
    let old_c = cpu.f & CF;
    let mut f = (cpu.f & (SF | ZF | PF)) | scf_ccf_xy(cpu, prev_q);
    if old_c != 0 {
        f |= HF; // H takes the value the carry had before the complement
    } else {
        f |= CF;
    }
    cpu.set_f(f);
}

fn cpl(cpu: &mut Cpu) {
    cpu.a = !cpu.a;
    let f = (cpu.f & (SF | ZF | PF | CF)) | HF | NF | (cpu.a & XYF);
    cpu.set_f(f);
}

fn neg(cpu: &mut Cpu) {
    let v = cpu.a;
    cpu.a = 0;
    sub8(cpu, v, false);
}

/// Flags shared by `IN r,(C)` and the `LD A,I` / `LD A,R` pair: sign, zero, the
/// undocumented bits and either parity or `IFF2`, with carry preserved.
fn in_flags(cpu: &mut Cpu, v: u8, pv: u8) {
    let mut f = (cpu.f & CF) | (v & (SF | XYF)) | pv;
    if v == 0 {
        f |= ZF;
    }
    cpu.set_f(f);
}

// ---------------------------------------------------------------------------
// Top-level dispatch
// ---------------------------------------------------------------------------

pub(crate) fn execute<B: Bus>(cpu: &mut Cpu, bus: &mut B) {
    let mut idx = Index::Hl;
    loop {
        // Capture Q before the fetch that clears it. On the first pass this is the
        // previous instruction's flags; after a prefix it is zero, which is exactly
        // what `DD SCF` observes on real silicon.
        let prev_q = cpu.q;
        let op = cpu.fetch_op(bus);
        match op {
            // A prefix chain is legal and each link costs a full M1 cycle; only the
            // last DD/FD before the opcode decides which index register is used.
            0xDD => idx = Index::Ix,
            0xFD => idx = Index::Iy,
            // ED cancels any pending index prefix rather than combining with it.
            0xED => return ed(cpu, bus),
            0xCB => return cb(cpu, bus, idx),
            _ => return unprefixed(cpu, bus, op, idx, prev_q),
        }
    }
}

fn unprefixed<B: Bus>(cpu: &mut Cpu, bus: &mut B, op: u8, idx: Index, prev_q: u8) {
    let x = (op >> 6) as usize;
    let y = ((op >> 3) & 7) as usize;
    let z = (op & 7) as usize;
    let p = y >> 1;
    let q = y & 1;

    match x {
        0 => match z {
            0 => match y {
                0 => {} // NOP
                1 => {
                    core::mem::swap(&mut cpu.a, &mut cpu.a2);
                    core::mem::swap(&mut cpu.f, &mut cpu.f2);
                }
                2 => {
                    // DJNZ: B is decremented during an extra internal cycle before
                    // the displacement is even fetched.
                    cpu.internal(1);
                    let d = cpu.imm8(bus) as i8 as i16 as u16;
                    cpu.b = cpu.b.wrapping_sub(1);
                    if cpu.b != 0 {
                        cpu.internal(5);
                        cpu.pc = cpu.pc.wrapping_add(d);
                        cpu.wz = cpu.pc;
                    }
                }
                3 => {
                    let d = cpu.imm8(bus) as i8 as i16 as u16;
                    cpu.internal(5);
                    cpu.pc = cpu.pc.wrapping_add(d);
                    cpu.wz = cpu.pc;
                }
                _ => {
                    let d = cpu.imm8(bus) as i8 as i16 as u16;
                    if cond(cpu, y - 4) {
                        cpu.internal(5);
                        cpu.pc = cpu.pc.wrapping_add(d);
                        cpu.wz = cpu.pc;
                    }
                }
            },
            1 => {
                if q == 0 {
                    let nn = cpu.imm16(bus);
                    set_rp(cpu, p, idx, nn);
                } else {
                    let a = cpu.index_reg(idx);
                    let b = get_rp(cpu, p, idx);
                    let r = add16(cpu, a, b);
                    cpu.set_index_reg(idx, r);
                }
            }
            2 => match (q, p) {
                (0, 0) => {
                    let addr = cpu.bc();
                    cpu.write8(bus, addr, cpu.a);
                    // Only the low byte of WZ tracks the address; the high byte is
                    // driven by whatever the accumulator happened to put on the bus.
                    cpu.wz = ((cpu.a as u16) << 8) | (addr.wrapping_add(1) & 0xFF);
                }
                (0, 1) => {
                    let addr = cpu.de();
                    cpu.write8(bus, addr, cpu.a);
                    cpu.wz = ((cpu.a as u16) << 8) | (addr.wrapping_add(1) & 0xFF);
                }
                (0, 2) => {
                    let nn = cpu.imm16(bus);
                    let v = cpu.index_reg(idx);
                    cpu.write16(bus, nn, v);
                    cpu.wz = nn.wrapping_add(1);
                }
                (0, _) => {
                    let nn = cpu.imm16(bus);
                    cpu.write8(bus, nn, cpu.a);
                    cpu.wz = ((cpu.a as u16) << 8) | (nn.wrapping_add(1) & 0xFF);
                }
                (_, 0) => {
                    let addr = cpu.bc();
                    cpu.a = cpu.read8(bus, addr);
                    cpu.wz = addr.wrapping_add(1);
                }
                (_, 1) => {
                    let addr = cpu.de();
                    cpu.a = cpu.read8(bus, addr);
                    cpu.wz = addr.wrapping_add(1);
                }
                (_, 2) => {
                    let nn = cpu.imm16(bus);
                    let v = cpu.read16(bus, nn);
                    cpu.set_index_reg(idx, v);
                    cpu.wz = nn.wrapping_add(1);
                }
                (_, _) => {
                    let nn = cpu.imm16(bus);
                    cpu.a = cpu.read8(bus, nn);
                    cpu.wz = nn.wrapping_add(1);
                }
            },
            3 => {
                let v = get_rp(cpu, p, idx);
                let r = if q == 0 {
                    v.wrapping_add(1)
                } else {
                    v.wrapping_sub(1)
                };
                set_rp(cpu, p, idx, r);
                cpu.internal(2);
            }
            4 | 5 => {
                let is_inc = z == 4;
                if y == 6 {
                    let addr = ea(cpu, bus, idx, 5);
                    let v = cpu.read8(bus, addr);
                    cpu.internal(1);
                    let r = if is_inc { inc8(cpu, v) } else { dec8(cpu, v) };
                    cpu.write8(bus, addr, r);
                } else {
                    let v = get_reg(cpu, y, idx);
                    let r = if is_inc { inc8(cpu, v) } else { dec8(cpu, v) };
                    set_reg(cpu, y, idx, r);
                }
            }
            6 => {
                if y == 6 {
                    // `LD (IX+d),n` is the one indexed form whose address arithmetic
                    // overlaps the operand fetch, so it costs 2 internal cycles here
                    // rather than the usual 5.
                    let addr = ea(cpu, bus, idx, 2);
                    let n = cpu.imm8(bus);
                    cpu.write8(bus, addr, n);
                } else {
                    let n = cpu.imm8(bus);
                    set_reg(cpu, y, idx, n);
                }
            }
            _ => match y {
                0..=3 => rot_a(cpu, y),
                4 => daa(cpu),
                5 => cpl(cpu),
                6 => scf(cpu, prev_q),
                _ => ccf(cpu, prev_q),
            },
        },

        1 => {
            if y == 6 && z == 6 {
                cpu.halted = true;
            } else if y == 6 {
                let addr = ea(cpu, bus, idx, 5);
                // The source register is the real H or L here, never IXH/IXL.
                let v = get_reg(cpu, z, Index::Hl);
                cpu.write8(bus, addr, v);
            } else if z == 6 {
                let addr = ea(cpu, bus, idx, 5);
                let v = cpu.read8(bus, addr);
                set_reg(cpu, y, Index::Hl, v);
            } else {
                let v = get_reg(cpu, z, idx);
                set_reg(cpu, y, idx, v);
            }
        }

        2 => {
            let v = if z == 6 {
                let addr = ea(cpu, bus, idx, 5);
                cpu.read8(bus, addr)
            } else {
                get_reg(cpu, z, idx)
            };
            alu(cpu, y, v);
        }

        _ => match z {
            0 => {
                cpu.internal(1);
                if cond(cpu, y) {
                    cpu.pc = cpu.pop16(bus);
                    cpu.wz = cpu.pc;
                }
            }
            1 => {
                if q == 0 {
                    let v = cpu.pop16(bus);
                    set_rp2(cpu, p, idx, v);
                } else {
                    match p {
                        0 => {
                            cpu.pc = cpu.pop16(bus);
                            cpu.wz = cpu.pc;
                        }
                        1 => {
                            core::mem::swap(&mut cpu.b, &mut cpu.b2);
                            core::mem::swap(&mut cpu.c, &mut cpu.c2);
                            core::mem::swap(&mut cpu.d, &mut cpu.d2);
                            core::mem::swap(&mut cpu.e, &mut cpu.e2);
                            core::mem::swap(&mut cpu.h, &mut cpu.h2);
                            core::mem::swap(&mut cpu.l, &mut cpu.l2);
                        }
                        2 => cpu.pc = cpu.index_reg(idx), // JP (HL) / JP (IX)
                        _ => {
                            cpu.sp = cpu.index_reg(idx);
                            cpu.internal(2);
                        }
                    }
                }
            }
            2 => {
                let nn = cpu.imm16(bus);
                cpu.wz = nn;
                if cond(cpu, y) {
                    cpu.pc = nn;
                }
            }
            3 => match y {
                0 => {
                    let nn = cpu.imm16(bus);
                    cpu.pc = nn;
                    cpu.wz = nn;
                }
                1 => unreachable!("CB is consumed as a prefix before dispatch"),
                2 => {
                    let n = cpu.imm8(bus);
                    let port = ((cpu.a as u16) << 8) | n as u16;
                    cpu.io_out(bus, port, cpu.a);
                    cpu.wz = ((cpu.a as u16) << 8) | (n.wrapping_add(1) as u16);
                }
                3 => {
                    let n = cpu.imm8(bus);
                    let port = ((cpu.a as u16) << 8) | n as u16;
                    cpu.a = cpu.io_in(bus, port);
                    cpu.wz = port.wrapping_add(1);
                }
                4 => {
                    // EX (SP),HL / (SP),IX / (SP),IY
                    let v = cpu.read16(bus, cpu.sp);
                    cpu.internal(1);
                    let old = cpu.index_reg(idx);
                    cpu.write16(bus, cpu.sp, old);
                    cpu.internal(2);
                    cpu.set_index_reg(idx, v);
                    cpu.wz = v;
                }
                5 => {
                    // EX DE,HL always uses the real HL, prefix or not.
                    core::mem::swap(&mut cpu.d, &mut cpu.h);
                    core::mem::swap(&mut cpu.e, &mut cpu.l);
                }
                6 => {
                    cpu.iff1 = false;
                    cpu.iff2 = false;
                }
                _ => {
                    cpu.iff1 = true;
                    cpu.iff2 = true;
                    cpu.ei_pending = true;
                }
            },
            4 => {
                let nn = cpu.imm16(bus);
                cpu.wz = nn;
                if cond(cpu, y) {
                    cpu.internal(1);
                    cpu.push16(bus, cpu.pc);
                    cpu.pc = nn;
                }
            }
            5 => {
                if q == 0 {
                    cpu.internal(1);
                    let v = get_rp2(cpu, p, idx);
                    cpu.push16(bus, v);
                } else {
                    debug_assert_eq!(p, 0, "DD/ED/FD are consumed as prefixes");
                    let nn = cpu.imm16(bus);
                    cpu.internal(1);
                    cpu.push16(bus, cpu.pc);
                    cpu.pc = nn;
                    cpu.wz = nn;
                }
            }
            6 => {
                let n = cpu.imm8(bus);
                alu(cpu, y, n);
            }
            _ => {
                cpu.internal(1);
                cpu.push16(bus, cpu.pc);
                cpu.pc = (y as u16) * 8;
                cpu.wz = cpu.pc;
            }
        },
    }
}

// ---------------------------------------------------------------------------
// CB-prefixed: rotates, shifts, BIT/RES/SET
// ---------------------------------------------------------------------------

fn cb<B: Bus>(cpu: &mut Cpu, bus: &mut B, idx: Index) {
    // Plain CB: the second byte is a real M1 fetch. Indexed CB: the displacement
    // comes *before* the opcode, and the opcode byte is an ordinary 3-cycle read
    // that does not bump the refresh counter.
    let (op, addr) = if idx == Index::Hl {
        (cpu.fetch_op(bus), cpu.hl())
    } else {
        let d = cpu.imm8(bus) as i8 as i16 as u16;
        let op = cpu.imm8(bus);
        cpu.internal(2);
        let addr = cpu.index_reg(idx).wrapping_add(d);
        cpu.wz = addr;
        (op, addr)
    };

    let x = (op >> 6) as usize;
    let y = ((op >> 3) & 7) as usize;
    let z = (op & 7) as usize;
    let indexed = idx != Index::Hl;
    let memory = indexed || z == 6;

    if x == 1 {
        // BIT never writes back, and takes its undocumented flags from WZ's high
        // byte whenever the operand came from memory.
        let (v, xy) = if memory {
            let v = cpu.read8(bus, addr);
            cpu.internal(1);
            (v, (cpu.wz >> 8) as u8)
        } else {
            let v = get_reg(cpu, z, Index::Hl);
            (v, v)
        };
        bit(cpu, y, v, xy);
        return;
    }

    let v = if memory {
        let v = cpu.read8(bus, addr);
        cpu.internal(1);
        v
    } else {
        get_reg(cpu, z, Index::Hl)
    };

    let res = match x {
        0 => rot_cb(cpu, y, v),
        2 => v & !(1 << y), // RES
        _ => v | (1 << y),  // SET
    };

    if memory {
        cpu.write8(bus, addr, res);
        // The undocumented side effect of the DD CB / FD CB forms: the result is
        // also copied into the register named by z (z == 6 selects (HL), i.e. no
        // register, which is the only documented encoding).
        if indexed && z != 6 {
            set_reg(cpu, z, Index::Hl, res);
        }
    } else {
        set_reg(cpu, z, Index::Hl, res);
    }
}

// ---------------------------------------------------------------------------
// ED-prefixed
// ---------------------------------------------------------------------------

fn ed<B: Bus>(cpu: &mut Cpu, bus: &mut B) {
    let op = cpu.fetch_op(bus);
    let x = (op >> 6) as usize;
    let y = ((op >> 3) & 7) as usize;
    let z = (op & 7) as usize;
    let p = y >> 1;
    let q = y & 1;

    match x {
        1 => match z {
            0 => {
                let port = cpu.bc();
                let v = cpu.io_in(bus, port);
                cpu.wz = port.wrapping_add(1);
                in_flags(cpu, v, PARITY[v as usize]);
                // ED 70 is `IN (C)`: the flags are set but the value is discarded.
                if y != 6 {
                    set_reg(cpu, y, Index::Hl, v);
                }
            }
            1 => {
                let port = cpu.bc();
                // ED 71 is `OUT (C),0` — on NMOS parts, which is what a Model I has,
                // the bus really does carry 0x00 (CMOS parts drive 0xFF).
                let v = if y == 6 {
                    0
                } else {
                    get_reg(cpu, y, Index::Hl)
                };
                cpu.io_out(bus, port, v);
                cpu.wz = port.wrapping_add(1);
            }
            2 => {
                let a = cpu.hl();
                let b = get_rp(cpu, p, Index::Hl);
                let r = if q == 0 {
                    sbc16(cpu, a, b)
                } else {
                    adc16(cpu, a, b)
                };
                cpu.set_hl(r);
            }
            3 => {
                let nn = cpu.imm16(bus);
                if q == 0 {
                    let v = get_rp(cpu, p, Index::Hl);
                    cpu.write16(bus, nn, v);
                } else {
                    let v = cpu.read16(bus, nn);
                    set_rp(cpu, p, Index::Hl, v);
                }
                cpu.wz = nn.wrapping_add(1);
            }
            4 => neg(cpu),
            5 => {
                // ED 4D is RETI, every other encoding in this column is RETN. Both
                // restore IFF1 from IFF2; a bare Z80 with no daisy chain cannot tell
                // them apart.
                cpu.pc = cpu.pop16(bus);
                cpu.wz = cpu.pc;
                cpu.iff1 = cpu.iff2;
            }
            6 => cpu.im = [0u8, 0, 1, 2, 0, 0, 1, 2][y],
            _ => match y {
                0 => {
                    cpu.internal(1);
                    cpu.i = cpu.a;
                }
                1 => {
                    cpu.internal(1);
                    cpu.r = cpu.a;
                }
                2 => {
                    cpu.internal(1);
                    cpu.a = cpu.i;
                    let pv = if cpu.iff2 { PF } else { 0 };
                    in_flags(cpu, cpu.a, pv);
                }
                3 => {
                    cpu.internal(1);
                    cpu.a = cpu.r;
                    let pv = if cpu.iff2 { PF } else { 0 };
                    in_flags(cpu, cpu.a, pv);
                }
                4 | 5 => {
                    // RRD (4) / RLD (5)
                    let addr = cpu.hl();
                    let v = cpu.read8(bus, addr);
                    cpu.internal(4);
                    let (new_mem, new_a) = if y == 4 {
                        ((v >> 4) | (cpu.a << 4), (cpu.a & 0xF0) | (v & 0x0F))
                    } else {
                        ((v << 4) | (cpu.a & 0x0F), (cpu.a & 0xF0) | (v >> 4))
                    };
                    cpu.write8(bus, addr, new_mem);
                    cpu.a = new_a;
                    cpu.wz = addr.wrapping_add(1);
                    let mut f = (cpu.f & CF) | (cpu.a & (SF | XYF)) | PARITY[cpu.a as usize];
                    if cpu.a == 0 {
                        f |= ZF;
                    }
                    cpu.set_f(f);
                }
                _ => {} // ED 77 / ED 7F: documented as NOP
            },
        },
        2 if y >= 4 && z <= 3 => block(cpu, bus, y, z),
        // Everything else in the ED page is an undefined two-byte NOP.
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Block transfer, search and I/O
// ---------------------------------------------------------------------------

/// Wind `PC` back so the instruction re-executes, and apply the flag corrections a
/// repeating block instruction picks up on the way round.
///
/// The undocumented flags stop reflecting the data and instead expose bits 3 and 5
/// of the high byte of `PC` — the CPU is re-fetching, and that is what sits on the
/// internal bus when the flags latch.
fn repeat_back(cpu: &mut Cpu) {
    cpu.internal(5);
    cpu.pc = cpu.pc.wrapping_sub(2);
    cpu.wz = cpu.pc.wrapping_add(1);
    let pch = (cpu.pc >> 8) as u8;
    let f = (cpu.f & !XYF) | (pch & XYF);
    cpu.set_f(f);
}

/// The extra correction the four repeating *I/O* block instructions apply on top of
/// [`repeat_back`]. `LDxR` and `CPxR` do not do this — only `INxR` and `OTxR`, whose
/// H and P/V flags are recomputed from the decremented `B` and the direction the
/// carry went.
fn repeat_io_fix(cpu: &mut Cpu, b: u8, value: u8) {
    let mut parity = cpu.flag(PF);
    let half;
    if cpu.flag(CF) {
        if value & 0x80 != 0 {
            parity ^= PARITY[((b.wrapping_sub(1)) & 7) as usize] == 0;
            half = b & 0x0F == 0;
        } else {
            parity ^= PARITY[((b.wrapping_add(1)) & 7) as usize] == 0;
            half = b & 0x0F == 0x0F;
        }
    } else {
        parity ^= PARITY[(b & 7) as usize] == 0;
        half = false;
    }
    let mut f = cpu.f & !(PF | HF);
    if parity {
        f |= PF;
    }
    if half {
        f |= HF;
    }
    cpu.set_f(f);
}

fn block<B: Bus>(cpu: &mut Cpu, bus: &mut B, y: usize, z: usize) {
    let inc = y & 1 == 0; // y = 4,6 increment; y = 5,7 decrement
    let repeat = y >= 6;
    let delta = if inc { 1u16 } else { 0xFFFFu16 };

    match z {
        0 => {
            // LDI / LDD / LDIR / LDDR
            let hl = cpu.hl();
            let de = cpu.de();
            let v = cpu.read8(bus, hl);
            cpu.write8(bus, de, v);
            cpu.internal(2);
            cpu.set_hl(hl.wrapping_add(delta));
            cpu.set_de(de.wrapping_add(delta));
            let bc = cpu.bc().wrapping_sub(1);
            cpu.set_bc(bc);

            // The undocumented flags come from A plus the byte just transferred, and
            // from bit 1 rather than bit 5.
            let n = cpu.a.wrapping_add(v);
            let mut f = cpu.f & (SF | ZF | CF);
            if n & 0x02 != 0 {
                f |= YF;
            }
            if n & 0x08 != 0 {
                f |= XF;
            }
            if bc != 0 {
                f |= PF;
            }
            cpu.set_f(f);

            if repeat && bc != 0 {
                repeat_back(cpu);
            }
        }
        1 => {
            // CPI / CPD / CPIR / CPDR
            let hl = cpu.hl();
            let v = cpu.read8(bus, hl);
            cpu.internal(5);
            cpu.set_hl(hl.wrapping_add(delta));
            let bc = cpu.bc().wrapping_sub(1);
            cpu.set_bc(bc);

            let res = cpu.a.wrapping_sub(v);
            let half = (cpu.a & 0x0F) < (v & 0x0F);
            let mut f = (cpu.f & CF) | NF | (res & SF);
            if res == 0 {
                f |= ZF;
            }
            if half {
                f |= HF;
            }
            let n = res.wrapping_sub(half as u8);
            if n & 0x02 != 0 {
                f |= YF;
            }
            if n & 0x08 != 0 {
                f |= XF;
            }
            if bc != 0 {
                f |= PF;
            }
            cpu.set_f(f);

            if repeat && bc != 0 && res != 0 {
                repeat_back(cpu);
            } else {
                cpu.wz = cpu.wz.wrapping_add(delta);
            }
        }
        2 => {
            // INI / IND / INIR / INDR
            cpu.internal(1);
            let port = cpu.bc();
            let v = cpu.io_in(bus, port);
            cpu.wz = port.wrapping_add(delta);
            let hl = cpu.hl();
            cpu.write8(bus, hl, v);
            cpu.set_hl(hl.wrapping_add(delta));
            let b = cpu.b.wrapping_sub(1);
            cpu.b = b;

            let k = v as u16 + (cpu.c.wrapping_add(delta as u8) as u16);
            block_io_flags(cpu, b, v, k);

            if repeat && b != 0 {
                repeat_back(cpu);
                repeat_io_fix(cpu, b, v);
            }
        }
        _ => {
            // OUTI / OUTD / OTIR / OTDR
            cpu.internal(1);
            let hl = cpu.hl();
            let v = cpu.read8(bus, hl);
            let b = cpu.b.wrapping_sub(1);
            cpu.b = b;
            // B is decremented before the port address is placed on the bus, so the
            // output really does go to the *new* B.
            let port = cpu.bc();
            cpu.io_out(bus, port, v);
            cpu.set_hl(hl.wrapping_add(delta));
            cpu.wz = port.wrapping_add(delta);

            let k = v as u16 + cpu.l as u16;
            block_io_flags(cpu, b, v, k);

            if repeat && b != 0 {
                repeat_back(cpu);
                repeat_io_fix(cpu, b, v);
            }
        }
    }
}

/// The shared flag rule for the four block-I/O instructions. `k` is the
/// instruction-specific sum that feeds H, C and the parity term.
fn block_io_flags(cpu: &mut Cpu, b: u8, value: u8, k: u16) {
    let mut f = (b & (SF | XYF)) | ((value >> 6) & NF);
    if b == 0 {
        f |= ZF;
    }
    if k > 0xFF {
        f |= HF | CF;
    }
    f |= PARITY[((k & 7) as u8 ^ b) as usize];
    cpu.set_f(f);
}
