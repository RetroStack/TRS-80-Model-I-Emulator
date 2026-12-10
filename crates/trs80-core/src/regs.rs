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
    pub value: alloc::string::String,
    /// For a flag, whether it is set.
    pub set: Option<bool>,
}

impl Cell {
    /// What a screen reader says for this cell in `group`: a register its name and value, a
    /// flag set or clear, and a word of the stack, which has no name, its group. A front end
    /// adds ", changed" while it is lit. Built here once: the window and both phones each built
    /// it in their own language.
    pub fn spoken(&self, group: &str) -> alloc::string::String {
        use alloc::format;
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
    pub cells: alloc::vec::Vec<Cell>,
}

/// A key for each word of [`Registers::stack`], sized by [`STACK_WORDS`] so the two cannot drift.
const STACK_KEYS: [&str; STACK_WORDS] = [
    "stack0", "stack1", "stack2", "stack3", "stack4", "stack5", "stack6", "stack7",
];

impl Registers {
    /// The readout as named groups of cells, for a front end that lays it out rather than prints
    /// it.
    ///
    /// The grouping is the one a Z80 programmer already carries in their head: where the program
    /// is, the working pairs, the index registers, the flags one by one, the shadow set, the
    /// interrupt state, and the top of the stack. The values are the hex [`text`](Self::text)
    /// prints, so the two can never disagree about a number.
    pub fn groups(&self) -> alloc::vec::Vec<Group> {
        use alloc::{format, string::String, vec, vec::Vec};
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
        let f = &self.flags;
        vec![
            Group {
                title: "Program",
                cells: vec![word("pc", "PC", self.pc), word("sp", "SP", self.sp)],
            },
            Group {
                title: "Main",
                cells: vec![
                    word("af", "AF", self.af),
                    word("bc", "BC", self.bc),
                    word("de", "DE", self.de),
                    word("hl", "HL", self.hl),
                ],
            },
            Group {
                title: "Index",
                cells: vec![word("ix", "IX", self.ix), word("iy", "IY", self.iy)],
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
                    word("af'", "AF'", self.af_alt),
                    word("bc'", "BC'", self.bc_alt),
                    word("de'", "DE'", self.de_alt),
                    word("hl'", "HL'", self.hl_alt),
                ],
            },
            Group {
                title: "Interrupts",
                cells: vec![
                    byte("i", "I", self.i),
                    byte("r", "R", self.r),
                    digit("im", "IM", self.im),
                    digit("iff1", "IFF1", self.iff1 as u8),
                    digit("iff2", "IFF2", self.iff2 as u8),
                    digit("halt", "HALT", self.halted as u8),
                ],
            },
            Group {
                title: "Stack",
                cells: self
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
    lit: alloc::vec::Vec<&'static str>,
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
fn differences(then: &Registers, now: &Registers) -> alloc::vec::Vec<&'static str> {
    let (then, now) = (then.groups(), now.groups());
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
    /// Every register appears once, under a key no other cell uses.
    #[test]
    fn every_register_is_in_one_group_under_a_key_of_its_own() {
        let groups = Registers::default().groups();
        let titles: alloc::vec::Vec<&str> = groups.iter().map(|g| g.title).collect();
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
        let keys: alloc::vec::Vec<&str> = groups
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
        let groups = Registers::of(&m).groups();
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
