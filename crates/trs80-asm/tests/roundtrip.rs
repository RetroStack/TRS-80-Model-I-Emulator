//! The assembler, proved against the disassembler.
//!
//! The two are separate implementations of the same `x/y/z/p/q` arithmetic. What
//! establishes that they agree is not shared tables — the arithmetic is written twice
//! either way — but this: every reachable encoding is disassembled, the text is fed
//! back through the assembler, and the result must disassemble to the same text.
//!
//! # Why not `assemble(disassemble(b)) == b`
//!
//! Because it is false, and not through any bug. Any instruction can carry a
//! redundant `DD` or `FD` prefix; `NEG` has eight encodings, `RETN` seven, `IM 0`
//! four; `BIT n,(IX+d)` has eight because its low three bits are genuinely
//! don't-care. Asserting byte equality everywhere would mean maintaining a list of
//! exceptions by hand, which rots. So the properties are:
//!
//! - **Fixpoint** — `disassemble(assemble(text)) == text`, with no exceptions at all.
//! - **Canonicality** — where a text has several encodings, the assembler picks the
//!   shortest and then the numerically smallest. The equivalence classes are computed
//!   inside the test, so adding an undocumented form to the disassembler extends the
//!   test automatically rather than breaking it.

use std::collections::BTreeMap;
use trs80_asm::{assemble, Options};
use trs80_z80::disasm::disassemble;

const ORG: u16 = 0x4000;

fn dis(bytes: &[u8]) -> trs80_z80::disasm::Insn {
    disassemble(ORG, |a| {
        bytes
            .get(a.wrapping_sub(ORG) as usize)
            .copied()
            .unwrap_or(0)
    })
}

/// Assemble one instruction at `ORG`, returning its bytes.
fn asm(text: &str) -> Result<Vec<u8>, String> {
    let src = format!("        ORG {ORG:#06X}\n        {text}\n");
    match assemble(&src, Options::default()) {
        Ok(a) => Ok(a
            .image
            .segments
            .first()
            .map(|s| s.bytes.clone())
            .unwrap_or_default()),
        Err(e) => Err(format!("{}", e[0])),
    }
}

/// Every encoding the disassembler can reach, trimmed to its real length.
fn encodings() -> Vec<Vec<u8>> {
    // Operand fillers chosen for the edges of the hex renderer's leading-zero rule
    // (9F/A0 and 9FFF/A000) as well as the obvious extremes.
    const FILL: [[u8; 2]; 6] = [
        [0x00, 0x00],
        [0x01, 0x00],
        [0x7F, 0x00],
        [0x9F, 0x9F],
        [0xA0, 0xA0],
        [0xFF, 0xFF],
    ];
    let mut out = Vec::new();
    let mut push = |v: Vec<u8>| {
        let insn = dis(&v);
        out.push(v[..insn.len as usize].to_vec());
    };

    for f in FILL {
        for op in 0x00..=0xFFu8 {
            if !matches!(op, 0xCB | 0xED | 0xDD | 0xFD) {
                push(vec![op, f[0], f[1]]);
            }
            push(vec![0xED, op, f[0], f[1]]);
        }
    }
    for op in 0x00..=0xFFu8 {
        push(vec![0xCB, op]);
    }
    for px in [0xDDu8, 0xFD] {
        for f in FILL {
            for op in 0x00..=0xFFu8 {
                // Prefix chains are a separate case: the disassembler folds a whole
                // run and reports the total length, while the assembler emits one.
                // The fixpoint still holds for them, but they are not encodings any
                // assembler would choose.
                //
                // A prefixed *relative* branch is excluded for a stronger reason: the
                // prefix shifts the base the displacement is measured from, so
                // `DD 10 7F` and `10 7F` name different targets. It is a real
                // encoding a real Z80 executes, but no assembler can be asked to
                // produce it from a target address, and at the edge of the range the
                // target is simply not reachable without the prefix.
                let relative = matches!(op, 0x10 | 0x18 | 0x20 | 0x28 | 0x30 | 0x38);
                if !matches!(op, 0xDD | 0xFD | 0xCB) && !relative {
                    push(vec![px, op, f[0], f[1]]);
                }
            }
        }
        for d in [0x00u8, 0x02, 0x7F, 0x80, 0xFF] {
            for op in 0x00..=0xFFu8 {
                push(vec![px, 0xCB, d, op]);
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The property with no exceptions: whatever the assembler produces for a piece of
/// disassembly must disassemble back to exactly that text.
#[test]
fn assembling_disassembly_reproduces_the_instruction() {
    let mut checked = 0usize;
    let mut failures = Vec::new();

    for bytes in encodings() {
        let insn = dis(&bytes);
        let text = insn.text.clone();
        match asm(&text) {
            Ok(back) => {
                let again = dis(&back);
                if again.text != text {
                    failures.push(format!(
                        "{bytes:02X?} -> {text:?} -> {back:02X?} -> {:?}",
                        again.text
                    ));
                } else {
                    checked += 1;
                }
            }
            Err(e) => failures.push(format!("{bytes:02X?} -> {text:?} did not assemble: {e}")),
        }
    }

    assert!(
        failures.is_empty(),
        "{} of {} encodings failed:\n{}",
        failures.len(),
        checked + failures.len(),
        failures
            .iter()
            .take(25)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(checked > 3000, "only {checked} encodings were exercised");
}

/// Where a text has more than one encoding, the assembler must choose the shortest
/// and then the numerically smallest.
#[test]
fn ambiguous_instructions_get_their_canonical_encoding() {
    // Build the equivalence classes from the disassembler itself, so this test needs
    // no hand-maintained list.
    let mut classes: BTreeMap<String, Vec<Vec<u8>>> = BTreeMap::new();
    for bytes in encodings() {
        classes.entry(dis(&bytes).text).or_default().push(bytes);
    }

    let mut ambiguous = 0usize;
    for (text, mut forms) in classes {
        // `BIT n,(IX+d)` is the one place where smallest-numerically is the wrong
        // rule. Its low three bits are genuinely don't-care — there is no
        // register-copy side effect to name — so all eight encodings decode
        // identically, but the documented instruction is the one with z=6, and that
        // is what every other assembler emits.
        if text.starts_with("BIT ") {
            forms.retain(|f| f.len() != 4 || f[3] & 7 == 6);
        }
        forms.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
        forms.dedup();
        let canonical = &forms[0];
        let got = asm(&text).unwrap_or_else(|e| panic!("{text:?}: {e}"));
        if forms.len() > 1 {
            ambiguous += 1;
        }
        assert_eq!(
            &got,
            canonical,
            "{text:?} has {} encodings; expected the canonical {canonical:02X?}",
            forms.len()
        );
    }
    // NEG, RETN, IM, NOP, LD (nn),HL, BIT n,(IX+d) and every redundantly prefixed
    // instruction land here.
    assert!(ambiguous > 100, "only {ambiguous} ambiguous texts found");
}

/// The whole 12K Level II ROM, disassembled linearly and fed back through the
/// assembler. Real instruction mixes, real hex formatting, thousands of `JR` and
/// `DJNZ` targets, and the `DEFB 0EDh,xx` fallback across the string tables.
#[test]
fn the_rom_survives_a_round_trip() {
    let rom = trs80_core::Roms::embedded().system;
    let mut pc = 0u16;
    let mut count = 0usize;
    let mut failures = Vec::new();

    while (pc as usize) < rom.len() {
        let insn = disassemble(pc, |a| rom.get(a as usize).copied().unwrap_or(0));
        let src = format!("        ORG {pc:#06X}\n        {}\n", insn.text);
        match assemble(&src, Options::default()) {
            Ok(a) => {
                let bytes = a
                    .image
                    .segments
                    .first()
                    .map(|s| s.bytes.clone())
                    .unwrap_or_default();
                let again = disassemble(pc, |x| {
                    bytes.get(x.wrapping_sub(pc) as usize).copied().unwrap_or(0)
                });
                if again.text != insn.text {
                    failures.push(format!("{pc:04X}: {:?} -> {:?}", insn.text, again.text));
                }
            }
            Err(e) => failures.push(format!("{pc:04X}: {:?} -> {}", insn.text, e[0])),
        }
        count += 1;
        pc = pc.wrapping_add(insn.len.max(1) as u16);
        if pc == 0 {
            break;
        }
    }

    assert!(count > 4000, "only {count} instructions decoded");
    assert!(
        failures.is_empty(),
        "{} of {count} ROM instructions failed:\n{}",
        failures.len(),
        failures
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

/// A prefix chain decodes as one instruction but assembles as one prefix. The
/// fixpoint still has to hold.
#[test]
fn redundant_prefix_chains_still_reach_a_fixpoint() {
    for chain in [
        vec![0xDD, 0xDD, 0x00],
        vec![0xDD, 0xFD, 0x7E, 0x05],
        vec![0xFD, 0xDD, 0xE5],
        vec![0xDD, 0xDD, 0xDD, 0x23],
    ] {
        let text = dis(&chain).text;
        let back = asm(&text).unwrap_or_else(|e| panic!("{text:?}: {e}"));
        assert_eq!(dis(&back).text, text, "chain {chain:02X?}");
    }
}
