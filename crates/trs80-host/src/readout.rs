//! The register readout as the debuggers draw it: named groups of cells, what a screen reader
//! says for each, and which of them the last stop changed.
//!
//! The record itself is the core's, [`Registers`]. This is what the desktop window and both
//! phones draw from it: the grouping a Z80 programmer carries in their head, the pill labels, and
//! the highlight that lasts [`FLASH_MS`]. It lived in the core, which holds the machine and
//! nothing else, though only these front ends used it.
//!
//! Everything here is ASCII, as the core's rendering is: a string from here is drawn by the
//! desktop window and is not covered by its glyph test.

use serde::Serialize;
use trs80_core::{Registers, STACK_WORDS};

/// How long a value that changed at a stop stays lit, in milliseconds.
///
/// Long enough to still be there once the eye has travelled from the step button to the readout,
/// which is the "at least a second" it was asked for with room to spare, and short enough to be
/// gone before the next step is likely. One number, here, so the desktop and both phones hold it
/// for exactly the same time.
pub const FLASH_MS: u32 = 1500;

/// One value in the readout: a register, a flag, or a word of the stack.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct Cell {
    /// The same on every call, so a front end can match a cell to what [`Changes`] lit:
    /// `pc`, `af'`, `f.z`, `stack3`.
    pub key: &'static str,
    /// What the pill says: `PC`, `AF'`, `Z`. Empty for a word of the stack, which is a value and
    /// not a register.
    pub name: &'static str,
    /// What follows the pill: `7D03`. Empty for a flag, whose pill is lit when it is set instead.
    pub value: String,
    /// For a flag, whether it is set.
    pub set: Option<bool>,
}

impl Cell {
    /// What a screen reader says for this cell in `group`: a register its name and value, a
    /// flag set or clear, and a word of the stack, which has no name, its group. A front end
    /// adds ", changed" while it is lit. Built here once: the window and both phones each built
    /// it in their own language.
    pub fn spoken(&self, group: &str) -> String {
        match (self.name, self.set) {
            ("", _) => format!("{group} {}", self.value),
            (name, Some(on)) => format!("{name} {}", if on { "set" } else { "clear" }),
            (name, None) => format!("{name} {}", self.value),
        }
    }
}

/// Registers that belong together, as one row of the readout.
#[derive(Clone, PartialEq, Eq, Debug, Serialize)]
pub struct Group {
    pub title: &'static str,
    pub cells: Vec<Cell>,
}

/// A key for each word of [`Registers::stack`], sized by [`STACK_WORDS`] so the two cannot drift.
const STACK_KEYS: [&str; STACK_WORDS] = [
    "stack0", "stack1", "stack2", "stack3", "stack4", "stack5", "stack6", "stack7",
];

/// The readout as named groups of cells, for a front end that lays it out rather than prints
/// it.
///
/// The grouping is the one a Z80 programmer already carries in their head: where the program
/// is, the working pairs, the index registers, the flags one by one, the shadow set, the
/// interrupt state, and the top of the stack. The values are the hex [`text`](Registers::text)
/// prints, so the two can never disagree about a number.
pub fn groups(regs: &Registers) -> Vec<Group> {
    let word = |key, name, v: u16| Cell {
        key,
        name,
        value: format!("{v:04X}"),
        set: None,
    };
    let byte = |key, name, v: u8| Cell {
        key,
        name,
        value: format!("{v:02X}"),
        set: None,
    };
    let digit = |key, name, v: u8| Cell {
        key,
        name,
        value: format!("{v}"),
        set: None,
    };
    let flag = |key, name, on: bool| Cell {
        key,
        name,
        value: String::new(),
        set: Some(on),
    };
    let f = &regs.flags;
    vec![
        Group {
            title: "Program",
            cells: vec![word("pc", "PC", regs.pc), word("sp", "SP", regs.sp)],
        },
        Group {
            title: "Main",
            cells: vec![
                word("af", "AF", regs.af),
                word("bc", "BC", regs.bc),
                word("de", "DE", regs.de),
                word("hl", "HL", regs.hl),
            ],
        },
        Group {
            title: "Index",
            cells: vec![word("ix", "IX", regs.ix), word("iy", "IY", regs.iy)],
        },
        Group {
            title: "Flags",
            cells: vec![
                flag("f.s", "S", f.s),
                flag("f.z", "Z", f.z),
                flag("f.5", "5", f.f5),
                flag("f.h", "H", f.h),
                flag("f.3", "3", f.f3),
                flag("f.pv", "P/V", f.pv),
                flag("f.n", "N", f.n),
                flag("f.c", "C", f.c),
            ],
        },
        Group {
            title: "Shadow",
            cells: vec![
                word("af'", "AF'", regs.af_alt),
                word("bc'", "BC'", regs.bc_alt),
                word("de'", "DE'", regs.de_alt),
                word("hl'", "HL'", regs.hl_alt),
            ],
        },
        Group {
            title: "Interrupts",
            cells: vec![
                byte("i", "I", regs.i),
                byte("r", "R", regs.r),
                digit("im", "IM", regs.im),
                digit("iff1", "IFF1", regs.iff1 as u8),
                digit("iff2", "IFF2", regs.iff2 as u8),
                digit("halt", "HALT", regs.halted as u8),
            ],
        },
        Group {
            title: "Stack",
            cells: regs
                .stack
                .iter()
                .zip(STACK_KEYS)
                .map(|(&w, key)| Cell {
                    key,
                    name: "",
                    value: format!("{w:04X}"),
                    set: None,
                })
                .collect::<Vec<_>>(),
        },
    ]
}

/// What changed at the machine's last stop, against the stop before it.
///
/// Decided between stops and never while the machine runs. A running Z80 changes most of its
/// registers thousands of times a second, so a readout that lit every change would be lit all the
/// time and say nothing. What a person stepping through code wants is the other question: what did
/// that step — or that run to a breakpoint — change?
///
/// A stop is a paused reading whose registers differ from the last stop's. That catches a step, a
/// breakpoint, a pause, a Load, and a register or a stacked word changed by hand while paused, all
/// without a cycle count or a load counter; and a stop read again and again by a front end that
/// polls keeps the list it had.
///
/// It keeps no clock. Front ends time [`FLASH_MS`] themselves, from the moment
/// [`stop`](Self::stop) moves on.
#[derive(Clone, Debug, Default)]
pub struct Changes {
    /// The registers at the last stop.
    last: Option<Registers>,
    /// The cells that differed there from the stop before; empty while the machine runs.
    lit: Vec<&'static str>,
    /// How many stops have been seen, so a front end can tell a new one from the same one read
    /// again.
    stops: u64,
}

impl Changes {
    /// Take in a reading. Answers whether it was a new stop.
    pub fn see(&mut self, regs: &Registers, paused: bool) -> bool {
        if !paused {
            self.lit.clear();
            return false;
        }
        match &self.last {
            Some(last) if last == regs => false,
            Some(last) => {
                self.lit = differences(last, regs);
                self.last = Some(*regs);
                self.stops += 1;
                true
            }
            // The first stop has nothing before it to differ from.
            None => {
                self.last = Some(*regs);
                self.lit.clear();
                self.stops += 1;
                true
            }
        }
    }

    /// The keys of the cells that changed at this stop.
    pub fn changed(&self) -> &[&'static str] {
        &self.lit
    }

    /// Whether this cell changed at this stop.
    pub fn lit(&self, key: &str) -> bool {
        self.lit.contains(&key)
    }

    /// Which stop this is: moves on at every new stop and at no other time.
    pub fn stop(&self) -> u64 {
        self.stops
    }
}

/// The keys of every cell that reads differently in `now` than in `then`.
///
/// Never R. The refresh register counts every opcode fetch, so it differs at every step and would
/// be lit every time, which is the one thing a highlight must not be.
fn differences(then: &Registers, now: &Registers) -> Vec<&'static str> {
    let (then, now) = (groups(then), groups(now));
    then.iter()
        .zip(&now)
        .flat_map(|(a, b)| a.cells.iter().zip(&b.cells))
        .filter(|(a, b)| a != b && a.key != "r")
        .map(|(a, _)| a.key)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use trs80_core::{Machine, MachineConfig, Roms};

    fn machine() -> Machine {
        Machine::new(MachineConfig::base_16k(), Roms::embedded()).unwrap()
    }

    /// A cell says what it shows: a register its name and value, a flag set or clear, and a word
    /// of the stack, which has no name, its group. The window and both phones each built this in
    /// their own language.
    #[test]
    fn a_cell_says_what_it_shows() {
        let cell = |name, value: &str, set| Cell {
            key: "k",
            name,
            value: value.into(),
            set,
        };
        assert_eq!(cell("PC", "7D00", None).spoken("Program"), "PC 7D00");
        assert_eq!(cell("Z", "", Some(true)).spoken("Flags"), "Z set");
        assert_eq!(cell("C", "", Some(false)).spoken("Flags"), "C clear");
        assert_eq!(cell("", "1234", None).spoken("Stack"), "Stack 1234");
    }

    /// Every register appears once, under a key no other cell uses.
    #[test]
    fn every_register_is_in_one_group_under_a_key_of_its_own() {
        let groups = groups(&Registers::default());
        let titles: Vec<&str> = groups.iter().map(|g| g.title).collect();
        assert_eq!(
            titles,
            [
                "Program",
                "Main",
                "Index",
                "Flags",
                "Shadow",
                "Interrupts",
                "Stack"
            ]
        );
        let keys: Vec<&str> = groups
            .iter()
            .flat_map(|g| g.cells.iter().map(|c| c.key))
            .collect();
        // 2 + 4 + 2 + 8 flags + 4 shadow + 6 interrupt state + the stack window.
        assert_eq!(keys.len(), 26 + STACK_WORDS);
        let mut unique = keys.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), keys.len(), "a key used twice: {keys:?}");
    }

    /// Values read as the text readout prints them, and flags carry their state instead.
    #[test]
    fn values_are_the_hex_the_readout_prints() {
        let mut m = machine();
        m.cpu.pc = 0x03E3;
        m.cpu.i = 0x0F;
        m.cpu.im = 2;
        m.cpu.f = 0x41;
        let groups = groups(&Registers::of(&m));
        let cell = |key: &str| {
            groups
                .iter()
                .flat_map(|g| &g.cells)
                .find(|c| c.key == key)
                .unwrap_or_else(|| panic!("no cell {key}"))
                .clone()
        };
        assert_eq!(cell("pc").value, "03E3");
        assert_eq!(cell("pc").name, "PC");
        assert_eq!(cell("i").value, "0F", "eight bits, two digits");
        assert_eq!(cell("im").value, "2");
        assert_eq!(cell("f.z").set, Some(true), "F=41 has zero set");
        assert_eq!(cell("f.c").set, Some(true));
        assert_eq!(cell("f.s").set, Some(false));
        assert!(cell("f.z").value.is_empty(), "a flag's pill is its value");
        assert_eq!(cell("af'").name, "AF'");
        assert!(
            cell("stack0").name.is_empty(),
            "the stack is values, not registers"
        );
        // Nothing here may be anything but ASCII: the desktop draws it with fonts that do not
        // cover more, and no glyph test reaches this crate.
        for c in groups.iter().flat_map(|g| &g.cells) {
            assert!(c.name.is_ascii() && c.value.is_ascii(), "{c:?}");
        }
    }

    /// A step lights what the instruction changed, and nothing else — never R.
    #[test]
    fn a_step_lights_what_it_changed_and_never_r() {
        let mut m = machine();
        m.cpu.pc = 0x7D00;
        let mut seen = Changes::default();
        assert!(
            seen.see(&Registers::of(&m), true),
            "the first stop is a stop"
        );
        assert!(
            seen.changed().is_empty(),
            "with nothing before it to differ from"
        );

        // What `LD A,0` at 7D00 would leave: A cleared, the program counter on, R counted up.
        m.cpu.a = 0;
        m.cpu.pc = 0x7D02;
        m.cpu.r = m.cpu.r.wrapping_add(1);
        assert!(seen.see(&Registers::of(&m), true));
        let mut lit = seen.changed().to_vec();
        lit.sort_unstable();
        assert_eq!(lit, ["af", "pc"]);
        assert!(
            !seen.lit("r"),
            "R changes at every step and so says nothing"
        );
        assert!(!seen.lit("ix"));
    }

    /// A flag that flips lights both its pill and the AF it lives in.
    #[test]
    fn a_flag_lights_its_pill_and_af() {
        let mut m = machine();
        m.cpu.f = 0x00;
        let mut seen = Changes::default();
        seen.see(&Registers::of(&m), true);
        m.cpu.f = 0x40;
        seen.see(&Registers::of(&m), true);
        assert!(seen.lit("f.z"));
        assert!(seen.lit("af"));
        assert!(!seen.lit("f.c"));
    }

    /// Nothing is lit while the machine runs, and a stop after a run is compared with the stop
    /// before the run — not with whatever went past while it ran.
    #[test]
    fn running_lights_nothing_and_a_stop_compares_with_the_last_stop() {
        let mut m = machine();
        let mut seen = Changes::default();
        seen.see(&Registers::of(&m), true);
        let first = seen.stop();

        let b = m.cpu.b;
        m.cpu.b = b.wrapping_add(0x12);
        m.cpu.pc = 0x1000;
        assert!(!seen.see(&Registers::of(&m), false));
        assert!(seen.changed().is_empty(), "running");
        // A reading taken while running is not a stop to compare against.
        m.cpu.b = b;
        m.cpu.pc = 0x2000;
        seen.see(&Registers::of(&m), false);

        assert!(seen.see(&Registers::of(&m), true));
        assert!(seen.stop() > first);
        assert!(seen.lit("pc"));
        assert!(
            !seen.lit("bc"),
            "B moved and came back while running: unchanged stop to stop"
        );
    }

    /// A front end that polls reads one stop many times; it stays the same stop, lit the same way.
    #[test]
    fn a_stop_read_again_keeps_its_list() {
        let mut m = machine();
        let mut seen = Changes::default();
        seen.see(&Registers::of(&m), true);
        m.cpu.d = 0x34;
        assert!(seen.see(&Registers::of(&m), true));
        let stop = seen.stop();
        assert!(!seen.see(&Registers::of(&m), true), "the same stop again");
        assert!(!seen.see(&Registers::of(&m), true));
        assert_eq!(seen.stop(), stop);
        assert!(seen.lit("de"));
    }

    /// A stacked word poked while the machine is paused is a change, and is lit as one.
    #[test]
    fn a_word_changed_while_paused_is_lit() {
        let mut m = machine();
        m.cpu.sp = 0x7F00;
        let mut seen = Changes::default();
        seen.see(&Registers::of(&m), true);
        m.write_bytes(0x7F02, &[0xCD, 0xAB]);
        assert!(seen.see(&Registers::of(&m), true));
        assert_eq!(seen.changed(), ["stack1"]);
    }
}
