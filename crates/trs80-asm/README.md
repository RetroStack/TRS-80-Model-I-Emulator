# trs80-asm

A Z80 assembler for the TRS-80 Model I, covering the undocumented instruction set.

Text in, bytes and a listing out. It knows nothing about the machine — no memory map, no
ROM, no filesystem — so the same crate serves `trs80 asm`, the agent's
`trs80_file kind:asm` surface, and its own proof against the disassembler.

**Both syntaxes, no dialect switch.** EDTASM and modern (z80asm/zmac) sources assemble
without being told which is which, and the two genuine ambiguities resolve from context,
so a file that mixes them — which is what happens when half the source came off a 1980
listing — still produces the right bytes.

**Two passes, and no relaxation.** An instruction's length is a pure function of its
syntactic form, so pass one knows every address exactly without knowing any symbol's
value. Nothing is ever relaxed: a `JR` out of range is an error naming the actual
distance, not a silent promotion to `JP`. One source line is always one instruction of
the size the listing shows, which is what makes a listing worth reading.

## Using it

```rust
use trs80_asm::{assemble, Options};
let a = assemble("        ORG 7D00h\nSTART:  LD HL,3C00h\n        LD (HL),'A'\n        RET\n        END START\n",
                 Options::default()).unwrap();
assert_eq!(a.image.segments[0].bytes, vec![0x21, 0x00, 0x3C, 0x36, 0x41, 0xC9]);
assert_eq!(a.image.entry, Some(0x7D00));
```

From the command line, where the same thing has somewhere to go:

```sh
trs80 asm demo.asm --run                 # assemble into a machine, call it, show registers
trs80 asm demo.asm --symbols -           # symbol table to stdout, nothing written
```

## What is in it

| | |
|---|---|
| `assemble` | the whole job: source and `Options` in, `Assembly` or a list of `Diagnostic`s out |
| `Options` | the origin to use when the source has no `ORG` (default `7D00h`), and an optional `INCLUDE` resolver — a closure, so this crate never has to name a filesystem |
| `Assembly` | `image`, `symbols`, the `listing` text, and any warnings |
| `Image` / `Segment` | the assembled bytes by origin, plus the `END` entry point |
| `Symbol` | name, value, reference count, and whether it is an address |
| `Diagnostic` / `Severity` | line, message and the source line it came from, with the column and length of the token it is about when there is one; for a line from an `INCLUDE`d file, that file's name and its own line number |
| `out::raw` | one flat image, gaps filled with a byte you choose |
| `out::cmd` | a `/CMD` disk command file |
| `out::symbol_table` | the symbol listing, as `trs80 asm --symbols` prints it |
| `lex`, `inst`, `expr` | the pieces, public because the round-trip test drives them directly |
| `out::read_cmd` | a `/CMD` file read back into its segments and entry point |
| `NO_ENTRY_HINT` | the one sentence that says a program needs an `END` naming its entry |
| `hl` | the editor's highlighter: a line classified into spans, which the window and both phones colour |

The types these name are public too; `cargo doc -p trs80-asm --open` lists every one.

Directives: `ORG`, `EQU`, `DB`/`DEFB`, `DM`/`DEFM`, `DW`/`DEFW`, `DS`/`DEFS`, `END`,
`ALIGN`, `INCLUDE`, with a leading `.` accepted on any of them; `TITLE`, `PAGE`,
`SUBTTL`, `PSECT`, `NAME`, `LIST` and `NOLIST` are accepted and ignored.

Deliberately absent: macros, conditional assembly, `DEFL`, `.PHASE`, relocatable output
and Intel 8080 mnemonics. Macros in particular would need an expansion phase larger than
the rest of the crate, and anything generating source for this assembler can expand its
own repetition.

This crate writes raw images and `/CMD` files. `.cas`, `.wav` and `.cpt` come from
`trs80-cli` layering `trs80-tape`'s SYSTEM framing on top, so the record layout exists in
exactly one place.

## How it is checked

```sh
cargo test -p trs80-asm --release
```

`tests/roundtrip.rs` proves the assembler against `trs80_z80::disasm`, which is a
separate implementation of the same opcode arithmetic. Every reachable encoding is
disassembled, the text is fed back through the assembler, and the result must
disassemble to the same text — a fixpoint, over the whole instruction set and then over
every instruction in the Level II ROM. Byte equality would be the wrong property, since
`NEG` has eight encodings and any instruction can carry a redundant prefix, so the test
computes the ambiguity classes from the disassembler itself rather than listing them by
hand.

## Where it sits

No dependencies. `trs80-z80` and `trs80-core` are dev-dependencies, for the round-trip
proof and its ROM. Used by `trs80-agent`, `trs80-cli` (`trs80 asm`), `trs80-gui` (the editor),
`trs80-retrostore` (the `/CMD` reader) and `trs80-mobile`.

Part of [TRS-80 Model I](../../README.md).
