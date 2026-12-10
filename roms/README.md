# ROM images

## What is here

| Directory | Files | What it is |
|---|---|---|
| `system/` | 8 × 4K or 12K | One combined system ROM image per variant. |
| `char/` | 6 × 1K | Character generators, by the option-select value on RetroStack's device. |

`Roms::embedded()` builds from `system/level2-v1.3.bin` and `char/character_set_16.bin`.

## A combined image is the whole system ROM

A Model I carries its firmware in two devices: ROM A at `0000–1FFF` and ROM B at
`2000–2FFF`. A **combined image** is those two address ranges written end to end, which
is exactly the byte array `Roms` maps into the address space — so the file needs no
metadata and no variant name to load. `--rom-image <FILE>` takes one.

That makes the length meaningful, and only two lengths exist:

- **12288** — an 8K ROM A followed by 4K of ROM B. Every Level II variant.
- **4096** — a single 4K device in the ROM A socket with nothing above it. Level I and
  the diagnostic ROM. Everything from `1000` up reads as open bus.

ROM B's own upper 4K is not part of any image. The device is 8K because that is a power
of two; only its lower half is addressable, and mapping the rest would land on the
keyboard matrix and video RAM.

`--rom <ROM_A> <ROM_B>` still loads a split pair, and applies the same rule: a
4096-byte ROM A is taken whole and ROM B is ignored, an 8192-byte one is followed by
ROM B's lower 4K.

## The eight images

| File | Size | md5 | ROM A md5 | ROM B md5 | Notes |
|---|---|---|---|---|---|
| `level1.bin` | 4K | `1136f64e…` | `870e750e…` | — | Level I BASIC. |
| `level2-v1.0.bin` | 12K | `9752fbd2…` | `35325de4…` | `3d0c9109…` | |
| `level2-v1.1a.bin` | 12K | `1f54729f…` | `94900c05…` | `058d4066…` | ROM A shared with v1.1b and v1.2 |
| `level2-v1.1b.bin` | 12K | `6575a2ff…` | `94900c05…` | `fa4ac902…` | |
| `level2-v1.2.bin` | 12K | `ca74822e…` | `94900c05…` | `8de91ce7…` | |
| `level2-v1.3.bin` | 12K | `6f0ac817…` | `56c85f76…` | `25b8fd71…` | The default, and what the crate embeds |
| `level2-v1.3-patched.bin` | 12K | `f38e1ca8…` | `bc25a8fe…` | `25b8fd71…` | Keyboard-bounce patch; ROM A only |
| `diagnostic.bin` | 4K | `2d9c7cdf…` | `0f13b84f…` | — | Community test ROM. 4K, like Level I. |

The ROM A and ROM B columns are the md5s of the **original 8K device dumps**, kept here
so an image can be traced back to the halves it was assembled from. They are not the
md5s of any file in this directory: an image's own md5 is the third column, and its
ROM B contribution is only the lower half of the ROM B dump.

The claim that v1.1a, v1.1b and v1.2 share a ROM A, and that the patched build differs
from v1.3 in ROM A alone, is what these checksums confirm.

The full SHA-256 of each image, to check a dump with `sha256sum` or `shasum -a 256`. These
are the values the emulator names a ROM by: `trs80 doctor`, the setup window's System ROM
group and its About text say which one is running, and a ROM file that is none of them is
said to be so once at startup, and run anyway.

| File | SHA-256 |
|---|---|
| `diagnostic.bin` | `39117af56bf683c1f68697ba77dca6811a07d695c5ec8de0d88724848b3deab4` |
| `level1.bin` | `74040b583672571038c8239695148194b073333cc7808c952cfecf2a78a20f8c` |
| `level2-v1.0.bin` | `37246e1441b12863918a11de563716933e50ca553df8e6a29d4931b2b49435e8` |
| `level2-v1.1a.bin` | `bbaecc976710cc3c5ee163c8e3bfb2c6a5bc136d623a352afd841b3742c2540e` |
| `level2-v1.1b.bin` | `edc7cc6e71d023070af2adc1c604f1c90a91f72dc5d1d80da811474522689d0c` |
| `level2-v1.2.bin` | `3cd3824d2ac2743750d2179951ed812794302b885ccb4f98aa2579b352c4b00e` |
| `level2-v1.3-patched.bin` | `f65ccdcd40459071f1a2dc9091716e0306699f9ab756772329df3c4df9c62fe6` |
| `level2-v1.3.bin` | `5515d95d7c19058400a2e91c6930bb557035db5ce093bd96fd017f795c346776` |

## ROM facts worth not re-deriving

These are the things that get asserted from memory and turn out to be wrong. Each is
verified by a test in `crates/trs80-core/tests/system_roms.rs`, which boots all eight
images rather than reasoning about their bytes.

**The ready prompt differs by ROM.** v1.0 through v1.2 print `MEMORY SIZE?`; v1.3 and the
patched build shortened it to `MEM SIZE?`. Level I has no prompt at all and goes straight
to `READY`. The diagnostic ROM never reaches BASIC — it prints
`TRS-80 M1/M3 TEST ROM -- FRANK IZ8DWF / DAVE KI3V / ADRIAN BLACK` and runs its own
tests. Any code matching on `"MEM SIZE"` works on exactly two of the eight images.

**The CSAVE leader is not one length.** Level II writes **255** zero bytes before the
`A5` sync byte — the loop at `0284` is `LD B,0FFh` with the `XOR A` outside it, which is
why it is 255 and not the 256 every document claims. Level I writes **128**: at `0F4B` it
is `LD A,80h`, counting down with `DEC A`. Both are checked against the ROM images here,
not taken from documentation.

**The cassette code is identical across v1.0–v1.2.** All four of those images are
byte-for-byte the same over `01F0–02B0`, the whole cassette read/write region
(`md5 c0935110b2136ec85d0f6c811e3d3851`). A claim that one of those versions reads tape
differently from another is false by construction — they are the same instructions.

v1.3 *does* differ from that family, in two immediates in the read-bit routine:

| | v1.0–v1.2 | v1.3 and patched |
|---|---|---|
| `0248` post-clock delay | `LD B,41h` (65) | `LD B,60h` (96) |
| `024F` pre-sample delay | `LD B,76h` (118) | `LD B,85h` (133) |

CLOAD works on every Level II image. v1.0 to v1.2 differ from v1.3 in ROM B instead: their
CLOAD finds the sync byte *before* it works out its argument and runs NEW, so they need the
moment of silence a real `CSAVE` leaves after the sync byte, which a tape played from a `.CAS`
file now has too. `system_roms.rs` runs CLOAD on every image, from a synthesised tape
(`cload_completes_on_every_level_two_rom`) and from the tape each one has just written
(`every_level_two_rom_reads_back_its_own_recording`).

## Provenance and licensing

The Level I and Level II images are Radio Shack / Tandy firmware, included here for
emulation. The diagnostic ROM is a community test ROM by Frank IZ8DWF, Dave KI3V and
Adrian Black, and is not a Radio Shack product despite having been listed as one in two
earlier README tables. The dumps these images were assembled from are RetroStack's
eight-option replacement ROM.
