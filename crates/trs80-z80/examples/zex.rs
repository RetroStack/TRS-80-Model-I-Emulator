//! Runs Frank Cringle's `zexdoc`/`zexall` instruction exercisers.
//!
//! These are CP/M `.com` binaries that compute a CRC over the machine state after
//! every addressing-mode variant of every instruction and compare it against a known
//! good value taken from real silicon. `zexall` includes the undocumented X and Y
//! flag bits, which is exactly the part no amount of reading the datasheet will get
//! right.
//!
//! Usage:
//!
//! ```text
//! cargo run --release -p trs80-z80 --example zex -- tests/fixtures/zexdoc.com
//! ```
//!
//! The harness provides the two CP/M BDOS calls the exercisers use — print character
//! (C=2) and print `$`-terminated string (C=9) — by planting a `RET` at 0x0005 and
//! intercepting it.

use std::io::Write;
use trs80_z80::{Bus, Cpu};

struct Cpm {
    mem: Vec<u8>,
    out: String,
}

impl Bus for Cpm {
    fn read(&mut self, addr: u16) -> u8 {
        self.mem[addr as usize]
    }
    fn write(&mut self, addr: u16, val: u8) {
        self.mem[addr as usize] = val;
    }
    fn io_read(&mut self, _port: u16) -> u8 {
        0xFF
    }
    fn io_write(&mut self, _port: u16, _val: u8) {}
}

fn main() {
    let path = std::env::args().nth(1).unwrap_or_else(|| {
        eprintln!("usage: zex <path-to-zexdoc.com-or-zexall.com>");
        std::process::exit(2);
    });
    let image = match std::fs::read(&path) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("cannot read {path}: {e}");
            std::process::exit(2);
        }
    };

    let mut bus = Cpm {
        mem: vec![0; 0x10000],
        out: String::new(),
    };
    bus.mem[0x0100..0x0100 + image.len()].copy_from_slice(&image);
    // BDOS entry: a bare RET, which the run loop below intercepts before executing.
    bus.mem[0x0005] = 0xC9;
    // Warm-boot vector: jump to 0, which the exerciser uses to signal completion.
    bus.mem[0x0000] = 0xC3;
    bus.mem[0x0001] = 0x00;
    bus.mem[0x0002] = 0x00;

    let mut cpu = Cpu::new();
    cpu.reset();
    cpu.pc = 0x0100;
    cpu.sp = 0xF000;

    let start = std::time::Instant::now();
    loop {
        match cpu.pc {
            // Let the planted RET at 0x0005 execute normally after servicing the
            // call, so the stack stays exactly as the exerciser expects.
            0x0005 => {
                bdos(&mut cpu, &mut bus);
                cpu.step(&mut bus);
            }
            0x0000 => break,
            _ => {
                cpu.step(&mut bus);
            }
        }
    }

    let elapsed = start.elapsed();
    let mhz = cpu.cycles as f64 / elapsed.as_secs_f64() / 1e6;
    println!(
        "\n{} T-states in {:.2}s ({:.0} MHz emulated, {:.0}x a Model I)",
        cpu.cycles,
        elapsed.as_secs_f64(),
        mhz,
        mhz * 1e6 / 1_774_080.0
    );

    let failures = bus.out.matches("ERROR").count();
    if failures > 0 {
        eprintln!("FAILED: {failures} test(s) reported ERROR");
        std::process::exit(1);
    }
    println!("all tests OK");
}

/// The two BDOS functions the exercisers use.
fn bdos(cpu: &mut Cpu, bus: &mut Cpm) {
    match cpu.c {
        2 => emit(bus, cpu.e as char),
        9 => {
            let mut addr = cpu.de();
            loop {
                let ch = bus.mem[addr as usize];
                if ch == b'$' {
                    break;
                }
                emit(bus, ch as char);
                addr = addr.wrapping_add(1);
            }
        }
        _ => {}
    }
}

fn emit(bus: &mut Cpm, ch: char) {
    bus.out.push(ch);
    print!("{ch}");
    let _ = std::io::stdout().flush();
}
