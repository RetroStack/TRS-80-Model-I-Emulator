//! Operand parsing and instruction encoding.
//!
//! The encoding mirrors the disassembler's `x/y/z/p/q` decomposition, so the two are
//! written against the same structure even though they are separate code. What proves
//! they agree is not shared tables but the exhaustive round-trip in `tests/roundtrip.rs`,
//! which walks every reachable encoding and checks that assembling what the
//! disassembler printed reproduces the instruction it decoded.
//!
//! # Canonical encodings
//!
//! Several instructions have more than one valid encoding — `NEG` has eight, `RETN`
//! seven, `IM 0` four — and any instruction at all can be prefixed with a redundant
//! `DD` or `FD`. Where there is a choice this picks the shortest, then the
//! numerically smallest, which is what makes `assemble(disassemble(b)) == b` true for
//! the canonical members and predictable for the rest.

use crate::expr::Value;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// One parsed operand.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Op {
    None,
    /// `B C D E H L (HL) A`, indexed 0..7 exactly as the opcode field is.
    R8(u8),
    /// `IXH IXL IYH IYL`: the index prefix, and 4 or 5.
    R8Half(u8, u8),
    /// A named 16-bit register.
    R16(Reg16),
    /// `NZ Z NC C PO PE P M`, indexed 0..7.
    Cond(u8),
    Imm(Value),
    /// `(nn)`
    Mem(Value),
    /// `(BC)` `(DE)` `(HL)` `(SP)`
    MemR16(Reg16),
    /// `(IX+d)` / `(IY+d)`: the prefix byte and the displacement.
    MemIdx(u8, Value),
    /// `(C)`
    PortC,
    /// The interrupt or refresh register.
    I,
    R,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reg16 {
    Bc,
    De,
    Hl,
    Sp,
    Af,
    AfAlt,
    Ix,
    Iy,
}

impl Reg16 {
    /// As the assembler spells it, for messages: `AF'`, where the Debug form says `AfAlt`.
    pub fn name(self) -> &'static str {
        match self {
            Reg16::Bc => "BC",
            Reg16::De => "DE",
            Reg16::Hl => "HL",
            Reg16::Sp => "SP",
            Reg16::Af => "AF",
            Reg16::AfAlt => "AF'",
            Reg16::Ix => "IX",
            Reg16::Iy => "IY",
        }
    }

    /// Index into the `BC DE HL SP` table, with IX/IY standing in for HL.
    fn rp(self) -> Option<u8> {
        match self {
            Reg16::Bc => Some(0),
            Reg16::De => Some(1),
            Reg16::Hl | Reg16::Ix | Reg16::Iy => Some(2),
            Reg16::Sp => Some(3),
            _ => None,
        }
    }

    /// Index into the `BC DE HL AF` table used by PUSH and POP.
    fn rp2(self) -> Option<u8> {
        match self {
            Reg16::Bc => Some(0),
            Reg16::De => Some(1),
            Reg16::Hl | Reg16::Ix | Reg16::Iy => Some(2),
            Reg16::Af => Some(3),
            _ => None,
        }
    }

    /// The `DD`/`FD` prefix this register needs, if any.
    fn prefix(self) -> Option<u8> {
        match self {
            Reg16::Ix => Some(0xDD),
            Reg16::Iy => Some(0xFD),
            _ => None,
        }
    }
}

pub const COND: [&str; 8] = ["NZ", "Z", "NC", "C", "PO", "PE", "P", "M"];

/// Every mnemonic this assembler encodes, for telling labels from instructions. Beside the
/// tables and the match in [`encode`] that define the set, and checked against them.
pub(crate) const MNEMONICS: &[&str] = &[
    "LD", "PUSH", "POP", "EX", "EXX", "ADD", "ADC", "SUB", "SBC", "AND", "XOR", "OR", "CP", "INC",
    "DEC", "DAA", "CPL", "NEG", "CCF", "SCF", "NOP", "HALT", "DI", "EI", "IM", "RLCA", "RLA",
    "RRCA", "RRA", "RLC", "RL", "RRC", "RR", "SLA", "SRA", "SLL", "SRL", "RLD", "RRD", "BIT",
    "SET", "RES", "JP", "JR", "DJNZ", "CALL", "RET", "RETI", "RETN", "RST", "IN", "OUT", "LDI",
    "LDIR", "LDD", "LDDR", "CPI", "CPIR", "CPD", "CPDR", "INI", "INIR", "IND", "INDR", "OUTI",
    "OTIR", "OUTD", "OTDR",
];

/// Whether `name` is an instruction this assembler encodes, in any case.
pub(crate) fn is_mnemonic(name: &str) -> bool {
    MNEMONICS.contains(&name.to_ascii_uppercase().as_str())
}

/// Whether a condition, rather than a register, comes first in this mnemonic's operands. That is
/// what tells `RET C`, which returns on carry, from `LD C,5`, which loads a register: only the
/// mnemonic in front says which `C` it is. The pass and the highlighter both ask.
pub(crate) fn takes_condition(mnemonic: &str) -> bool {
    matches!(
        mnemonic.to_ascii_uppercase().as_str(),
        "JP" | "JR" | "CALL" | "RET"
    )
}
const R8_NAMES: [&str; 8] = ["B", "C", "D", "E", "H", "L", "(HL)", "A"];
const ALU: [&str; 8] = ["ADD", "ADC", "SUB", "SBC", "AND", "XOR", "OR", "CP"];
const ROT: [&str; 8] = ["RLC", "RRC", "RL", "RR", "SLA", "SRA", "SLL", "SRL"];
const BLOCK: [(&str, u8); 16] = [
    ("LDI", 0xA0),
    ("CPI", 0xA1),
    ("INI", 0xA2),
    ("OUTI", 0xA3),
    ("LDD", 0xA8),
    ("CPD", 0xA9),
    ("IND", 0xAA),
    ("OUTD", 0xAB),
    ("LDIR", 0xB0),
    ("CPIR", 0xB1),
    ("INIR", 0xB2),
    ("OTIR", 0xB3),
    ("LDDR", 0xB8),
    ("CPDR", 0xB9),
    ("INDR", 0xBA),
    ("OTDR", 0xBB),
];
const SIMPLE: [(&str, u8); 14] = [
    ("NOP", 0x00),
    ("RLCA", 0x07),
    ("RRCA", 0x0F),
    ("RLA", 0x17),
    ("RRA", 0x1F),
    ("DAA", 0x27),
    ("CPL", 0x2F),
    ("SCF", 0x37),
    ("CCF", 0x3F),
    ("HALT", 0x76),
    ("EXX", 0xD9),
    ("DI", 0xF3),
    ("EI", 0xFB),
    ("RET", 0xC9),
];

/// Look up an 8-bit register name.
pub fn reg8(name: &str) -> Option<Op> {
    let u = name.to_ascii_uppercase();
    if let Some(i) = R8_NAMES.iter().position(|&r| r == u) {
        if i != 6 {
            return Some(Op::R8(i as u8));
        }
    }
    match u.as_str() {
        "IXH" | "HX" | "XH" => Some(Op::R8Half(0xDD, 4)),
        "IXL" | "LX" | "XL" => Some(Op::R8Half(0xDD, 5)),
        "IYH" | "HY" | "YH" => Some(Op::R8Half(0xFD, 4)),
        "IYL" | "LY" | "YL" => Some(Op::R8Half(0xFD, 5)),
        _ => None,
    }
}

pub fn reg16(name: &str) -> Option<Reg16> {
    match name.to_ascii_uppercase().as_str() {
        "BC" => Some(Reg16::Bc),
        "DE" => Some(Reg16::De),
        "HL" => Some(Reg16::Hl),
        "SP" => Some(Reg16::Sp),
        "AF" => Some(Reg16::Af),
        "AF'" => Some(Reg16::AfAlt),
        "IX" => Some(Reg16::Ix),
        "IY" => Some(Reg16::Iy),
        _ => None,
    }
}

pub fn cond(name: &str) -> Option<u8> {
    COND.iter()
        .position(|&c| c == name.to_ascii_uppercase())
        .map(|i| i as u8)
}

/// An assembled instruction.
pub struct Encoded {
    pub bytes: Vec<u8>,
}

pub type EncResult = Result<Encoded, crate::AsmError>;

fn ok(bytes: &[u8]) -> EncResult {
    Ok(Encoded {
        bytes: bytes.to_vec(),
    })
}

/// The 8-bit arithmetic forms, the same for all eight, and the three that add 16 bits too.
const ALU8: [&str; 8] = [
    "A,r", "A,n", "A,(HL)", "A,(IX+d)", "r", "n", "(HL)", "(IX+d)",
];
const ADD: [&str; 11] = [
    "A,r", "A,n", "A,(HL)", "A,(IX+d)", "r", "n", "(HL)", "(IX+d)", "HL,rr", "IX,rr", "IY,rr",
];
const ADC: [&str; 9] = [
    "A,r", "A,n", "A,(HL)", "A,(IX+d)", "r", "n", "(HL)", "(IX+d)", "HL,rr",
];

/// Each instruction's forms, for the messages that list them. One notation: forms parted by
/// `, ` with `or` before the last, and the placeholders n, nn, r, rr, cc and d. The summaries
/// were written one at a time and mixed `/`, `|` and `or`, and `src` beside `r`.
const FORMS: &[(&str, &[&str])] = &[
    ("EX", &["DE,HL", "AF,AF'", "(SP),HL", "(SP),IX", "(SP),IY"]),
    ("JP", &["nn", "cc,nn", "(HL)", "(IX)", "(IY)"]),
    ("CALL", &["nn", "cc,nn"]),
    ("RET", &["cc", "nothing"]),
    ("IN", &["A,(n)", "r,(C)", "(C)"]),
    ("OUT", &["(n),A", "(C),r", "(C),0"]),
    ("PUSH", &["BC", "DE", "HL", "AF", "IX", "IY"]),
    ("POP", &["BC", "DE", "HL", "AF", "IX", "IY"]),
    ("ADD", &ADD),
    ("ADC", &ADC),
    ("SUB", &ALU8),
    ("SBC", &ADC),
    ("AND", &ALU8),
    ("XOR", &ALU8),
    ("OR", &ALU8),
    ("CP", &ALU8),
];

/// `m`'s forms as a list: `nn or cc,nn`.
fn forms(m: &str) -> String {
    match FORMS
        .iter()
        .find(|(n, _)| *n == m)
        .map_or(&[][..], |(_, f)| *f)
    {
        [] => "nothing".to_string(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

/// `m` refused for a shape it has no form for, with its forms: `CALL takes nn or cc,nn`.
fn takes(m: &str) -> EncResult {
    bad(format!("{m} takes {}", forms(m)))
}

/// `m` refused for these operands, named as they were written: `LD has no form for (BC),5`.
/// It said `no LD form takes those operands` and named none of them.
fn no_form(m: &str, a: &Op, b: &Op) -> crate::AsmError {
    let shown: Vec<String> = [a, b]
        .iter()
        .filter(|o| !matches!(o, Op::None))
        .map(|o| o.describe())
        .collect();
    crate::AsmError::from(format!("{m} has no form for {}", shown.join(",")))
}

fn bad(m: impl Into<String>) -> EncResult {
    Err(crate::AsmError::from(m.into()))
}

pub(crate) fn imm8(v: Value) -> Result<u8, String> {
    let n = v.0;
    if (-128..=255).contains(&n) {
        Ok(n as u8)
    } else {
        Err(format!("{n} does not fit in a byte"))
    }
}

pub(crate) fn imm16(v: Value) -> Result<u16, String> {
    let n = v.0;
    if (-32768..=65535).contains(&n) {
        Ok(n as u16)
    } else {
        Err(format!("{n} does not fit in a word"))
    }
}

fn disp(v: Value) -> Result<u8, String> {
    let n = v.0;
    if (-128..=127).contains(&n) {
        Ok(n as u8)
    } else {
        Err(format!("index displacement {n} is outside -128..127"))
    }
}

/// Encode one instruction. `pc` is the address of its first byte, for `JR`.
///
/// A third operand appears only in the undocumented indexed `CB` forms, where it is
/// the register the result is also copied into: `SET 3,(IY-1),C`.
///
/// `resolved` is false during the first pass, where a forward label still reads as
/// zero. Only the relative-branch range check cares: every other encoding is a pure
/// function of the operands' *shapes*, so the byte count pass one needs is right
/// either way. Range-checking a placeholder would reject every `JR` to a label
/// further down the file.
pub fn encode(mnemonic: &str, a: &Op, b: &Op, c: &Op, pc: u16, resolved: bool) -> EncResult {
    let m = mnemonic.to_ascii_uppercase();

    // `(IX)` and `(IY)` with no displacement mean `(IX+0)` and `(IY+0)`, as zmac and pasmo
    // read them, everywhere but `JP` (and `EX`), whose forms take the bare register.
    let plus_zero = |o: &Op| match o {
        Op::MemR16(Reg16::Ix) if m != "JP" && m != "EX" => Op::MemIdx(0xDD, Value(0)),
        Op::MemR16(Reg16::Iy) if m != "JP" && m != "EX" => Op::MemIdx(0xFD, Value(0)),
        other => other.clone(),
    };
    let (a, b, c) = (plus_zero(a), plus_zero(b), plus_zero(c));
    let (a, b, c) = (&a, &b, &c);

    // Every line's operands are parsed, up to three, and each instruction below reads only
    // the ones it uses, so one it does not take has to be refused here or it is silently
    // dropped: `LD A,B,C` gave 78 and `LDIR 5` gave ED B0.
    if let Some(most) = most_operands(&m) {
        let given = [a, b, c]
            .iter()
            .take_while(|o| !matches!(o, Op::None))
            .count();
        if given > most {
            return bad(match most {
                0 => format!("{m} takes no operands"),
                1 => format!("{m} takes one operand"),
                n => format!("{m} takes at most {n} operands"),
            });
        }
    }

    if let Some(&(_, byte)) = SIMPLE.iter().find(|(n, _)| *n == m) {
        // `RET cc` shares its name with the no-operand form. `JR` has none, so a bare
        // `JR` goes on to its own arm and is refused for having no target.
        if matches!(a, Op::None) {
            return ok(&[byte]);
        }
    }
    if let Some(&(_, byte)) = BLOCK.iter().find(|(n, _)| *n == m) {
        return ok(&[0xED, byte]);
    }

    match m.as_str() {
        "LD" => ld(a, b),
        "PUSH" | "POP" => {
            let base = if m == "PUSH" { 0xC5 } else { 0xC1 };
            match a {
                Op::R16(r) => {
                    let p = r.rp2().ok_or_else(|| {
                        format!("{m} cannot take {}; use {}", r.name(), forms(&m))
                    })?;
                    match r.prefix() {
                        Some(px) => ok(&[px, base | p << 4]),
                        None => ok(&[base | p << 4]),
                    }
                }
                _ => takes(&m),
            }
        }
        "EX" => match (a, b) {
            (Op::R16(Reg16::De), Op::R16(Reg16::Hl)) => ok(&[0xEB]),
            (Op::R16(Reg16::Af), Op::R16(Reg16::AfAlt)) => ok(&[0x08]),
            (Op::MemR16(Reg16::Sp), Op::R16(r)) => match r.prefix() {
                Some(px) => ok(&[px, 0xE3]),
                None if *r == Reg16::Hl => ok(&[0xE3]),
                None => takes("EX"),
            },
            _ => takes("EX"),
        },
        "ADD" | "ADC" | "SUB" | "SBC" | "AND" | "XOR" | "OR" | "CP" => alu(&m, a, b),
        "INC" | "DEC" => inc_dec(&m, a),
        "RLC" | "RRC" | "RL" | "RR" | "SLA" | "SRA" | "SLL" | "SRL" => {
            let y = ROT.iter().position(|&r| r == m).unwrap() as u8;
            cb(y << 3, a, b)
        }
        "BIT" | "RES" | "SET" => {
            let base = match m.as_str() {
                "BIT" => 0x40,
                "RES" => 0x80,
                _ => 0xC0,
            };
            let Op::Imm(n) = a else {
                return bad(format!("{m} needs a bit number"));
            };
            if !(0..=7).contains(&n.0) {
                return bad(format!("bit number {} is outside 0..7", n.0));
            }
            // BIT has no register-copy side effect, so its low three bits are
            // don't-care; the canonical form uses 6.
            let copy = if m == "BIT" { &Op::None } else { c };
            cb(base | (n.0 as u8) << 3, b, copy)
        }
        "JP" => match (a, b) {
            (Op::MemR16(r), Op::None) => match r.prefix() {
                Some(px) => ok(&[px, 0xE9]),
                None if *r == Reg16::Hl => ok(&[0xE9]),
                None => takes("JP"),
            },
            (Op::Imm(v), Op::None) => {
                let nn = imm16(*v)?;
                ok(&[0xC3, nn as u8, (nn >> 8) as u8])
            }
            (Op::Cond(c), Op::Imm(v)) => {
                let nn = imm16(*v)?;
                ok(&[0xC2 | c << 3, nn as u8, (nn >> 8) as u8])
            }
            _ => takes("JP"),
        },
        "CALL" => match (a, b) {
            (Op::Imm(v), Op::None) => {
                let nn = imm16(*v)?;
                ok(&[0xCD, nn as u8, (nn >> 8) as u8])
            }
            (Op::Cond(c), Op::Imm(v)) => {
                let nn = imm16(*v)?;
                ok(&[0xC4 | c << 3, nn as u8, (nn >> 8) as u8])
            }
            _ => takes("CALL"),
        },
        "RET" => match a {
            Op::Cond(c) => ok(&[0xC0 | c << 3]),
            _ => takes("RET"),
        },
        "JR" | "DJNZ" => {
            let (c, target) = match (a, b) {
                (Op::Imm(v), Op::None) => (None, *v),
                (Op::Cond(c), Op::Imm(v)) if m == "JR" => {
                    if *c > 3 {
                        return bad(format!(
                            "JR cannot test {} — only NZ, Z, NC and C are relative",
                            COND[*c as usize]
                        ));
                    }
                    (Some(*c), *v)
                }
                _ => return bad(format!("{m} takes a target")),
            };
            // Measured round the top of memory, as the program counter runs: `JR` at FFF0h
            // reaches 0005h, 19 bytes on.
            let from = pc.wrapping_add(2);
            let mut delta = i32::from(imm16(target)?.wrapping_sub(from) as i16);
            if !(-128..=127).contains(&delta) {
                if resolved {
                    return bad(format!(
                        "{m} target is {delta} bytes away, outside the -128..127 a relative \
                         branch can reach"
                    ));
                }
                // Pass one, so this is a forward label still reading as zero. Emit a
                // placeholder of the right length; pass two does the real check.
                delta = 0;
            }
            let opcode = match (m.as_str(), c) {
                ("DJNZ", _) => 0x10,
                (_, None) => 0x18,
                (_, Some(c)) => 0x20 | c << 3,
            };
            ok(&[opcode, delta as u8])
        }
        "RST" => {
            let Op::Imm(v) = a else {
                return bad("RST needs an address");
            };
            if v.0 & 7 != 0 || !(0..=0x38).contains(&v.0) {
                return bad(format!(
                    "{} is not an RST vector",
                    crate::hex_or_decimal(v.0)
                ));
            }
            ok(&[0xC7 | (v.0 as u8)])
        }
        // A port number is syntactically identical to a memory address, so `Mem` is
        // accepted here too — the parser cannot tell `(0FFh)` apart without knowing
        // the mnemonic, and this is the place that does.
        "IN" => match (a, b) {
            (Op::R8(r), Op::PortC) => ok(&[0xED, 0x40 | r << 3]),
            (Op::PortC, Op::None) => ok(&[0xED, 0x70]),
            (Op::R8(7), Op::Mem(v)) => ok(&[0xDB, imm8(*v)?]),
            _ => takes("IN"),
        },
        "OUT" => match (a, b) {
            (Op::PortC, Op::R8(r)) => ok(&[0xED, 0x41 | r << 3]),
            (Op::PortC, Op::Imm(v)) if v.0 == 0 => ok(&[0xED, 0x71]),
            (Op::Mem(v), Op::R8(7)) => ok(&[0xD3, imm8(*v)?]),
            _ => takes("OUT"),
        },
        "IM" => {
            let Op::Imm(v) = a else {
                return bad("IM needs a mode");
            };
            match v.0 {
                0 => ok(&[0xED, 0x46]),
                1 => ok(&[0xED, 0x56]),
                2 => ok(&[0xED, 0x5E]),
                n => bad(format!("interrupt mode {n} does not exist")),
            }
        }
        "NEG" => ok(&[0xED, 0x44]),
        "RETI" => ok(&[0xED, 0x4D]),
        "RETN" => ok(&[0xED, 0x45]),
        "RRD" => ok(&[0xED, 0x67]),
        "RLD" => ok(&[0xED, 0x6F]),
        _ => Err(crate::AsmError::about(
            m.clone(),
            format!("unknown instruction {m}"),
        )),
    }
}

/// How many operands a known instruction takes at most, or `None` for a name this encoder
/// does not know, which `encode` reports as unknown.
fn most_operands(m: &str) -> Option<usize> {
    if m == "RET" {
        return Some(1);
    }
    if SIMPLE.iter().any(|(n, _)| *n == m) || BLOCK.iter().any(|(n, _)| *n == m) {
        return Some(0);
    }
    Some(match m {
        "NEG" | "RETI" | "RETN" | "RRD" | "RLD" => 0,
        "PUSH" | "POP" | "INC" | "DEC" | "RST" | "IM" | "DJNZ" => 1,
        // The rotates and BIT take a target, and the indexed rotates an undocumented
        // register copy after it.
        "RLC" | "RRC" | "RL" | "RR" | "SLA" | "SRA" | "SLL" | "SRL" | "BIT" => 2,
        // `SET b,(IX+d),r` and `RES b,(IX+d),r` are the only three-operand forms.
        "RES" | "SET" => 3,
        "LD" | "EX" | "ADD" | "ADC" | "SUB" | "SBC" | "AND" | "XOR" | "OR" | "CP" | "JP"
        | "CALL" | "JR" | "IN" | "OUT" => 2,
        _ => return None,
    })
}

fn ld(a: &Op, b: &Op) -> EncResult {
    use Op::*;
    match (a, b) {
        // 8-bit register moves, including the undocumented half-register forms.
        (R8(6), R8(6)) => bad("LD (HL),(HL) is HALT, not a load"),
        (R8(d), R8(s)) => ok(&[0x40 | d << 3 | s]),
        // Under a DD/FD prefix, opcode fields 4 and 5 *are* IXH and IXL, so there is
        // no way to name plain H or L in the same instruction as an index half. The
        // pair has no encoding at all; emitting one silently writes another register.
        (R8Half(..), R8(4 | 5)) | (R8(4 | 5), R8Half(..)) => {
            bad("H and L become IXH/IXL under an index prefix, so this pair has no encoding")
        }
        (R8Half(px, d), R8(s)) if *s != 6 => ok(&[*px, 0x40 | d << 3 | s]),
        (R8(d), R8Half(px, s)) if *d != 6 => ok(&[*px, 0x40 | d << 3 | s]),
        (R8Half(p1, d), R8Half(p2, s)) if p1 == p2 => ok(&[*p1, 0x40 | d << 3 | s]),
        (R8Half(..), R8Half(..)) => bad("cannot mix IX and IY halves in one instruction"),

        (R8(d), Imm(v)) => ok(&[0x06 | d << 3, imm8(*v)?]),
        (R8Half(px, d), Imm(v)) => ok(&[*px, 0x06 | d << 3, imm8(*v)?]),

        (R8(d), MemR16(Reg16::Hl)) => ok(&[0x46 | d << 3]),
        (MemR16(Reg16::Hl), R8(s)) => ok(&[0x70 | s]),
        (MemR16(Reg16::Hl), Imm(v)) => ok(&[0x36, imm8(*v)?]),

        (R8(d), MemIdx(px, e)) => ok(&[*px, 0x46 | d << 3, disp(*e)?]),
        (MemIdx(px, e), R8(s)) => ok(&[*px, 0x70 | s, disp(*e)?]),
        (MemIdx(px, e), Imm(v)) => ok(&[*px, 0x36, disp(*e)?, imm8(*v)?]),

        // Accumulator and memory.
        (R8(7), MemR16(Reg16::Bc)) => ok(&[0x0A]),
        (R8(7), MemR16(Reg16::De)) => ok(&[0x1A]),
        (MemR16(Reg16::Bc), R8(7)) => ok(&[0x02]),
        (MemR16(Reg16::De), R8(7)) => ok(&[0x12]),
        (R8(7), Mem(v)) => {
            let nn = imm16(*v)?;
            ok(&[0x3A, nn as u8, (nn >> 8) as u8])
        }
        (Mem(v), R8(7)) => {
            let nn = imm16(*v)?;
            ok(&[0x32, nn as u8, (nn >> 8) as u8])
        }

        // The interrupt and refresh registers.
        (R8(7), I) => ok(&[0xED, 0x57]),
        (R8(7), R) => ok(&[0xED, 0x5F]),
        (I, R8(7)) => ok(&[0xED, 0x47]),
        (R, R8(7)) => ok(&[0xED, 0x4F]),

        // 16-bit.
        (R16(Reg16::Sp), R16(r)) if matches!(r, Reg16::Hl | Reg16::Ix | Reg16::Iy) => {
            // `Op::None` is in scope here, so these must not be `match`ed on.
            if let Some(px) = r.prefix() {
                ok(&[px, 0xF9])
            } else {
                ok(&[0xF9])
            }
        }
        (R16(r), Imm(v)) => {
            let p = r.rp().ok_or_else(|| no_form("LD", a, b))?;
            let nn = imm16(*v)?;
            if let Some(px) = r.prefix() {
                ok(&[px, 0x01 | p << 4, nn as u8, (nn >> 8) as u8])
            } else {
                ok(&[0x01 | p << 4, nn as u8, (nn >> 8) as u8])
            }
        }
        (R16(r), Mem(v)) => {
            let nn = imm16(*v)?;
            let (lo, hi) = (nn as u8, (nn >> 8) as u8);
            match r {
                // The short forms are canonical; ED 6B also encodes LD HL,(nn).
                Reg16::Hl => ok(&[0x2A, lo, hi]),
                Reg16::Ix => ok(&[0xDD, 0x2A, lo, hi]),
                Reg16::Iy => ok(&[0xFD, 0x2A, lo, hi]),
                _ => {
                    let p = r.rp().ok_or_else(|| no_form("LD", a, b))?;
                    ok(&[0xED, 0x4B | p << 4, lo, hi])
                }
            }
        }
        (Mem(v), R16(r)) => {
            let nn = imm16(*v)?;
            let (lo, hi) = (nn as u8, (nn >> 8) as u8);
            match r {
                Reg16::Hl => ok(&[0x22, lo, hi]),
                Reg16::Ix => ok(&[0xDD, 0x22, lo, hi]),
                Reg16::Iy => ok(&[0xFD, 0x22, lo, hi]),
                _ => {
                    let p = r.rp().ok_or_else(|| no_form("LD", a, b))?;
                    ok(&[0xED, 0x43 | p << 4, lo, hi])
                }
            }
        }
        _ => Err(no_form("LD", a, b)),
    }
}

fn alu(m: &str, a: &Op, b: &Op) -> EncResult {
    let y = ALU.iter().position(|&n| n == m).unwrap() as u8;

    // 16-bit arithmetic first: ADD HL,rr / ADC HL,rr / SBC HL,rr.
    if let (Op::R16(dst), Op::R16(src)) = (a, b) {
        let p = src.rp().ok_or_else(|| no_form(m, a, b))?;
        return match (m, dst) {
            ("ADD", Reg16::Hl) if src.prefix().is_none() => ok(&[0x09 | p << 4]),
            ("ADD", Reg16::Ix) | ("ADD", Reg16::Iy) => {
                // IX can only add itself, never the other index register.
                if src.prefix().is_some() && src != dst {
                    return bad("cannot add IX and IY together");
                }
                // ...and never HL, which shares HL's `rp` index and would other-
                // wise encode as ADD IX,IX.
                if matches!(src, Reg16::Hl) {
                    return bad("an index register can only add BC, DE, SP or itself");
                }
                ok(&[dst.prefix().unwrap(), 0x09 | p << 4])
            }
            // Same trap in the other direction: Ix and Iy both report rp == 2, so
            // without this guard ADC HL,IX assembles as ADC HL,HL.
            ("ADC", Reg16::Hl) if src.prefix().is_none() => ok(&[0xED, 0x4A | p << 4]),
            ("SBC", Reg16::Hl) if src.prefix().is_none() => ok(&[0xED, 0x42 | p << 4]),
            _ => Err(no_form(m, a, b)),
        };
    }

    // 8-bit: the accumulator is implicit, so `ADD A,B` and `ADD B` are the same.
    let src = match (a, b) {
        (Op::R8(7), other) if !matches!(other, Op::None) => other,
        (other, Op::None) => other,
        _ => return takes(m),
    };
    match src {
        Op::R8(r) => ok(&[0x80 | y << 3 | r]),
        Op::R8Half(px, r) => ok(&[*px, 0x80 | y << 3 | r]),
        Op::MemR16(Reg16::Hl) => ok(&[0x86 | y << 3]),
        Op::MemIdx(px, e) => ok(&[*px, 0x86 | y << 3, disp(*e)?]),
        Op::Imm(v) => ok(&[0xC6 | y << 3, imm8(*v)?]),
        other => bad(format!("{m} cannot take {}", other.describe())),
    }
}

fn inc_dec(m: &str, a: &Op) -> EncResult {
    let (r8, r16) = if m == "INC" {
        (0x04, 0x03)
    } else {
        (0x05, 0x0B)
    };
    match a {
        Op::R8(r) => ok(&[r8 | r << 3]),
        Op::R8Half(px, r) => ok(&[*px, r8 | r << 3]),
        Op::MemR16(Reg16::Hl) => ok(&[r8 | 6 << 3]),
        Op::MemIdx(px, e) => ok(&[*px, r8 | 6 << 3, disp(*e)?]),
        Op::R16(r) => {
            let p = r
                .rp()
                .ok_or_else(|| format!("{m} cannot take {}", r.name()))?;
            match r.prefix() {
                Some(px) => ok(&[px, r16 | p << 4]),
                None => ok(&[r16 | p << 4]),
            }
        }
        other => bad(format!("{m} cannot take {}", other.describe())),
    }
}

/// Encode a `CB`-prefixed operation. `copy` carries the undocumented
/// register-copy target for the indexed forms.
fn cb(base: u8, target: &Op, copy: &Op) -> EncResult {
    // Only the indexed forms have a copy, and only to a register: `RLC B,C` gave CB 00 and a
    // copy to anything else became `(HL)`'s slot.
    match (target, copy) {
        (_, Op::None) => {}
        (Op::MemIdx(..), Op::R8(r)) if *r != 6 => {}
        (Op::MemIdx(..), _) => return bad("the copy after (IX+d) or (IY+d) has to be a register"),
        _ => return bad("only an (IX+d) or (IY+d) target can be copied to a register"),
    }
    match target {
        Op::R8(r) => ok(&[0xCB, base | r]),
        Op::MemR16(Reg16::Hl) => ok(&[0xCB, base | 6]),
        Op::MemIdx(px, e) => {
            // The displacement comes between the prefix and the opcode.
            let z = match copy {
                Op::R8(r) if *r != 6 => *r,
                _ => 6,
            };
            ok(&[*px, 0xCB, disp(*e)?, base | z])
        }
        other => bad(format!(
            "{} cannot be rotated or bit-tested",
            other.describe()
        )),
    }
}

impl Op {
    pub fn describe(&self) -> String {
        match self {
            Op::None => "nothing".to_string(),
            Op::R8(i) => R8_NAMES[*i as usize].to_string(),
            Op::R8Half(px, i) => format!(
                "{}{}",
                if *px == 0xDD { "IX" } else { "IY" },
                if *i == 4 { "H" } else { "L" }
            ),
            Op::R16(r) => r.name().to_string(),
            Op::Cond(c) => COND[*c as usize].to_string(),
            Op::Imm(v) => format!("{}", v.0),
            Op::Mem(v) => format!("({})", v.0),
            Op::MemR16(r) => format!("({})", r.name()),
            Op::MemIdx(px, d) => format!("({}{:+})", if *px == 0xDD { "IX" } else { "IY" }, d.0),
            Op::PortC => "(C)".to_string(),
            Op::I => "I".to_string(),
            Op::R => "R".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The list that tells a label from an instruction and the encoder that knows the
    /// instructions are one set. The list lived in lib.rs with nothing checking it against the
    /// encoder, so an instruction added to one could be missing from the other.
    #[test]
    fn every_listed_mnemonic_is_one_the_encoder_knows() {
        for m in MNEMONICS {
            let e = encode(m, &Op::None, &Op::None, &Op::None, 0, false);
            assert!(
                !e.is_err_and(|e| e.message.starts_with("unknown instruction")),
                "{m}"
            );
        }
        let tables = ALU.iter().chain(&ROT);
        let named = BLOCK.iter().chain(&SIMPLE).map(|(n, _)| n);
        for name in tables.chain(named) {
            assert!(MNEMONICS.contains(name), "{name} is encoded but not listed");
        }
        assert!(is_mnemonic("ldir") && !is_mnemonic("DB") && !is_mnemonic("LOOP"));
    }

    /// The branches whose first operand is a condition: one rule for the pass, which decides
    /// what `RET C` means, and the highlighter, which colours it. Each wrote its own.
    #[test]
    fn a_condition_comes_first_only_on_a_branch() {
        for m in ["JP", "jr", "Call", "RET"] {
            assert!(takes_condition(m), "{m}");
        }
        for m in ["LD", "DJNZ", "RST", "PUSH"] {
            assert!(!takes_condition(m), "{m}");
        }
    }
}
