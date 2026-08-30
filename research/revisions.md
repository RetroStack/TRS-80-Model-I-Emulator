# Which machine are we talking about?

There is no single "TRS-80 Model I". There are four US main-board revisions, at least two
Japanese boards, an Expansion Interface, two doubler boards, a serial card and a keyboard
that is its own PCB — and a claim that is true of one is not automatically true of another.

This document is the scope every other document in this folder attaches its claims to. The
useful news, established below, is that **almost nothing software can see changed across the
US revisions.** The differences are real but they are few, and they are listed here so that
the rest of the folder can stop hedging.

## The US main boards: A, D, E, G

`[sheet]` throughout, from RetroStack's KiCad reconstructions of all four boards, compared
page by page.

### Rev D and Rev E are the same board

All 21 drawing pages are identical in wires *and* text; the only differences are the revision
letter and the date. Confirmed independently from the netlists: exporting both and comparing
component for component, net for net and pin for pin gives **no differences at all**.

**Any statement about Rev D holds for Rev E verbatim**, and this folder treats them as one
board.

### The component complement barely changes at all

Comparing every reference designator across Rev A, Rev D and Rev G, **exactly two parts
differ** — the two ROM sockets. Everything else, all ~220 references, is the same part in the
same position on all three boards.

### What is identical across A, D, E and G

This is the important half, because it is what lets the rest of the documentation speak about
"the Model I" without qualification:

- **Port `FF`, bit for bit.** The same `Z59` 74LS175 with the same choice of true and inverted
  outputs, the same `Z44E`→`D7` and `Z44F`→`D6` read buffers, the same `Z54A`+`Z52C`+`Z36A`
  address decode with `A8`–`A15` unused, the same `R53`/`R54`/`R55`/`R56` DAC network, the same
  printed voltage table, and the same "Any write to port … will reset flip-flop" annotation.
- **The seven-bit video RAM.** The video RAM page is byte-identical in all four: seven 2102
  static RAMs and `Z30D` deriving bit 6. **No US revision has an eight-bit video RAM.**
- The video generator, counter, latch, sync and mixer.
- The keyboard connector, the CPU clock, reset, `/INT`, NMI and `/WAIT`.
- The address map.

### What differs, in order of how visible it is to software

| # | Difference | A | D / E | G | evidence |
|---|---|---|---|---|---|
| 1 | `Z33` ROM socket | `2332` 4K | `2332` 4K | **`2364` 8K** | netlist |
| 2 | `Z34` ROM socket | `2332_20L_21H` | `2332_20L_21H` | **`2332_20L_21L`** | netlist |
| 3 | `MUX` buffer tri-states on `/TEST` | **no** | yes | yes | `Z72` pin 1 |
| 4 | Card-edge `J4` pin 39 | `+5V` | `+5V` | **`GND`** | netlist |
| 5 | RAM strapping options at `Z71` | 4K / 16K | 4K / 8K / 16K | 4K / 8K / 16K | sheet annotation |
| 6 | Cassette clamp `CR9`/`CR10` | absent | present | present | sheet 10 |

**(1) and (2) are the same change, and it is the one that matters.** The two ROM positions go
from a pair of 4K devices to an 8K plus a 4K, and the netlist shows exactly how:

| `Z33` pin | Rev A / D | Rev G |
|---|---|---|
| 20 | `/CE1` ← `/ROM` | **`/OE`** ← `/ROMA` |
| 21 | `/CE2` ← `A12` | **`A12`** |

On Rev A, `A12` is a *chip select* choosing between two 4K parts. On Rev G it is an *address
line* reaching into one 8K part, and the single `/ROM` select splits into `/ROMA` and `/ROMB`.
Software cannot tell: `0000`–`2FFF` is 12K of ROM either way. But any claim about *where the
ROM physically lives* has to name the revision, and on Rev A/D/E a Level II machine gets its
upper ROM from a piggyback board rather than from these sockets at all.

**(3)** `Z72` pin 1 — the output enable of the `ZMUX`→`MUX` buffer — is hard-wired to `GND` on
Rev A, so that buffer keeps driving during `/TEST`; from Rev D onward it joins the common
enable spine. Visible only to a device taking over the bus, never to Z80 code.

**(4)** is a real electrical difference at the Expansion Interface connector.

### Two things that are not jumpers, and one claim that was wrong

`Z3` (address decoder) and `Z71` (RAM configuration) look like ICs and are not. Both carry an
empty `Value` field in the schematic source, have no power pins, and appear in the bill of
materials as a single line: **`Z3, Z71 │ 2 │ Jumper │ 8-Bit DIP Switch │ Replacement`**.

They are configuration strapping positions. `Z3` hard-wires the 74LS156's open-collector
outputs into `/ROMA`, `/ROMB` and `/RAM`; `Z71`'s pin pairs are annotated with the memory size
each selects (`16k`, `4k`, `8/16k`, `8k`). "Replacement" records that the reconstruction fits a
DIP switch where the original board had a soldered shunt in a 16-pin socket — the 1978 parts
list calls that position `X3` and lists no IC in it.

So the assertion that **"there are no jumpers anywhere on this board"** is wrong, and was wrong
for every revision. It is easy to see how it happened: the drawings print no `JPn` designators
and never use the word "jumper", so the only way to find these is the bill of materials or the
symbol's empty `Value`. See [`corrections.md`](corrections.md).

## The Japanese boards

Two reconstructions exist, **Jap20** and **Jap50**, and they are **electrically identical** —
253 components, 410 nets, 1543 connections, no differences at all. Whatever separates them is
mechanical. The trailing digits are a revision counter, not a frame rate; both carry the full
PAL/NTSC jumper set.

### The designators are a different scheme entirely

This is the trap that matters most when reading across the families. Japanese designators are
**not** the US ones renumbered slightly — they are unrelated:

| designator | US boards | Japanese boards |
|---|---|---|
| `Z4` | LM3900 (cassette amplifier) | 74LS175 |
| `Z25` | 74LS32 | LM3900 |
| `Z29` | MCM6670 character generator | 74LS157 |
| `Z40` | **the Z80 CPU** | 74LS32 |
| `Z48` | 2102 video RAM | **the Z80 CPU** |

A claim of the form "`Z59` is the port `FF` latch" is meaningless without naming the board.

### It has a genuine eight-bit video RAM

**This is the largest difference between the families, and it is invisible on a parts list
unless you count.**

| | US boards | Japanese boards |
|---|---|---|
| video RAM | **seven** 2102 (1K×1) | **two** 2114 (1K×4) |
| stored bits | 7 | **8** |
| `VD6` comes from | `Z30` pin 13 — **a 74LS02 NOR output** | `Z9` pin 12 — **a RAM data pin** |

On a US board bit 6 is not stored anywhere; the video board regenerates it as `NOR(D5, D7)`.
On a Japanese board it is simply held in RAM like every other bit, and the video RAM sheet's
subtitle drops the US board's *"& bit-6 recovery"* wording accordingly.

So the most famous quirk of Model I video — that `POKE 15360,193` reads back as 129, that
lowercase needs a modification, that the reachable text codes are only `20`–`5F` — **does not
apply to the Japanese machine at all.** See [`video.md`](video.md).

### Otherwise it is a Model I

Two further differences software can see: it has **two character generators** with a
CPU-selectable switch, and it can be built for PAL.

### Two character generators, and the flip-flop that picks one

`[sheet]` Both are **MCM6670** — `Z37` and `Z38`. The selector is **`Z53A`, a 74LS74**, and its
wiring is exactly what an emulator needs to model:

| `Z53A` pin | net |
|---|---|
| 2 (`D`) | `D7` — data bit 7 of the CPU bus |
| 3 (`C`) | `~{OUTSIG}` — **the port `FF` write strobe** |
| 5 (`Q`) | `~{CGA}` — select generator A |
| 6 (`~{Q}`) | `~{CGB}` — select generator B |
| 4 (`~{S}`) | `JP4` |
| 1 (`~{R}`) | `JP5` |

So **every `OUT` to port `FF` clocks bit 7 into this flip-flop**, whatever else the write was
for. Grounding `/S` through `JP4` forces `Q` high, `/CGA` inactive and `/CGB` active —
generator B, permanently. Grounding `/R` through `JP5` forces generator A, which is also what a
single-generator machine looks like. With both jumpers idle the bit is live.

There are **ten jumper positions**, `JP1`–`JP10`.

### The trap

The flip-flop has no reset line that any reset reaches, so nothing but another `OUT` can move
it. And the ROM rewrites port `FF` from its own shadow at `403Dh`, so a bare `OUT 255,128` is
undone the moment the ROM next sets the display width. Software that wants the second generator
has to `POKE 16445,128` first. This is ROM behaviour rather than a board quirk, and it is the
first thing anyone driving this machine trips over — see [`video.md`](video.md).

## The Expansion Interface

One reconstruction is available, **Rev D**. A Radio Shack service manual exists for a board it
calls the **"Redesigned PCB"**, and whether that is the same board is not yet established; until
it is, claims are attributed to whichever source carried them.

The Expansion Interface's own connectivity is clean: KiCad's electrical rule check reports
**zero** net-naming or bus-membership violations on it, and zero on the Japanese board. The Rev
G main board reports thirteen, twelve of which are the intended RAM/ROM data merge on one sheet.

## Everything else

| Thing | Status here |
|---|---|
| Percom Doubler | two hand-drawn boards, 1982 and 1986 — see [`floppy.md`](floppy.md) |
| Radio Shack doubler (26-1143) | **no drawing available**; behaviour established from software |
| RS-232-C card | a modern rebuild of the 26-1145 — see [`rs232.md`](rs232.md) |
| ALPS keyboard | its own PCB, its own `Z1`–`Z4` — see [`keyboard.md`](keyboard.md) |
| The lowercase modification | a wire and an eighth RAM — see [`video.md`](video.md) |

### The keyboard interface is incompatible

The Tandy and TEC keyboards use the same 20-pin connector with the same power and address
pinout, and different pinouts for everything else. `/KYBD` moves from **pin 14** to **pin 10**,
and the data bits are reshuffled. A keyboard from one machine will not work on the other —
RetroStack's keyboard adapter exists precisely to bridge them. The full mapping is in
[`keyboard.md`](keyboard.md).

The US connector is `J100` and hangs directly on the CPU data bus. The Japanese one is `CN1`
and joins the ROM/RAM data bus instead, reaching the CPU through a 74LS367.

## What this settles

1. **Rev D and Rev E need one description, not two**, and neither do Jap20 and Jap50 — both
   pairs are electrically identical.
2. **Only two components change across the whole US family**, and they are the two ROM
   sockets.
3. **Port `FF` is revision-invariant** across A, D, E and G, so the most consequential
   software-visible fact about the machine can be stated without qualification.
4. **The seven-bit video RAM is a US-only feature.** The Japanese boards store eight bits.
   Every statement about `D6` regeneration has to be scoped to the US family.
5. **Designators do not survive the crossing between families.** `Z40` is the CPU on a US
   board and a 74LS32 on a Japanese one.
6. **`Z3` and `Z71` are strapping positions**, so the board does have configuration jumpers.
7. **The two keyboards are not interchangeable.**
