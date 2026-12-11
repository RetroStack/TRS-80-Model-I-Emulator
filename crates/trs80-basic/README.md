# trs80-basic

Level II BASIC tokeniser and detokeniser for the TRS-80 Model I.

Source text in, the tokenised image BASIC keeps in memory out, and back again. The state
machine was transcribed from the ROM — CRUNCH at `1BC0`–`1C8F` and LIST at
`2B8C`–`2BC4` — rather than from any published description of the format, because the
published descriptions get four things wrong:

| | |
|---|---|
| `'` is **three** bytes, `3A 93 FB` | a colon, a `REM` and the apostrophe token. LIST recognises it by backing up over all four characters of the `:REM` it has already printed |
| `?` tokenises to `PRINT` | so it is a legitimate input that does not survive a round trip unchanged |
| `DATA` is not fully literal | the quote and space tests come *before* the literal-mode test, so a `"` inside a `DATA` statement still opens a string |
| case folding is written back into the buffer | `abc=1` is stored as `ABC=1` — but not inside strings, `REM` or `DATA` |

## Using it

```rust
use trs80_basic::{detokenize, tokenize, Injection, Tokens};

let tokens = Tokens::level2();
let program = tokenize("10 PRINT\"HELLO\"\n20 GOTO 10\n", &tokens).unwrap();

let inj = Injection::prepare(&program, 0x42E9, 0x7FFF, 512).unwrap();
assert_eq!(inj.vartab(), 0x42E9 + inj.image.len() as u16);

assert_eq!(detokenize(&program, &tokens), "10 PRINT\"HELLO\"\n20 GOTO 10\n");
```

Writing that image into a machine is not the whole job. BASIC's own edit path runs
`CLEAR` at `1B5Dh`, which touches ten locations including the `DATA` pointer, the 26
default variable types, `FRETOP` and the stack pointer. `Injection` describes what a
caller has to fix up; the short version is to let the ROM do it by typing `NEW` first,
which costs four keystrokes against the 65 ms *per character* that typing the whole
program would.

## What is in it

| | |
|---|---|
| `tokenize` / `detokenize` | whole programs, text to `Program` and back |
| `tokenize_body` / `detokenize_body` | one line's worth — these two are CRUNCH and LIST |
| `Program` / `Line` | the parsed program, plus `image_at(txttab)` and `from_image` for the exact bytes `[TXTTAB, VARTAB)` holds |
| `Injection` / `prepare` | where the image goes, whether it fits, and the `VARTAB` that must follow it |
| `Tokens` | the keyword table: `level2()` compiled in, or `from_rom(&rom)` read out of a real image at `1650h` |
| `BasicError` | a missing or out-of-order line number, a body over 240 bytes, a truncated image |
| `fold`, `T_PRINT`, `T_REM`, `T_DATA`, … | the byte-level pieces, for callers that walk an image themselves |
| `TooBig` | a program that does not fit below BASIC's top of memory, `MEMSIZ`, with the room it needs for the stack and strings |
| `TXTTAB`, `VARTAB`, `ARYTAB`, `STREND`, `MEMSIZ`, `DEFAULT_TXTTAB` | where Level II keeps its pointers, and where a program starts on a stock machine |
| `MAX_LINE_BODY`, `MAX_LINE_NUMBER` | the longest line and the highest line number the ROM takes |

The types these name are public too; `cargo doc -p trs80-basic --open` lists every one.

`Tokens::from_rom` returns `None` unless a plausibility check passes, so a Level I or
patched ROM falls back to the built-in table rather than silently disagreeing with the
machine it is talking to.

## How it is checked

```sh
cargo test -p trs80-basic --release
```

Against CRUNCH itself, not against a specification. `tests/differential.rs` boots a real
machine with the real ROM, types each of a corpus of programs in through the emulated
keyboard, and compares `[TXTTAB, VARTAB)` byte for byte with what this crate produces
from the same text — then does the same for LIST in the other direction. That test found
a genuine gap on its first run. The unit tests cover the edge cases it implies, including
one that feeds all 256 byte values to the detokeniser to prove it cannot panic on
arbitrary RAM.

## Where it sits

No dependencies; `trs80-core` is a dev-dependency, for the differential test's machine.
Used by `trs80-agent` (the `trs80_file kind:bas` surface, which injects a program instead
of typing it) and `trs80-cli` (`trs80 basic`), and by `trs80-core` as a dev-dependency.

Part of [TRS-80 Model I](../../README.md).
