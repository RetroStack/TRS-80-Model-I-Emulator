//! Z80 disassembler covering the full instruction set, undocumented opcodes
//! included.
//!
//! Hex is rendered in the trailing-`h` style the TRS-80 documentation and assemblers
//! use (`3C00h`, `0A5h`), so output can be pasted more or less straight into an
//! assembler.

use alloc::format;
use alloc::string::{String, ToString};

/// One decoded instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Insn {
    /// Length in bytes: 1 to 4, and up to three more for redundant prefixes in front, which
    /// decode as part of the instruction they precede, as the CPU runs them.
    pub len: u8,
    /// Rendered assembly text, e.g. `"LD   A,(3C00h)"`.
    pub text: String,
    /// Absolute target of a jump, branch, call or `RST`, when it is statically known.
    pub target: Option<u16>,
    /// True for `RET`, `RETI`, `RETN`, `JP nn`, `JP (HL)` (and `(IX)`, `(IY)`), `JR e` and
    /// `HALT` — the points where straight-line disassembly should stop rather than run into
    /// data.
    pub ends_block: bool,
}

const R: [&str; 8] = ["B", "C", "D", "E", "H", "L", "(HL)", "A"];
const RP: [&str; 4] = ["BC", "DE", "HL", "SP"];
const RP2: [&str; 4] = ["BC", "DE", "HL", "AF"];
const CC: [&str; 8] = ["NZ", "Z", "NC", "C", "PO", "PE", "P", "M"];
const ALU: [&str; 8] = ["ADD", "ADC", "SUB", "SBC", "AND", "XOR", "OR", "CP"];
const ROT: [&str; 8] = ["RLC", "RRC", "RL", "RR", "SLA", "SRA", "SLL", "SRL"];

/// Format a byte as assembler hex, with the leading zero assemblers need when the
/// value would otherwise start with a letter.
fn h8(v: u8) -> String {
    if v >= 0xA0 {
        format!("0{v:02X}h")
    } else {
        format!("{v:02X}h")
    }
}

fn h16(v: u16) -> String {
    if v >= 0xA000 {
        format!("0{v:04X}h")
    } else {
        format!("{v:04X}h")
    }
}

/// Pad a mnemonic to a fixed column so operands line up in a listing.
fn op(m: &str, args: &str) -> String {
    if args.is_empty() {
        m.to_string()
    } else {
        format!("{m:<4} {args}")
    }
}

/// A byte-at-a-time cursor over the instruction being decoded, tracking how many
/// bytes it has consumed so the caller learns the instruction length.
struct Cursor<F: FnMut(u16) -> u8> {
    pc: u16,
    n: u16,
    read: F,
}

impl<F: FnMut(u16) -> u8> Cursor<F> {
    fn next(&mut self) -> u8 {
        let v = (self.read)(self.pc.wrapping_add(self.n));
        self.n += 1;
        v
    }

    fn next16(&mut self) -> u16 {
        let lo = self.next() as u16;
        lo | ((self.next() as u16) << 8)
    }

    /// Address of the byte after the instruction so far — the base for relative
    /// branch targets.
    fn here(&self) -> u16 {
        self.pc.wrapping_add(self.n)
    }
}

/// Render `(HL)`, or `(IX+d)`/`(IY+d)` while consuming the displacement byte.
fn mem_operand<F: FnMut(u16) -> u8>(c: &mut Cursor<F>, indexed: bool, idx: &str) -> String {
    if !indexed {
        return "(HL)".to_string();
    }
    let d = c.next() as i8;
    if d < 0 {
        format!("({idx}-{})", h8(d.unsigned_abs()))
    } else {
        format!("({idx}+{})", h8(d as u8))
    }
}

/// Disassemble the instruction at `pc`.
///
/// `read` is called for each byte and must be side-effect free — a debugger view
/// disassembles memory it is not executing, and reading through the machine's normal
/// bus would trip access breakpoints and clock peripherals.
pub fn disassemble<F: FnMut(u16) -> u8>(pc: u16, read: F) -> Insn {
    let c = &mut Cursor { pc, n: 0, read };

    let mut idx = "HL";
    let mut ixh = "H";
    let mut ixl = "L";
    let mut indexed = false;

    // A chain of prefixes decodes as one instruction, as the CPU runs it, but at most four
    // prefixes of one: a longer run lists its first prefix alone, as the byte it is, and the
    // next line starts one byte on. Folded in whole, a chain of 256 overflowed the length.
    let run = (0..5)
        .take_while(|&k| matches!((c.read)(pc.wrapping_add(k)), 0xDD | 0xFD))
        .count();
    let mut opcode = c.next();
    if run > 4 {
        return Insn {
            len: 1,
            text: op("DB", &h8(opcode)),
            target: None,
            ends_block: false,
        };
    }
    while opcode == 0xDD || opcode == 0xFD {
        if opcode == 0xDD {
            idx = "IX";
            ixh = "IXH";
            ixl = "IXL";
        } else {
            idx = "IY";
            ixh = "IYH";
            ixl = "IYL";
        }
        indexed = true;
        opcode = c.next();
    }

    // Register name honouring the half-register substitution, which does not apply
    // when the instruction also references (IX+d).
    let reg = |i: usize, subst: bool| -> String {
        match i {
            4 if subst && indexed => ixh.to_string(),
            5 if subst && indexed => ixl.to_string(),
            _ => R[i].to_string(),
        }
    };

    let mut target = None;
    let mut ends_block = false;

    let text = match opcode {
        0xED => {
            let o2 = c.next();
            let y = ((o2 >> 3) & 7) as usize;
            let z = (o2 & 7) as usize;
            let p = y >> 1;
            let q = y & 1;
            match (o2 >> 6, z) {
                (1, 0) => {
                    if y == 6 {
                        op("IN", "(C)")
                    } else {
                        op("IN", &format!("{},(C)", R[y]))
                    }
                }
                (1, 1) => {
                    if y == 6 {
                        op("OUT", "(C),0")
                    } else {
                        op("OUT", &format!("(C),{}", R[y]))
                    }
                }
                (1, 2) => op(if q == 0 { "SBC" } else { "ADC" }, &format!("HL,{}", RP[p])),
                (1, 3) => {
                    let nn = c.next16();
                    if q == 0 {
                        op("LD", &format!("({}),{}", h16(nn), RP[p]))
                    } else {
                        op("LD", &format!("{},({})", RP[p], h16(nn)))
                    }
                }
                (1, 4) => op("NEG", ""),
                (1, 5) => {
                    ends_block = true;
                    op(if y == 1 { "RETI" } else { "RETN" }, "")
                }
                (1, 6) => op("IM", &[0u8, 0, 1, 2, 0, 0, 1, 2][y].to_string()),
                (1, _) => match y {
                    0 => op("LD", "I,A"),
                    1 => op("LD", "R,A"),
                    2 => op("LD", "A,I"),
                    3 => op("LD", "A,R"),
                    4 => op("RRD", ""),
                    5 => op("RLD", ""),
                    _ => op("NOP", ""),
                },
                (2, _) if y >= 4 && z <= 3 => {
                    const BLK: [[&str; 4]; 4] = [
                        ["LDI", "CPI", "INI", "OUTI"],
                        ["LDD", "CPD", "IND", "OUTD"],
                        ["LDIR", "CPIR", "INIR", "OTIR"],
                        ["LDDR", "CPDR", "INDR", "OTDR"],
                    ];
                    op(BLK[y - 4][z], "")
                }
                _ => format!("DEFB 0EDh,{}", h8(o2)),
            }
        }

        0xCB => {
            // Indexed CB puts the displacement between the prefix and the opcode.
            let disp = if indexed { Some(c.next() as i8) } else { None };
            let o2 = c.next();
            let x = o2 >> 6;
            let y = ((o2 >> 3) & 7) as usize;
            let z = (o2 & 7) as usize;

            let operand = match disp {
                Some(d) if d < 0 => format!("({idx}-{})", h8(d.unsigned_abs())),
                Some(d) => format!("({idx}+{})", h8(d as u8)),
                None => R[z].to_string(),
            };
            // The undocumented copy-into-register side effect, made explicit.
            let copy = if disp.is_some() && z != 6 {
                format!(",{}", R[z])
            } else {
                String::new()
            };

            match x {
                0 => op(ROT[y], &format!("{operand}{copy}")),
                1 => op("BIT", &format!("{y},{operand}")),
                2 => op("RES", &format!("{y},{operand}{copy}")),
                _ => op("SET", &format!("{y},{operand}{copy}")),
            }
        }

        _ => {
            let x = opcode >> 6;
            let y = ((opcode >> 3) & 7) as usize;
            let z = (opcode & 7) as usize;
            let p = y >> 1;
            let q = y & 1;

            match x {
                0 => match z {
                    0 => match y {
                        0 => op("NOP", ""),
                        1 => op("EX", "AF,AF'"),
                        _ => {
                            let d = c.next() as i8;
                            let t = c.here().wrapping_add(d as i16 as u16);
                            target = Some(t);
                            if y == 2 {
                                op("DJNZ", &h16(t))
                            } else if y == 3 {
                                ends_block = true;
                                op("JR", &h16(t))
                            } else {
                                op("JR", &format!("{},{}", CC[y - 4], h16(t)))
                            }
                        }
                    },
                    1 => {
                        if q == 0 {
                            let nn = c.next16();
                            let name = if p == 2 { idx } else { RP[p] };
                            op("LD", &format!("{name},{}", h16(nn)))
                        } else {
                            let src = if p == 2 { idx } else { RP[p] };
                            op("ADD", &format!("{idx},{src}"))
                        }
                    }
                    2 => match (q, p) {
                        (0, 0) => op("LD", "(BC),A"),
                        (0, 1) => op("LD", "(DE),A"),
                        (0, 2) | (0, 3) | (1, 2) | (1, 3) => {
                            let nn = c.next16();
                            let what = if p == 2 { idx } else { "A" };
                            if q == 0 {
                                op("LD", &format!("({}),{what}", h16(nn)))
                            } else {
                                op("LD", &format!("{what},({})", h16(nn)))
                            }
                        }
                        (_, 0) => op("LD", "A,(BC)"),
                        (_, _) => op("LD", "A,(DE)"),
                    },
                    3 => {
                        let name = if p == 2 { idx } else { RP[p] };
                        op(if q == 0 { "INC" } else { "DEC" }, name)
                    }
                    4 | 5 => {
                        let m = if z == 4 { "INC" } else { "DEC" };
                        if y == 6 {
                            let t = mem_operand(c, indexed, idx);
                            op(m, &t)
                        } else {
                            op(m, &reg(y, true))
                        }
                    }
                    6 => {
                        if y == 6 {
                            let t = mem_operand(c, indexed, idx);
                            let v = c.next();
                            op("LD", &format!("{t},{}", h8(v)))
                        } else {
                            let v = c.next();
                            op("LD", &format!("{},{}", reg(y, true), h8(v)))
                        }
                    }
                    _ => op(
                        ["RLCA", "RRCA", "RLA", "RRA", "DAA", "CPL", "SCF", "CCF"][y],
                        "",
                    ),
                },

                1 => {
                    if y == 6 && z == 6 {
                        ends_block = true;
                        op("HALT", "")
                    } else if y == 6 {
                        let t = mem_operand(c, indexed, idx);
                        op("LD", &format!("{t},{}", R[z]))
                    } else if z == 6 {
                        let t = mem_operand(c, indexed, idx);
                        op("LD", &format!("{},{t}", R[y]))
                    } else {
                        op("LD", &format!("{},{}", reg(y, true), reg(z, true)))
                    }
                }

                2 => {
                    let src = if z == 6 {
                        mem_operand(c, indexed, idx)
                    } else {
                        reg(z, true)
                    };
                    // ADD, ADC and SBC name the accumulator explicitly; the others
                    // take it as read.
                    if matches!(y, 0 | 1 | 3) {
                        op(ALU[y], &format!("A,{src}"))
                    } else {
                        op(ALU[y], &src)
                    }
                }

                _ => match z {
                    0 => op("RET", CC[y]),
                    1 => {
                        if q == 0 {
                            let name = if p == 2 { idx } else { RP2[p] };
                            op("POP", name)
                        } else {
                            match p {
                                0 => {
                                    ends_block = true;
                                    op("RET", "")
                                }
                                1 => op("EXX", ""),
                                2 => {
                                    ends_block = true;
                                    op("JP", &format!("({idx})"))
                                }
                                _ => op("LD", &format!("SP,{idx}")),
                            }
                        }
                    }
                    2 => {
                        let nn = c.next16();
                        target = Some(nn);
                        op("JP", &format!("{},{}", CC[y], h16(nn)))
                    }
                    3 => match y {
                        0 => {
                            let nn = c.next16();
                            target = Some(nn);
                            ends_block = true;
                            op("JP", &h16(nn))
                        }
                        2 => {
                            let v = c.next();
                            op("OUT", &format!("({}),A", h8(v)))
                        }
                        3 => {
                            let v = c.next();
                            op("IN", &format!("A,({})", h8(v)))
                        }
                        4 => op("EX", &format!("(SP),{idx}")),
                        5 => op("EX", "DE,HL"),
                        6 => op("DI", ""),
                        _ => op("EI", ""),
                    },
                    4 => {
                        let nn = c.next16();
                        target = Some(nn);
                        op("CALL", &format!("{},{}", CC[y], h16(nn)))
                    }
                    5 => {
                        if q == 0 {
                            let name = if p == 2 { idx } else { RP2[p] };
                            op("PUSH", name)
                        } else {
                            let nn = c.next16();
                            target = Some(nn);
                            op("CALL", &h16(nn))
                        }
                    }
                    6 => {
                        let v = c.next();
                        if matches!(y, 0 | 1 | 3) {
                            op(ALU[y], &format!("A,{}", h8(v)))
                        } else {
                            op(ALU[y], &h8(v))
                        }
                    }
                    _ => {
                        let t = (y as u16) * 8;
                        target = Some(t);
                        op("RST", &h8(t as u8))
                    }
                },
            }
        }
    };

    Insn {
        len: c.n as u8,
        text,
        target,
        ends_block,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A short prefix chain folds into the instruction it precedes, as the CPU runs it; a run
    /// of more than four lists its first prefix on its own, as the byte it is. Folded in
    /// whole, a chain of 256 overflowed the one-byte length and the listing lost its place.
    #[test]
    fn a_long_prefix_run_is_listed_a_byte_at_a_time() {
        let code = [0xDD, 0xFD, 0x21, 0x00, 0x7D];
        let short = disassemble(0, |a| code[a as usize]);
        assert_eq!((short.len, short.text.as_str()), (5, "LD   IY,7D00h"));

        let chain = |a: u16| if a < 300 { 0xDD } else { 0x23 };
        let first = disassemble(0, chain);
        assert_eq!((first.len, first.text.as_str()), (1, "DB   0DDh"));
        let last = disassemble(296, chain);
        assert_eq!((last.len, last.text.as_str()), (5, "INC  IX"));
    }

    fn dis(bytes: &[u8]) -> Insn {
        disassemble(0x1000, |a| {
            bytes.get((a - 0x1000) as usize).copied().unwrap_or(0)
        })
    }

    #[test]
    fn documented_forms() {
        assert_eq!(dis(&[0x00]).text, "NOP");
        assert_eq!(dis(&[0xF3]).text, "DI");
        assert_eq!(dis(&[0xC3, 0x74, 0x06]).text, "JP   0674h");
        assert_eq!(dis(&[0x21, 0x00, 0x3C]).text, "LD   HL,3C00h");
        assert_eq!(dis(&[0x3A, 0xEC, 0x37]).text, "LD   A,(37ECh)");
        assert_eq!(dis(&[0xED, 0xB0]).text, "LDIR");
        assert_eq!(dis(&[0xCB, 0x46]).text, "BIT  0,(HL)");
        assert_eq!(dis(&[0xD3, 0xFF]).text, "OUT  (0FFh),A");
        assert_eq!(dis(&[0xFE, 0x2D]).text, "CP   2Dh");
        assert_eq!(dis(&[0xEF]).text, "RST  28h");
    }

    #[test]
    fn indexed_and_undocumented_forms() {
        assert_eq!(dis(&[0xDD, 0x7E, 0x05]).text, "LD   A,(IX+05h)");
        assert_eq!(dis(&[0xDD, 0x7E, 0xFB]).text, "LD   A,(IX-05h)");
        assert_eq!(dis(&[0xFD, 0x36, 0x02, 0x41]).text, "LD   (IY+02h),41h");
        // Half-register access is only reachable through the undocumented encodings.
        assert_eq!(dis(&[0xDD, 0x67]).text, "LD   IXH,A");
        assert_eq!(dis(&[0xDD, 0x84]).text, "ADD  A,IXH");
        // ...but never when the same instruction also names (IX+d).
        assert_eq!(dis(&[0xDD, 0x74, 0x01]).text, "LD   (IX+01h),H");
        assert_eq!(dis(&[0xCB, 0x30]).text, "SLL  B");
        // The DD CB form writes the result to a register as well as to memory.
        assert_eq!(dis(&[0xDD, 0xCB, 0x02, 0x06]).text, "RLC  (IX+02h)");
        assert_eq!(dis(&[0xDD, 0xCB, 0x02, 0x00]).text, "RLC  (IX+02h),B");
        assert_eq!(dis(&[0xED, 0x71]).text, "OUT  (C),0");
    }

    #[test]
    fn lengths_and_targets() {
        assert_eq!(dis(&[0xDD, 0xCB, 0x02, 0x06]).len, 4);
        assert_eq!(dis(&[0x18, 0xFE]).target, Some(0x1000)); // JR to itself
        assert_eq!(dis(&[0x10, 0xF9]).text, "DJNZ 0FFBh");
        assert!(dis(&[0xC9]).ends_block);
        assert!(!dis(&[0xC0]).ends_block); // RET NZ falls through
        assert!(dis(&[0xED, 0x4D]).ends_block); // RETI
        assert!(dis(&[0xED, 0x45]).ends_block); // RETN
        assert!(dis(&[0xE9]).ends_block); // JP (HL)
        assert!(dis(&[0xDD, 0xE9]).ends_block); // JP (IX)
    }
}
