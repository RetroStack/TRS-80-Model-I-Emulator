# The Japanese Model I — how it differs from Rev G

Source: `TRS80_Model_I_Jap50_E1_Schematics.pdf`, RetroStack's reconstruction of the
Japanese board marked **Rev HE11E011550** (drawing rev E1A, 23 sheets, KiCad 9.0.2), with
`TRS80_Model_I_Jap50_E1_BOM.csv` for the part list. Read
`schematics-model-1-rev-g.md` first; this document only covers what changed.

The machine is a Model I in every way software can see except two: it has **two
character generators** with a CPU-selectable switch, and it can be built for **PAL**.
Everything else is repackaging.

## Sheets with no Rev G equivalent

| # | Sheet | Why it exists |
|---|---|---|
| 10 | `KeyboardROMSelector` | Connector `CN2` (9 pins) carrying `A8`–`A11`, `/CS1`–`/CS4` and `/SYSRES` off-board to a ROM-select daughter board. Logic, not just wiring, moved off the main board. |
| 16 | `VideoMode` | Selects the dot rate between two clocks. Rev G does the equivalent inside `VideoCounter`. |

Rev G's `VideoCounter` and `VideoSync` are still present (sheets 17 and 22) but rebuilt
around the PAL/NTSC option.

## Part substitutions

| Function | Rev G | Japanese |
|---|---|---|
| CPU bus buffering (sheet 4) | 74LS367 x several | **74LS244 / 74LS245** |
| Address decode (sheet 5) | 74LS156 dual 2-to-4 | **74LS139** plus 74LS11, and it also emits `/CS1`–`/CS4` |
| Video RAM (sheet 19) | 1Kx1 statics + 74LS367 | **2114 SRAM** + 74LS245 |
| Clock (sheet 2) | one divider | 74LS92 giving **`CLK_DIV2`** and **`CLK_DIV6`** |
| Character generator (sheet 21) | one MCM6670 | **two**, `Z37` and `Z38` |

Designators are **not** comparable between the boards. The port-FF latch is `Z59` on
Rev G and `Z4` here; the port-FF read buffer is `Z44` on Rev G and `Z59` here.

## The two character generators

### The chips (sheet 21, `VideoGen`)

| Ref | Part | Contents | Chip select |
|---|---|---|---|
| `Z37` | MCM6670 | **Kana** | `/CS` <- `/CGA` |
| `Z38` | MCM6670 | **ASCII** | `/CS` <- `/CGB` |

The sheet notes the part as "Motorola MCM6670 (fixed floating 'a')". The BOM marks one
of the two sockets optional — a board can be built with either alone.

Both chips see the same display code and row count; only the chip select differs, so
exactly one drives the dot outputs at a time.

### The switch (sheet 12, `Cassette`)

`Z53A`, a **74LS74** D flip-flop, sitting in the cassette circuit beside the port-FF
latch:

| Pin | Signal |
|---|---|
| 2 (`D`) | bus **`D7`**, net `CHARGEN_SEL` |
| 3 (`C`) | **`/OUTSIG`** — the same write strobe that clocks the 74LS175 |
| 4 (`/S`) | **JP4** |
| 1 (`/R`) | **JP5** |
| 5 (`Q`) | `/CGA` — enables the Kana generator, active low |
| 6 (`/Q`) | `/CGB` — enables the ASCII generator, active low |

Because the clock is `/OUTSIG`, **every `OUT (0FFh)` latches bit 7**, whatever else the
write was for. There is no separate port.

```
D7 = 0  ->  Q = 0  ->  /CGA low  ->  Z37, Kana
D7 = 1  ->  Q = 1  ->  /CGB low  ->  Z38, ASCII
```

### JP4 and JP5

Both are 3-pin headers with the centre pin on the flip-flop input, one end pulled to
+5 V through 4.7k (`R65`, `R67`) and the other to ground. Note the pin numbering runs
the opposite way on the two headers: JP4 pin 1 is the +5 V end, JP5 pin 2 is.

The table printed on the sheet:

| Setting | JP4 (`/S`) | JP5 (`/R`) | Result |
|---|---|---|---|
| **ASCII** | 2 = GND | 2 = +5 V | held **set**, `Q` = 1, `Z38` (ASCII) always |
| **Kana** | 1 = +5 V | 1 = GND | held **reset**, `Q` = 0, `Z37` (Kana) always |
| **Switchable** | 1 = +5 V | 2 = +5 V | both idle — **`D7` decides** |

In the switchable position the flip-flop has **no asynchronous input connected to
anything**. Nothing on the board can put it back: not power-on, not `/SYSRES`, and not
the front-panel RESET button (which is wired to the Z80's NMI in any case). Real
hardware powers up in whichever state it lands in and settles on the first
`OUT (0FFh)` — which the ROM issues early during cassette initialisation, so in practice
it settles on whatever bit 7 the ROM's shadow byte happens to hold, which is 0.

The emulator models this as: power-on selects generator A, and `Machine::reset()`
deliberately leaves the bit alone. See `crates/trs80-core/src/video.rs`
(`Video::alt_charset`) and `CharGenJumper` in `config.rs`.

### Driving it from software — the trap

The obvious `OUT 255,128` **does not hold**, and this catches everyone.

The ROM never reads port `FF` back, so it maintains a shadow byte at `403Dh` and always
rewrites the *whole* latch from it. Three routines do this:

| Address | Code | Purpose |
|---|---|---|
| `021Eh` | `LD HL,0FF00h` / `LD A,(403Dh)` / `AND H` / `OR L` / `OUT (0FFh),A` / `LD (403Dh),A` | the general masked writer the cassette code uses |
| `04C3h` | `LD A,(403Dh)` / `AND 0F7h` / `LD (403Dh),A` / `OUT (0FFh),A` | 64 characters per line |
| `04F6h` | `LD A,(403Dh)` / `OR 08h` / `LD (403Dh),A` / `OUT (0FFh),A` | 32 characters per line |

All three preserve bit 7 **of the shadow**, not of the hardware. So a BASIC `OUT 255,128`
sets the flip-flop, and the next thing the ROM does that touches the width clears it
again — which, at the BASIC prompt, is immediate.

The fix is to set the shadow as well:

```basic
POKE 16445,128 : OUT 255,128    ' generator B (ASCII), and it stays
POKE 16445,0   : OUT 255,0      ' back to generator A (Kana)
```

`16445` is `403Dh`. From assembly, write `403Dh` and then `OUT (0FFh),A` — or just call
`021Eh` with `HL` set appropriately.

This is asserted end to end in `crates/trs80-core/tests/boot.rs`
(`the_rom_undoes_a_bare_out_to_the_character_generator_bit`).

## Port FF otherwise

Functionally identical to Rev G, but the 74LS175 (`Z4`) has its **D inputs wired to a
rotated set of bus bits**, with the outputs rotated to match, presumably for layout:

| Bus bit | Latch input | Output used | Net |
|---|---|---|---|
| `D2` | `D0` | `Q0` | `CASSREMOTE` |
| `D3` | `D1` | `/Q1` | `MODESEL` |
| `D1` | `D2` | `/Q2` | `CASSOUT2` |
| `D0` | `D3` | `Q3` | `CASSOUT1` |

Same pattern as Rev G — motor and `CASSOUT1` non-inverted, `MODESEL` and `CASSOUT2`
inverted — so software sees no difference. This sheet labels the bus bit feeding the
mode select `/MODESEL`, which is the more accurate name: the bus bit is the complement
of the `MODESEL` net.

The read buffers are `Z59A` (`MODESEL` -> `D6`) and `Z59B` (`CASSIN` -> `D7`), both
74LS367, same as Rev G's `Z44F`.

## What 32-column mode physically does (sheet 16, `VideoMode`)

`MODESEL` is the select input of `Z27`, a **74LS157** quad 2-to-1 multiplexer labelled
"Mode Selector", choosing between two clock rates for `SHIFT`, `C0`, `DOT_CLK` and
`HCLK`:

- `CLK` — 10.6445 MHz, 64 columns
- `CLK_DIV2` — 5.32225 MHz, 32 columns

So 32-column mode is literally **half the dot clock**: each character occupies twice the
horizontal time and the same 5-dot glyph is stretched, which is why the odd cells vanish
rather than being blanked. The emulator reproduces the visible result in
`render_ram`; this is the mechanism behind it.

## PAL

Not relevant to the emulator — it models NTSC timing — but it is the other reason this
board exists.

| Jumper | Sheet | Selects |
|---|---|---|
| **JP7, JP8** | 22 `VideoSync` | Video mode: both to 2 = **PAL**, both to 1 = **NTSC** |
| **JP6, JP10** | 17 `VideoCounter` | The matching row-counter taps |
| **JP9** | 23 `VideoMixer` | Output stage option |

Sheet 17 prints the divider chain with both sets of frequencies, PAL in parentheses.
The NTSC chain divides exactly at every stage:

| stage | NTSC | from |
|---|---|---|
| character clock | 887.042 kHz | 10.6445 MHz ÷ 12 |
| line rate | 15.84 kHz | ÷ 56 |
| row counter | 660 Hz | ÷ 24, so 24 scan lines per character row |
| frame rate | 60 Hz | ÷ 11, so 264 lines per frame |

**`[unresolved]` The PAL column is transcribed only for its last two stages**, and those two
do not divide from the line rate above them:

| | says | divides? |
|---|---|---|
| frame rate | 50 Hz | 15840 / 50 = 316.8 — **no** |
| row counter | 650 Hz | 15840 / 650 = 24.4 — **no** |

Keeping 24 scan lines per row, as NTSC does, the PAL row counter of 650 Hz implies a line rate
of **15.6 kHz** and 312 lines per frame, both whole numbers. But 887.042 kHz does not divide to
15.6 kHz either — 56.86, not an integer — so a PAL build must differ earlier in the chain as
well, and this document does not record where.

**What would settle it:** re-reading sheet 17 for the parenthesised values on the stages above
the row counter, and for whether the crystal itself changes. Nothing here can re-derive them —
the board is a PDF, and the emulator models NTSC only.

Sheet 22 carries the note "See Video Counter for more jumpers".

## The full jumper map

| Jumper | Sheet | Function |
|---|---|---|
| JP1, JP2, JP3 | 5 `AddressDecoder` | ROM select: which of `1000–1FFF`, `2000–2FFF`, `3000–33FF`/`3000–3FFF` the ROM sockets answer |
| **JP4, JP5** | 12 `Cassette` | **Character generator: ASCII / Kana / Switchable** |
| JP6, JP10 | 17 `VideoCounter` | Row counter taps, paired with JP7/JP8 |
| JP7, JP8 | 22 `VideoSync` | PAL / NTSC |
| JP9 | 23 `VideoMixer` | Video output stage |

Per the BOM, JP1–JP3 and JP9 are single jumpers; JP4–JP8 and JP10 are 3-pin ("double")
headers.

## Emulator support

`--charset-b <FILE>` fits the second generator; `--chargen a|b|switchable` sets the
JP4/JP5 position, defaulting to `switchable` when a second image is given. The switch
itself is `port_ff::CHARGEN` in `crates/trs80-core/src/bus.rs`.

Not modelled: PAL timing, the ROM-select jumpers, and the off-board keyboard ROM
selector. None of them change what a program observes on a machine running the stock
Level II ROM at 60 Hz.

## How the claims here are checked

```sh
TRS80_SCHEMATICS=~/schematics python3 research/verify/run.py --self-test
```

- `japanese-sheet-map`

If a claim above and its assertion disagree, one of them is wrong and the run says so.
