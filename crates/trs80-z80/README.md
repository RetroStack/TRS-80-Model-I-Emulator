# trs80-z80

Cycle-counted Zilog Z80 CPU emulation, including undocumented opcodes and flags.

The processor on its own, with nothing of the TRS-80 in it. The crate is `no_std`, has
no required dependencies (`serde` is optional), and reaches memory and ports only through a
`Bus` trait the caller implements — so the same core runs inside the emulator, inside the assembler's
round-trip proof and inside two conformance harnesses without any of them knowing about
the others.

Timing is **instruction-granular, not M-cycle-granular**. `Cpu::step` executes one whole
instruction, prefix chains included, and returns what it cost in T-states. That is a
deliberate choice for a machine with no memory contention, no wait states and no
beam-racing video: nothing here can observe where inside an instruction a bus cycle
falls, and the choice keeps a per-cycle callback out of the hot loop entirely.

## Using it

```rust
use trs80_z80::{Bus, Cpu};

struct Ram([u8; 65536]);

impl Bus for Ram {
    fn read(&mut self, addr: u16) -> u8 { self.0[addr as usize] }
    fn write(&mut self, addr: u16, val: u8) { self.0[addr as usize] = val; }
    fn io_read(&mut self, _port: u16) -> u8 { 0xFF }
    fn io_write(&mut self, _port: u16, _val: u8) {}
}

let mut bus = Ram([0; 65536]);
bus.0[..3].copy_from_slice(&[0x21, 0x00, 0x3C]);   // LD HL,3C00h

let mut cpu = Cpu::new();
cpu.reset();
assert_eq!(cpu.step(&mut bus), 10);                // T-states, not instructions
assert_eq!(cpu.hl(), 0x3C00);
```

Every bus method takes `&mut self`, so an implementation is free to count accesses, trip
breakpoints or mark video memory dirty on the way past.

## What is in it

| | |
|---|---|
| `Cpu` | every register public, including the shadow set, `WZ`/MEMPTR, `Q` and a free-running `cycles` counter |
| `Cpu::step` | one instruction; returns its T-states |
| `Cpu::irq` / `Cpu::nmi` | offer an interrupt; `irq` returns 0 if it was refused. On this machine the NMI is the RESET button |
| `Cpu::new` / `Cpu::reset` | power-on state, and the reset that clears only `PC`, `I`, `R`, `IFF1/2` and `IM` of the visible registers — as the real chip does — and brings it out of `HALT` |
| `Bus` | `read`, `write`, `io_read`, `io_write`, and `irq_vector`, which defaults to `FF` because nothing drives the Model I's bus during an acknowledge |
| `Index` | which 16-bit register the instruction being decoded means by "HL" — `Hl`, `Ix` or `Iy` |
| `CF NF PF XF HF YF ZF SF` | flag bits, undocumented `X` and `Y` included |
| `disasm::disassemble` | one instruction at an address, from a side-effect-free reader, returning `Insn { len, text, target, ends_block }` |

Disassembly is rendered in trailing-`h` TRS-80 style (`LD   HL,3C00h`), so it can be
pasted back into an assembler.

## How it is checked

Two independent suites, neither of them written here:

```sh
cargo test -p trs80-z80 --release          # SingleStepTests/z80
cargo run --release -p trs80-z80 --example zex -- tests/fixtures/zexall.com
```

`tests/single_step.rs` replays the SingleStepTests/z80 vectors, which pin the whole
machine state *and* the exact T-state count for every instruction. Its fixtures are about
1.5 GB and are not in the repository, so without them the test reports what it skipped and
passes — CI fetches them and sets `Z80_STRICT=1`, which turns that skip into a failure.
`examples/zex.rs` runs Frank Cringle's ZEXDOC/ZEXALL exercisers, which CRC the machine
state after every addressing-mode variant of every instruction against values taken from
real silicon, undocumented flag bits included. It is run by hand, not by CI. The root
README has the counts for both.

`crates/trs80-asm/tests/roundtrip.rs` leans on this crate from the other side: the
disassembler is a second, independent implementation of the same decode, which is what
makes the assembler's fixpoint proof worth anything.

## Features

`serde` — derives `Serialize`/`Deserialize` on `Cpu`, and nothing else. Off by default;
`trs80-core` turns it on so a snapshot can carry the CPU.

## Where it sits

No dependencies at all (`serde` is optional). Used by `trs80-core`, and by `trs80-asm`
as a dev-dependency only — the assembler does not link a CPU, it only tests against one.

Part of [TRS-80 Model I](../../README.md).
