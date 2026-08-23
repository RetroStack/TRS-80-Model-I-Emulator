//! Runs the SingleStepTests/z80 vectors: roughly 1.5 million single-instruction
//! cases covering every opcode including the undocumented ones, each with a full
//! before/after register and memory state plus an exact T-state count.
//!
//! This is the suite that pins timing. ZEXALL validates results and flags but is
//! blind to how long anything takes, and this machine derives its 40 Hz interrupt,
//! its cassette bit cells and its keyboard debounce from the cycle counter.
//!
//! The fixtures are about 1 GB and are not in the repository. Fetch them with:
//!
//! ```text
//! git clone --depth 1 --filter=blob:none --sparse \
//!     https://github.com/SingleStepTests/z80.git tests/fixtures/z80-single-step
//! cd tests/fixtures/z80-single-step && git sparse-checkout set v1
//! ```
//!
//! Without them the test reports what it skipped and passes, so a fresh clone still
//! builds and tests green. Set `Z80_STRICT` to turn that skip into a failure, which
//! is what CI does — otherwise a green run means nothing at all here.

use std::path::{Path, PathBuf};
use trs80_z80::{Bus, Cpu};

use serde::Deserialize;

#[derive(Deserialize)]
struct Case {
    name: String,
    initial: State,
    #[serde(rename = "final")]
    final_: State,
    /// One entry per T-state: `[address, data, flags]`. The count is the
    /// instruction's total cost, and the data column is where the expected result of
    /// each `IN` lives.
    cycles: Vec<Cycle>,
}

#[derive(Deserialize)]
struct Cycle(serde::de::IgnoredAny, Option<u8>, String);

/// Pull out, in order, the byte each `IN` in this instruction is expected to read.
///
/// The suite does not define an I/O map; it records what the device put on the bus.
/// An I/O read is marked `r--i` on the cycle where the request goes out, and the data
/// appears on a following cycle, so we scan forward for the first sampled value.
fn expected_io_reads(cycles: &[Cycle]) -> Vec<u8> {
    let mut out = Vec::new();
    for (i, c) in cycles.iter().enumerate() {
        if c.2.contains('i') && c.2.contains('r') {
            if let Some(v) = cycles[i + 1..].iter().find_map(|n| n.1) {
                out.push(v);
            }
        }
    }
    out
}

#[derive(Deserialize)]
struct State {
    pc: u16,
    sp: u16,
    a: u8,
    b: u8,
    c: u8,
    d: u8,
    e: u8,
    f: u8,
    h: u8,
    l: u8,
    i: u8,
    r: u8,
    /// The one-instruction interrupt deferral armed by `EI`.
    #[serde(default)]
    ei: u8,
    wz: u16,
    ix: u16,
    iy: u16,
    af_: u16,
    bc_: u16,
    de_: u16,
    hl_: u16,
    im: u8,
    q: u8,
    iff1: u8,
    iff2: u8,
    ram: Vec<(u16, u8)>,
}

struct FlatBus {
    mem: Vec<u8>,
    /// Values the next `IN` instructions should observe, consumed front to back.
    io_reads: std::collections::VecDeque<u8>,
}

impl Bus for FlatBus {
    fn read(&mut self, addr: u16) -> u8 {
        self.mem[addr as usize]
    }
    fn write(&mut self, addr: u16, val: u8) {
        self.mem[addr as usize] = val;
    }
    fn io_read(&mut self, _port: u16) -> u8 {
        self.io_reads.pop_front().unwrap_or(0xFF)
    }
    fn io_write(&mut self, _port: u16, _val: u8) {}
}

fn load(cpu: &mut Cpu, bus: &mut FlatBus, s: &State) {
    cpu.pc = s.pc;
    cpu.sp = s.sp;
    cpu.a = s.a;
    cpu.f = s.f;
    cpu.b = s.b;
    cpu.c = s.c;
    cpu.d = s.d;
    cpu.e = s.e;
    cpu.h = s.h;
    cpu.l = s.l;
    cpu.i = s.i;
    cpu.r = s.r;
    cpu.wz = s.wz;
    cpu.ix = s.ix;
    cpu.iy = s.iy;
    cpu.a2 = (s.af_ >> 8) as u8;
    cpu.f2 = s.af_ as u8;
    cpu.b2 = (s.bc_ >> 8) as u8;
    cpu.c2 = s.bc_ as u8;
    cpu.d2 = (s.de_ >> 8) as u8;
    cpu.e2 = s.de_ as u8;
    cpu.h2 = (s.hl_ >> 8) as u8;
    cpu.l2 = s.hl_ as u8;
    cpu.im = s.im;
    cpu.q = s.q;
    cpu.iff1 = s.iff1 != 0;
    cpu.iff2 = s.iff2 != 0;
    cpu.ei_pending = s.ei != 0;
    cpu.halted = false;
    cpu.cycles = 0;
    for &(addr, val) in &s.ram {
        bus.mem[addr as usize] = val;
    }
}

/// Collect the mismatches between the emulated state and the expected one, so a
/// failure report names every wrong field at once rather than the first.
fn diff(cpu: &Cpu, bus: &FlatBus, s: &State, took: u32, expected_cycles: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut chk = |name: &str, got: u64, want: u64| {
        if got != want {
            out.push(format!("{name}: got {got:#X}, want {want:#X}"));
        }
    };
    chk("pc", cpu.pc as u64, s.pc as u64);
    chk("sp", cpu.sp as u64, s.sp as u64);
    chk("a", cpu.a as u64, s.a as u64);
    chk("f", cpu.f as u64, s.f as u64);
    chk("b", cpu.b as u64, s.b as u64);
    chk("c", cpu.c as u64, s.c as u64);
    chk("d", cpu.d as u64, s.d as u64);
    chk("e", cpu.e as u64, s.e as u64);
    chk("h", cpu.h as u64, s.h as u64);
    chk("l", cpu.l as u64, s.l as u64);
    chk("i", cpu.i as u64, s.i as u64);
    chk("r", cpu.r as u64, s.r as u64);
    chk("wz", cpu.wz as u64, s.wz as u64);
    chk("ix", cpu.ix as u64, s.ix as u64);
    chk("iy", cpu.iy as u64, s.iy as u64);
    chk(
        "af'",
        u16::from_be_bytes([cpu.a2, cpu.f2]) as u64,
        s.af_ as u64,
    );
    chk(
        "bc'",
        u16::from_be_bytes([cpu.b2, cpu.c2]) as u64,
        s.bc_ as u64,
    );
    chk(
        "de'",
        u16::from_be_bytes([cpu.d2, cpu.e2]) as u64,
        s.de_ as u64,
    );
    chk(
        "hl'",
        u16::from_be_bytes([cpu.h2, cpu.l2]) as u64,
        s.hl_ as u64,
    );
    chk("im", cpu.im as u64, s.im as u64);
    chk("q", cpu.q as u64, s.q as u64);
    chk("iff1", cpu.iff1 as u64, s.iff1 as u64);
    chk("iff2", cpu.iff2 as u64, s.iff2 as u64);
    chk("ei_pending", cpu.ei_pending as u64, (s.ei != 0) as u64);
    chk("cycles", took as u64, expected_cycles as u64);
    for &(addr, val) in &s.ram {
        if bus.mem[addr as usize] != val {
            out.push(format!(
                "ram[{addr:#06X}]: got {:#04X}, want {val:#04X}",
                bus.mem[addr as usize]
            ));
        }
    }
    out
}

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .unwrap_or(Path::new("."))
        .join("tests/fixtures/z80-single-step/v1")
}

fn fixture_dir() -> Option<PathBuf> {
    let dir = fixture_root();
    dir.is_dir().then_some(dir)
}

#[test]
fn single_step_vectors() {
    let Some(dir) = fixture_dir() else {
        // Skipping quietly is right for a fresh clone and wrong for CI: a green run
        // that never executed a single vector reads exactly like one that executed
        // 1.5 million of them. Anywhere the guarantee is actually wanted, set
        // Z80_STRICT and a missing fixture is a failure rather than a shrug.
        assert!(
            std::env::var_os("Z80_STRICT").is_none(),
            "Z80_STRICT is set but the SingleStepTests fixtures are not present at \
             {}. See the module docs in this file for the clone command.",
            fixture_root().display()
        );
        eprintln!(
            "SKIPPED: SingleStepTests fixtures not present.\n\
             See the module docs in this file for the one-line clone command."
        );
        return;
    };

    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("read fixture dir")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "fixture dir {dir:?} is empty");

    // `Z80_TESTS=cb,dd` narrows the run to opcode files with those prefixes, which
    // makes iterating on one instruction group fast.
    let filter = std::env::var("Z80_TESTS").ok();
    if let Some(f) = &filter {
        let pats: Vec<&str> = f.split(',').map(str::trim).collect();
        files.retain(|p| {
            let name = p.file_name().unwrap().to_string_lossy().to_lowercase();
            pats.iter().any(|pat| name.starts_with(&pat.to_lowercase()))
        });
    }

    let mut bus = FlatBus {
        mem: vec![0; 0x10000],
        io_reads: Default::default(),
    };
    let mut cpu = Cpu::new();
    let mut total = 0usize;
    let mut failed = 0usize;
    let mut failing_files: Vec<String> = Vec::new();

    for path in &files {
        let text = std::fs::read_to_string(path).expect("read fixture");
        let cases: Vec<Case> =
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()));

        let mut file_failures = 0usize;
        for case in &cases {
            // Each case specifies only the bytes it cares about; clearing the rest
            // keeps one case from leaking state into the next.
            bus.mem.fill(0);
            bus.io_reads = expected_io_reads(&case.cycles).into();
            load(&mut cpu, &mut bus, &case.initial);
            let took = cpu.step(&mut bus);
            total += 1;

            let problems = diff(&cpu, &bus, &case.final_, took, case.cycles.len());
            if !problems.is_empty() {
                failed += 1;
                file_failures += 1;
                if file_failures <= 3 {
                    eprintln!("FAIL {}: {}", case.name, problems.join("; "));
                }
            }
        }
        if file_failures > 0 {
            failing_files.push(format!(
                "{} ({file_failures}/{} cases)",
                path.file_stem().unwrap().to_string_lossy(),
                cases.len()
            ));
        }
    }

    println!("ran {total} vectors across {} opcode files", files.len());
    assert_eq!(
        failed,
        0,
        "{failed} of {total} vectors failed; opcodes: {}",
        failing_files.join(", ")
    );
}
