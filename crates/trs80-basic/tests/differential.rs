//! The tokenizer, checked against the ROM routine it reimplements.
//!
//! Each program is typed into a real machine through the real keyboard, and the
//! resulting `[TXTTAB, VARTAB)` image is compared byte for byte against what this
//! crate produces from the same text. That validates against CRUNCH itself, including
//! every edge case nobody thought to write a unit test for, and it is cheap because
//! the emulator is deterministic and runs unthrottled.
//!
//! The corpus is uppercase because a stock Model I keyboard cannot produce anything
//! else — the ROM's driver folds before CRUNCH ever sees a character, so a lowercase
//! source would be testing the keyboard rather than the tokenizer.

use trs80_basic::{detokenize_body, tokenize, Program, Tokens};
use trs80_core::keyboard::InputSource;
use trs80_core::{
    CellRect, Machine, MachineConfig, Roms, Stop, StopSet, TextEncoding, TypingTiming,
};

const TXTTAB: u16 = 0x40A4;
const VARTAB: u16 = 0x40F9;

fn wait_for(m: &mut Machine, needle: &str, ms: f64) {
    let stops = StopSet::new().with(Stop::ScreenContains {
        rect: CellRect::FULL,
        needle: needle.into(),
    });
    let out = m.run_until(&stops, m.cycles() + Machine::ms_to_cycles(ms));
    assert!(
        matches!(out.reason, trs80_core::StopReason::Condition(_)),
        "never saw {needle:?}. Screen:\n{}",
        m.text(CellRect::FULL, TextEncoding::Ascii, true)
    );
}

fn booted() -> Machine {
    let mut m = Machine::new(MachineConfig::base_16k(), Roms::embedded()).unwrap();
    wait_for(&mut m, "MEM SIZE", 2000.0);
    let until = m.type_text("\n", &TypingTiming::SAFE, InputSource::Agent);
    m.run_to_cycle(until);
    wait_for(&mut m, "READY", 2000.0);
    m
}

fn command(m: &mut Machine, line: &str) {
    let until = m.type_text(line, &TypingTiming::FAST, InputSource::Agent);
    m.run_to_cycle(until);
    let stops = StopSet::new().with(Stop::Idle {
        quiet_cycles: trs80_core::CYCLES_PER_FRAME * 8,
    });
    m.run_until(&stops, m.cycles() + Machine::ms_to_cycles(8_000.0));
}

fn image(m: &Machine) -> Vec<u8> {
    (m.read_u16(TXTTAB)..m.read_u16(VARTAB))
        .map(|a| m.peek(a))
        .collect()
}

/// Programs chosen to hit the parts of CRUNCH that are easy to get wrong.
const CORPUS: &[&str] = &[
    "10 PRINT\"HELLO\"",
    "10 ?\"SHORTHAND\"",
    "10 'AN APOSTROPHE COMMENT",
    "10 REM A PLAIN REMARK",
    "10 IF X>1 THEN 100 ELSE 200",
    "10 DATA END,FOR,NEXT",
    "10 DATA \"X:Y\",1,2",
    "10 FOR I=1 TO 10 STEP 2:NEXT I",
    "10 FOREST=1:PRINT FOREST",
    "10 A$=LEFT$(B$,3)+MID$(C$,2,4)",
    "10 PRINT TAB(10)\"X\";TAB(20)\"Y\"",
    "10 POKE 16526,0:X=USR(0)",
    "10 A=2^3:B=A*2/4-1",
    "10 GO TO 100",
    // GOTO is the only keyword CRUNCH looks through a blank for. GOSUB is the entry
    // right after it in the table, and TAB( the one a real program is most likely to
    // be written with a space before, so these two pin the gate from both sides.
    "10 GO SUB 100",
    "10 PRINT TAB (1)",
    "10 PRINT\"GOTO IS NOT A TOKEN HERE\"",
    "10 ON X GOSUB 100,200:RETURN",
    "10 DEFINT A-Z:DEFSTR S",
    "10 PRINT A;B,C:PRINT USING\"##.#\";D",
    "10 X=PEEK(15360):OUT 255,4",
    "10 PRINT STRING$(10,42):PRINT STR$(9)",
];

/// The core of the whole crate: our tokeniser must agree with the ROM's, byte for
/// byte, on every one of these.
#[test]
fn the_tokenizer_agrees_with_crunch() {
    let tokens = Tokens::from_rom(&Roms::embedded().system).expect("table in the ROM");
    let mut m = booted();

    for src in CORPUS {
        command(&mut m, "NEW\n");
        command(&mut m, &format!("{src}\n"));
        let from_rom = image(&m);

        let ours = tokenize(&format!("{src}\n"), &tokens)
            .unwrap_or_else(|e| panic!("{src:?} failed to tokenise: {e:?}"))
            .image_at(m.read_u16(TXTTAB));

        assert_eq!(
            ours, from_rom,
            "\n{src:?}\n  ours: {ours:02X?}\n  rom:  {from_rom:02X?}"
        );
    }
}

/// And the inverse: what we expand must match what LIST prints.
#[test]
fn the_detokenizer_agrees_with_list() {
    let tokens = Tokens::from_rom(&Roms::embedded().system).unwrap();
    let mut m = booted();

    for src in CORPUS {
        command(&mut m, "NEW\n");
        command(&mut m, &format!("{src}\n"));
        command(&mut m, "CLS:LIST\n");

        let screen = m.text(CellRect::FULL, TextEncoding::Ascii, true);
        let listed = screen
            .lines()
            .find(|l| l.trim_start().starts_with("10 "))
            .unwrap_or_else(|| panic!("no listing for {src:?} in:\n{screen}"))
            .trim();

        let program = Program::from_image(&image(&m)).unwrap();
        let ours = format!("10 {}", detokenize_body(&program.lines[0].body, &tokens));

        assert_eq!(ours, listed, "\nsource: {src:?}");
    }
}

/// A multi-line program, links and all.
#[test]
fn a_whole_program_matches() {
    let tokens = Tokens::from_rom(&Roms::embedded().system).unwrap();
    let src = "10 FOR I=1 TO 3\n20 PRINT I*I;\n30 NEXT I\n40 PRINT\n50 END\n";

    let mut m = booted();
    command(&mut m, "NEW\n");
    for line in src.lines() {
        command(&mut m, &format!("{line}\n"));
    }

    let from_rom = image(&m);
    let ours = tokenize(src, &tokens).unwrap().image_at(m.read_u16(TXTTAB));
    assert_eq!(ours, from_rom);

    // And the links really are what BASIC follows.
    command(&mut m, "RUN\n");
    let screen = m.text(CellRect::FULL, TextEncoding::Ascii, true);
    assert!(screen.contains("1"), "screen:\n{screen}");
    assert!(
        screen.contains('4') && screen.contains('9'),
        "screen:\n{screen}"
    );
}
