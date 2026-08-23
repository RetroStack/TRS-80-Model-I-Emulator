# Model I Rev G schematics — a sheet-by-sheet reading

Source: `TRS80_Model_I_G_E1_Schematics.pdf`, RetroStack's reconstruction of the Rev G
main board (drawing rev E1C, 21 sheets, KiCad 8.0.3). Sheet numbers below are PDF pages,
and each is named by its `.kicad_sch` file so a claim can be traced back.

This is the **standard** board — the one the emulator models by default. Everything the
Japanese machine does differently is in `schematics-japanese-model-1.md`.

Three things the emulator does that the period documentation gets wrong were settled by
these sheets rather than by the ROM; they are listed at the end.

## Sheet inventory

| # | Sheet | What is on it |
|---|---|---|
| 1 | `TRS80_Model_I_G_E1` | Top level. The global net names every other sheet uses. |
| 2 | `Clock` | The master oscillator, buffered through `Z42` (74LS04). |
| 3 | `CPU` | The Z80A, its reset and wait logic. `Z23`, `Z37`, `Z40`, `Z52`, `Z53`, `Z56`, `Z69`, `Z72`–`Z74`. |
| 4 | `CPUGating` | Address and data buffering onto the internal buses — seven 74LS367 hex three-state buffers (`Z22`, `Z38`, `Z39`, `Z55`, `Z75`, `Z76`). |
| 5 | `AddressDecoder` | A **74LS156** dual 2-to-4 decoder (`Z3`) plus gates, producing `/ROMA`, `/ROMB`, `/RAM`, `/KYBD`, `/VID`. |
| 6 | `RAM` | Eight 4116 16Kx1 DRAMs (`Z13`–`Z20`), address multiplexers `Z35`/`Z51` (74LS157), `/RAS` and `/CAS`. |
| 7 | `RAM_ROM_Interface` | `Z67`/`Z68` (74LS367) gating `RAMD0-7` and `ROMD0-7` onto the CPU data bus. |
| 8 | `ROM` | `Z33`/`Z34`, mask ROM (MM2316) or EPROM, selected by `/ROMA` and `/ROMB`. |
| 9 | `Keyboard` | Connector `J100` and `/KYBD`. The matrix itself is off-board. |
| 10 | `Cassette` | **"Cassette Interface with Video Mode Select"** — the whole of port `FF`. See below. |
| 11 | `Video` | Container sheet; the global video nets. |
| 12 | `VideoCounter` | The dot/character/line counter chain: 74LS92, 74LS93, 74LS157, 74LS74, 74LS11, 74LS132. Produces `SHIFT`, `/LATCH`, `HDRV`, `VDRV`. |
| 13 | `VideoAccessMultiplexer` | 74LS157s (`Z31`, `Z49`, `Z64`) arbitrating CPU vs. display access to video RAM. |
| 14 | `VideoRAM` | The 1K screen, `Z45`–`Z48` and `Z60`–`Z63`, with `Z30` (74LS02) and `Z44` (74LS367). |
| 15 | `Video Latch` | `Z7`/`Z27`/`Z28` (74LS174/175/74) latching the fetched byte; `CHARGAP`, `GRAPHICS`, `/BLANK`, `/VCLR`. |
| 16 | `VideoGen` | The **MCM6670** character generator (`Z29`), the 74LS166 shift register, and the 74LS153 block-graphics synthesiser. |
| 17 | `VideoSync` | Composite sync from `HDRV`/`VDRV`. |
| 18 | `VideoMixer` | `Z41` (75452) combining `PIXEL` and `SYNC` onto the video output. |
| 19 | `CardEdgeInterface` | The 40-pin Expansion Interface bus. |
| 20 | `Power` | LM723C regulator, MJE34/TIP29A pass transistors, MDA202 bridge. |
| 21 | `Capacitors` | Decoupling only. |

There are **no jumpers anywhere on this board**. Every option the Japanese board offers
is hard-wired here.

## Port FF, in full (sheet 10)

Everything the CPU can do with `IN`/`OUT` on a base Model I is on this one sheet, and it
is titled "Cassette Interface with Video Mode Select" because the mode select genuinely
lives in the cassette circuit.

### Address decode

`Z36` (74LS30, 8-input NAND) tests `A0`–`A7` all high, i.e. port `FFh`. Its output is
combined with `/IN` and `/OUT` in `Z40` (74LS32) to give **`/INSIG`** and **`/OUTSIG`**,
the read and write strobes. `A8`–`A15` are not decoded at all, which is why
`IN A,(0FFh)` works no matter what `A` holds — the Z80 puts `A` on the high address byte
and nothing here looks at it.

### The output latch: a 74LS175, and two of its four bits are inverted

`Z59` is a 74LS175 quad D flip-flop clocked by `/OUTSIG`. Only four bits of the byte are
latched; bits 4–7 go nowhere. **Two of the four outputs are taken from the inverted
side of the flip-flop**, which is easy to miss and explains two long-standing puzzles:

| Bus bit | Latch input | Output used | Net | Function |
|---|---|---|---|---|
| `D0` | `D0` (pin 4) | **`Q0`** (pin 2) | `CASSOUT1` | DAC bit, non-inverted |
| `D1` | `D1` (pin 5) | **`/Q1`** (pin 6) | `CASSOUT2` | DAC bit, **inverted** |
| `D2` | `D2` (pin 12) | **`Q2`** (pin 10) | `CASSREMOTE` | motor relay, non-inverted |
| `D3` | `D3` (pin 13) | **`/Q3`** (pin 14) | `MODESEL` | mode select, **inverted** |

`Q1`, `/Q0`, `/Q2` and `Q3` are all marked no-connect on the sheet.

The `/Q1` inversion is why the cassette DAC's voltage table looks arbitrary. `CASSOUT1`
(from `Q0`) and `CASSOUT2` (from `/Q1`) drive a resistor network — `R54` 7.5k, `R55`
7.5k, `R56` 220k and `R53` 1.2k — so the rest state `D1:D0 = 00` already sits at
0.46 V, `01` gives 0.85 V, and both `10` and `11` give 0 V. The emulator's
`LEVEL_MV = [460, 850, 0, 0]` (`crates/trs80-core/src/cassette.rs`) was measured from
ROM behaviour long before anyone read the circuit; this is the circuit that produces it.

### MODESEL, and bit 6 of the read

`MODESEL` is the net that leaves `/Q3`, so:

```
CPU writes D3 = 1  ->  Q3 = 1  ->  /Q3 = 0  ->  MODESEL low   ->  32 characters/line
CPU writes D3 = 0  ->  Q3 = 0  ->  /Q3 = 1  ->  MODESEL high  ->  64 characters/line
```

The sheet annotates the net in as many words: **`0 = 32 characters/line`,
`1 = 64 characters/line`**.

`MODESEL` then goes two places. It leaves for the video sheets (sheet 12) to halve the
dot rate, and it comes straight back onto the data bus through **`Z44F`, a 74LS367**:
pin 14 (`6A`, input) from `MODESEL`, pin 13 (`6Y`, output) to **`D6`**, enabled only
while the port `FF` read strobe is asserted.

So **bit 6 of `IN (0FFh)` is a genuine readback of the display width**, on stock
hardware, on every Model I. It is the one write-only-latch bit the machine hands back.
It is inverted relative to the bit that was written:

| | 64 columns | 32 columns |
|---|---|---|
| bare machine, no tape signal | `7Fh` (127) | `3Fh` (63) |
| with an Expansion Interface | `5Fh` (95) | `1Fh` (31) |

The familiar "`INP(255)` returns 127" is only the 64-column half of that.

### The rest of the read

The same 74LS367 supplies `D5` from the Expansion Interface presence line (inverted — a
clear bit means fitted) and `D7` from the cassette input flip-flop. Bits 0–4 are not
driven by anything and float high.

The cassette input path is `Z25` (LM3900 quad amplifier: inverter/2x amplifier, then a
level detector against a reference built from `CR7`/`CR8`) feeding an **RS flip-flop
made from two 74LS132 gates** (`Z31B`/`Z31C`). The sheet's own annotation next to the
write strobe reads *"Any write to port ... will reset flip-flop"*. That is the behaviour
the emulator's cassette input models — derivable from the ROM's `0241h` read-bit routine,
and stated here directly in the circuit.

### The motor

`CASSREMOTE` drives `Z41A` (75452 dual peripheral driver) which pulls relay `K1`, with
`CR4` as the flyback diode. The relay contacts are the `REM` pins of the 5-pin DIN
socket `J3`.

## The character generator (sheet 16)

One **MCM6670** (`Z29`), outside the CPU's address space, with `/CS` tied active. It
takes the latched display code and a 3-bit row count and returns five dots, which
`Z10`/`Z11` (74LS166) shift out serially as `PIXEL`. Block graphics never reach it: the
74LS153 (`Z8`/`Z9`) synthesises those from the stored bits directly, selected by the
`GRAPHICS` line the latch sheet derives from `D7`.

This is the circuit-level statement of what `crates/trs80-core/src/video.rs` documents:
1024 bytes, 128 glyphs of 8 rows, 5 dots wide, and codes `80–BF` bypassing the chip
entirely.

## What this sheet set settles

Three things the emulator implements trace to these sheets rather than to the ROM:

1. **`IN (0FFh)` bit 6 is not undriven.** The old `io-port-map.md` note and the
   `hardware-interfacing` skill both said "floats high"; `Z44F` says otherwise.
2. **Port `FF` bit 3 is inverted on the way out of the latch.** The software-visible
   behaviour (write 1 for 32 columns) is unchanged, but the board-level signal is
   `MODESEL` active high for 64 columns, which is what the readback reports.
3. **The cassette DAC's rest voltage is a consequence of `/Q1`,** not a quirk.

## Terminology note

RetroStack numbers parts `Zn` following the original Radio Shack drawings, but the
numbering is **not stable between board revisions**. On this board `Z59` is the port-FF
latch and `Z44` the read buffer; on the Japanese board those roles fall to `Z4` and
`Z59`. Always name the part and the sheet, not just the designator.
