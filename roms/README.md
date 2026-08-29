# ROM images

## What is here

| File | Size | What it is |
|---|---|---|
| `rom_a_8.bin` | 64K | RetroStack eight-option replacement ROM, device A. Eight 8K slots. |
| `rom_b_8.bin` | 64K | The same device's ROM B. |
| `rom_a_L2_v13.bin` | 8K | Level II v1.3 ROM A on its own. Byte-identical to slot 5 of `rom_a_8.bin`. |
| `rom_b_L2_v13.bin` | 8K | Level II v1.3 ROM B. Byte-identical to slot 5 of `rom_b_8.bin`. |
| `slots/` | 16 × 8K | The two bundles split one file per variant. Generated — see below. |
| `character_set_*.bin` | 1K each | Character generators, by the option-select value on the device. |

`Roms::embedded()` builds from the two standalone v1.3 files. `Roms::embedded_set(set, …)`
indexes the bundles by slot. Both routes reach the same bytes for v1.3.

## The eight slots

Slot order is `RomSet::ALL` and the names are `RomSet::name()`, both in
`crates/trs80-core/src/roms.rs`. The device selects a slot with three address lines, so
the slot number *is* the enum discriminant (`RomSet::slot()` is `self as usize`).

| Slot | `--rom-set` | ROM A md5 | ROM B md5 | Notes |
|---|---|---|---|---|
| 0 | `level1` | `870e750e…` | *(zero)* | Level I BASIC. 4K; ROM B not fitted. |
| 1 | `level2-v1.0` | `35325de4…` | `3d0c9109…` | |
| 2 | `level2-v1.1a` | `94900c05…` | `058d4066…` | ROM A shared with 3 and 4 |
| 3 | `level2-v1.1b` | `94900c05…` | `fa4ac902…` | |
| 4 | `level2-v1.2` | `94900c05…` | `8de91ce7…` | |
| 5 | `level2-v1.3` | `56c85f76…` | `25b8fd71…` | The default, and what the crate embeds |
| 6 | `level2-v1.3-patched` | `bc25a8fe…` | `25b8fd71…` | Keyboard-bounce patch; ROM A only |
| 7 | `diagnostic` | `0f13b84f…` | *(zero)* | Community test ROM. 4K, like Level I. |

*(zero)* is 8192 `00` bytes — `md5 0829f717…`, the md5 of that many nulls. Slots 0 and 7
have no upper ROM (`RomSet::has_upper_rom()` is false for them), so their ROM B slot is
padding to the device's page size, not content. The upper 4K of **ROM A** is likewise
unused for those two: the machine is wired with a single 4K device in the socket, and
everything above `0FFF` reads as open bus.

This table is the doc comment at `roms.rs:112-116` made checkable. It said slots 2–4
share a ROM A and that slot 6 differs from slot 5 in ROM A alone; the checksums above
confirm both.

### What each slot only contributes 12K of

`Roms::assemble` maps all 8K of ROM A at `0000–1FFF`, then only the **first 4K** of ROM B
at `2000–2FFF`. ROM B's upper 4K is padding to a power of two, not address space —
mapping it would land on the keyboard matrix and video RAM.

## `slots/` is generated

Run `scripts/split-roms.sh` to regenerate. The bundles remain the source of truth: they
are the authentic device dumps, and `RomSet::BUNDLE_A`/`BUNDLE_B` `include_bytes!` them
directly. The split files exist so that each variant is addressable as a file — by
external tools, by a disassembler, and by anyone checking a claim about a particular ROM
without doing `slot * 8192` arithmetic in their head.

`the_split_files_match_the_bundles` in `crates/trs80-core/src/roms.rs` asserts every split
file equals its slice of the bundle, so the two cannot drift. If you change a bundle,
re-run the script or that test fails.

## ROM facts worth not re-deriving

These are the things that get asserted from memory and turn out to be wrong. Each is
verified by a test in `crates/trs80-core/tests/rom_sets.rs`.

**The ready prompt differs by ROM.** v1.0 through v1.2 print `MEMORY SIZE?`; v1.3 and the
patched build shortened it to `MEM SIZE?`. Level I has no prompt at all and goes straight
to `READY`. The diagnostic ROM never reaches BASIC — it prints
`TRS-80 M1/M3 TEST ROM -- FRANK IZ8DWF / DAVE KI3V / ADRIAN BLACK` and runs its own
tests. Any code matching on `"MEM SIZE"` works on exactly two of the eight slots.

**The CSAVE leader is not one length.** Level II writes **255** zero bytes before the
`A5` sync byte — the loop at `0284` is `LD B,0FFh` with the `XOR A` outside it, which is
why it is 255 and not the 256 every document claims. Level I writes **128**: at `0F4B` it
is `LD A,80h`, counting down with `DEC A`. Both are checked against the ROM images here,
not taken from documentation.

**The cassette code is identical across v1.0–v1.2.** Slots 1, 2, 3 and 4 are byte-for-byte
the same over `01F0–02B0`, the whole cassette read/write region
(`md5 c0935110b2136ec85d0f6c811e3d3851`). A claim that one of those versions reads tape
differently from another is false by construction — they are the same instructions.

v1.3 *does* differ from that family, in two immediates in the read-bit routine:

| | v1.0–v1.2 | v1.3 and patched |
|---|---|---|
| `0248` post-clock delay | `LD B,41h` (65) | `LD B,60h` (96) |
| `024F` pre-sample delay | `LD B,76h` (118) | `LD B,85h` (133) |

Both families decode correctly against this emulator's pulse geometry; `rom_sets.rs`
runs CLOAD on every Level II slot rather than assuming it.

## Provenance and licensing

The Level I and Level II images are Radio Shack / Tandy firmware, included here for
emulation. The diagnostic ROM is a community test ROM by Frank IZ8DWF, Dave KI3V and
Adrian Black, and is not a Radio Shack product despite having been listed as one in two
earlier README tables. The eight-option bundle layout is RetroStack's.
