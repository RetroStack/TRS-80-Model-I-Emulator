# The keyboard

There is no keyboard controller. There is no encoder, no debounce circuit, no diode matrix
and no interrupt. There are 53 switches, four ICs and eight resistors, and everything else is
done by the ROM.

That is not a simplification for an emulator's benefit — it is what the schematic shows, and
it is why keyboard handling is the part of Model I emulation that most often goes subtly
wrong.

## The matrix

`[sheet]` The key matrix lives on its own PCB. The main board's `Keyboard` sheet is a
connector and nothing else.

Eight address lines drive eight rows; eight column lines return to eight data bits.

**Row drivers — `Z1` and `Z2`, both 74LS05 hex inverters with open-collector outputs.** Four
of the six inverters in each are used; the other two in each package are unconnected.

| row | address line | inverter | first key on the row |
|---|---|---|---|
| 0 | `A0` | `Z1` pin 9 → 8 | `SW1` |
| 1 | `A1` | `Z1` pin 11 → 10 | `SW11` |
| 2 | `A2` | `Z2` pin 5 → 6 | `SW12` |
| 3 | `A3` | `Z2` pin 9 → 8 | `SW13` |
| 4 | `A4` | `Z1` pin 5 → 6 | `SW14` |
| 5 | `A5` | `Z1` pin 3 → 4 | `SW15` |
| 6 | `A6` | `Z2` pin 3 → 4 | `SW16` |
| 7 | `A7` | `Z2` pin 11 → 10 | `SW8` — **LSHIFT** |

Row 7 carrying SHIFT is what makes `3880` the shift row, and it is the reason the ROM can
sample SHIFT separately from the key that was pressed.

**Column buffers — `Z3` and `Z4`, both 74LS368 inverting tri-state buffers**, each enabled by
`/KYBD` on pin 1. Their inputs are held up by an eight-element resistor pack `R1A`–`R1H`
(4.7 kΩ):

| pull-up | buffer | data bit | | pull-up | buffer | data bit |
|---|---|---|---|---|---|---|
| `R1G` | `Z3` 4→5 | **`D0`** | | `R1C` | `Z4` 4→5 | `D1` |
| `R1H` | `Z3` 2→3 | `D2` | | `R1E` | `Z3` 10→9 | `D3` |
| `R1A` | `Z4` 10→9 | `D4` | | `R1F` | `Z3` 6→7 | `D5` |
| `R1D` | `Z4` 2→3 | `D6` | | `R1B` | `Z4` 6→7 | `D7` |

## Why a read is the OR of the selected rows

This falls out of the open-collector row drivers, and the 1978 Radio Shack manual flags it as
the one thing worth knowing about the keyboard `[manual p.25]`:

> The inverters on the address lines are open collector types. You may not be able to see the
> address signal on `Z1` or `Z2`'s output unless one of the keys associated with that output
> is pressed. **With no key pressed, there is no voltage applied to the KR (Keyboard Row)
> lines. When a key is pressed, the associated pull-up resistor supplies voltage.**

A selected row is pulled low by its 74LS05. An unselected row is open-collector-off — high
impedance, contributing nothing. A closed key ties its row to its column, dragging that column
low against the pull-up, and the inverting 74LS368 turns that into a `1` on the data bus.

Two inversions cancel, and the wired-AND on the column line *is* a logical OR across every
selected row. So:

- **`3800` always reads zero.** No address bit high, so no row is pulled low, so nothing shorts.
- **`38FF` is "is any key down?"** — all eight rows selected at once.
- **A multi-row address genuinely aliases.** `3803` returns row 0 OR row 1. There is nothing to
  prevent it, because there are no diodes.

`A8` and `A9` are not decoded, so the 256-byte window repeats four times across
`3800`–`3BFF` `[manual p.10]`: *"instead of using two hex digits, which is eight binary lines,
we can ignore two bits and use only six binary lines."*

## No diodes, and no debounce

**The only diode on the keyboard is `CR1`, a red 5 mm LED.** There is nothing in the matrix to
block a sneak path, so ghosting is real hardware behaviour rather than something an emulator
must suppress.

There is no debounce hardware either — no capacitors on any matrix line, no monostable, no
Schmitt trigger. The complete parts list is the four ICs, the `R1` pull-up pack, `R9` for the
LED, two decoupling capacitors, the switches and the connector. Debouncing is the ROM's
job, and how it does it is the reason emulated typing drops characters.

## Both shift keys are one switch

`SW8` (LSHIFT) and `SW9` (RSHIFT) are wired **in parallel** — both span the same two nets. They
are electrically indistinguishable, which is why the matrix has one SHIFT bit and not two.

SHIFT returns on **`D0`** through `R1G` and `Z3`.

## The ROM's scan, and why typing needs timing

The driver at `03E3` is **edge-triggered**. It XORs each row against a saved copy at
`4036`–`403C` and ANDs with the current reading, so it reports only *newly* pressed keys. Having
accepted one it spends roughly **17 ms** re-reading the row to debounce, then about **47 ms**
more before returning — **~65 ms in which it is not scanning at all**.

Two consequences, and both bite:

- A key must stay down long enough to survive the debounce re-read.
- It must stay *up* long enough for a scan to observe the release, or the saved state never
  clears and the next press of the same key is silently swallowed.

Getting the second one wrong is the classic way an emulator drops the second `P` of `PRINT`.

SHIFT is on its own row and the driver samples it only *after* it has found the pressed key, so
pressing both on the same scan is a race; SHIFT has to lead.

## Two incompatible keyboard interfaces

The Tandy and TEC (Japanese) machines use the same 20-pin connector and **the same pinout for
power and address**, but different pinouts for everything else. A keyboard from one will not
work on the other.

| signal | Tandy | TEC | | signal | Tandy | TEC |
|---|---|---|---|---|---|---|
| `+5V` | 1 | 1 | | `D2` | **10** | **13** |
| `A4` | 2 | 2 | | `D3` | **13** | **14** |
| `A5` | 3 | 3 | | `D4` | **18** | **15** |
| `A1` | 4 | 4 | | `D5` | **12** | **16** |
| `A0` | 5 | 5 | | `D6` | **15** | **17** |
| `A2` | 6 | 6 | | `D7` | **17** | **18** |
| `A6` | 7 | 7 | | `GND` | 19 | 19 |
| `A7` | 8 | 8 | | *(n/c)* | 20 | — |
| `A3` | 9 | 9 | | | | |
| **`/KYBD`** | **14** | **10** | | | | |

The TEC layout is the tidier one: `D0`–`D7` in order on pins 11–18, with `/KYBD` on 10. Tandy
scatters the data bits and puts `/KYBD` on 14 — so plugging a Tandy keyboard into a TEC machine
drives `/KYBD` onto a data line.

This table is not inferred from the two main boards. It is read directly from RetroStack's
**keyboard adapter**, a board built for exactly this purpose, whose two connectors are labelled
`Tandy Model 1` and `TEC (Japanese) Model 1`. It agrees with both main boards' connectors.

### The Japanese side is buffered differently

On a US board the keyboard connector hangs **directly on the CPU data bus** — `J100`'s data
pins are the `D0`–`D7` nets themselves.

On a Japanese board `CN1`'s data pins are a separate `KBD0`–`KBD7` bus, which is the machine's
ROM/RAM data bus: it also carries the outputs of `Z42` (2364 ROM), `Z43` (2332 ROM) and the
4116 DRAMs, is held up by the `RP2` 4.7 kΩ pack, and reaches the CPU bus through `Z24`, a
74LS367. The keyboard joins that bus rather than the CPU's.

## What this settles

1. **No diodes, no debounce, no controller** — confirmed at the parts level, not inferred.
2. **A read really is the wire-OR of the selected rows**, and the mechanism is the
   open-collector 74LS05 row drivers, not a convention.
3. **`3800` reads zero and `38FF` reads everything**, as a consequence of the above.
4. **The two shift keys are one switch**, on `D0`.
5. **Tandy and TEC keyboards are not interchangeable**, and the difference is `/KYBD` moving
   from pin 14 to pin 10 plus a reshuffle of the data pins.

Full connectivity: [`netlists/alps.md`](netlists/alps.md) and
[`netlists/kbadapter.md`](netlists/kbadapter.md).

## How the claims here are checked

Every factual claim in this document has an executable assertion in [`verify/claims.py`](verify/claims.py). They are run by:

```sh
TRS80_SCHEMATICS=~/schematics python3 research/verify/run.py --self-test
```

which also validates the netlist parser against KiCad's own XML export before testing anything. The assertions covering this document:

- `alps-ics`
- `alps-no-matrix-diodes`
- `alps-row-drivers`
- `alps-shift-keys-parallel`
- `alps-column-buffers`
- `alps-no-debounce`
- `keyboard-adapter-mapping`
- `keyboard-connectors-differ`

If a claim below and its assertion disagree, one of them is wrong and the run says so. See [`verify/README.md`](verify/README.md) for why this exists.
