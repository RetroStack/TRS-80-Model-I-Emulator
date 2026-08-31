# The schematics as text

Eleven boards, every component, every pin, every connection — in a form you can `grep`.

A schematic is a picture, and a picture cannot answer "what else is on this net?" without a
person tracing wires. These files can. They are generated from the KiCad sources with
`kicad-cli sch export netlist`, so they are not a reading of a drawing — they are the
drawing's own connectivity, mechanically extracted.

## The boards

| file | board | components | nets | connections |
|---|---|---|---|---|
| [`reva.md`](reva.md) | Model I main board, **Rev A** | 221 | 377 | 1540 |
| [`revd.md`](revd.md) | Model I main board, **Rev D** | 225 | 377 | 1552 |
| [`reve.md`](reve.md) | Model I main board, **Rev E** | 225 | 377 | 1552 |
| [`revg.md`](revg.md) | Model I main board, **Rev G** | 230 | 375 | 1562 |
| [`jap20.md`](jap20.md) | Japanese main board, **Jap20** | 253 | 410 | 1543 |
| [`jap50.md`](jap50.md) | Japanese main board, **Jap50** | 253 | 410 | 1543 |
| [`ei.md`](ei.md) | **Expansion Interface** Rev D | 185 | 337 | 1346 |
| [`alps.md`](alps.md) | **ALPS keyboard** | 75 | 55 | 227 |
| [`kbadapter.md`](kbadapter.md) | Keyboard adapter, Tandy ↔ TEC | 2 | 20 | 39 |
| [`psu.md`](psu.md) | Power supply | 10 | 11 | 32 |
| [`xrx3.md`](xrx3.md) | XRX III | 11 | 22 | 42 |

## How to read one

Each file has three views of the same information, which is what makes it checkable against
itself:

- **Components** — reference, value, and the sheet it lives on.
- **Connections** — for each pin: its name, its net, and *what else is on that net*. This is
  the view that answers "what is `Z59` pin 12 wired to?". Nets with more than twelve pins
  (power, ground, the data bus) are named rather than expanded, because listing every pin of
  `+5V` under every pin of `+5V` helps nobody.
- **Nets** — every net, with every pin on it. This is the view that answers "what is on
  `/37E0_READ`?".

Pin names come from the netlist where it carries them, and from the symbol library where it
does not — KiCad omits the name on multi-unit symbols, which is most of the 74-series parts.

## Two things these files are not

**They are not the boards.** They are RetroStack's reconstructions of the boards, and a
reconstruction can contain a drafting error that the physical board does not. One such error
is documented below and it is a large one.

**They are not a substitute for the drawings.** A netlist has no geometry, so it cannot tell
you that two gates sit side by side, or that a note in the corner says
"Any write to port … will reset flip-flop". Read them alongside the schematics, not instead
of them.

## Verified three ways

Every file was checked before it was written, and every check passed:

1. **Internally.** Every node names a component that exists; every pin number is valid for
   that component's symbol; and the net view and the pin index agree on the total connection
   count. **Zero problems on all eleven boards.**
2. **Against the bills of materials**, which are a separate artefact from the schematic. For
   the four boards that ship a BOM — Rev G, Jap20, Jap50 and the Expansion Interface —
   **every BOM reference appears in the netlist**, with no exceptions. The netlist carries a
   few extra references the BOMs omit, and the complete list is short: `J4` on all four boards,
   `J1`–`J3`, `J5` and `J10` on the Expansion Interface, `CN2` and `TP1` on the Japanese boards,
   and `C_C58` on Rev G. All but the last are connectors and a test point, which a BOM would not
   list because they are not parts you buy. `C_C58` is a fitted-position that is meant to stay
   empty, and the Rev G BOM says so in its own note — see below.
3. **Against independent sources**, for the claims that matter. The Expansion Interface's
   `Z43` decode inputs, its timer flip-flops, its motor one-shot values and its `/SYSRES`
   distribution all match the Radio Shack service manual. The Rev G part-to-designator map
   matches the 1978 Radio Shack parts list on every IC. The keyboard adapter's pin map is
   confirmed by two boards it was derived from and by the ROM.

## Two positions on Rev G carry a designator that is already used

Rev G's netlist has `C_C58` and `C_R67`, which look like placeholders and are not. Both are
real, wired parts on the `Cassette Interface` sheet:

| ref | symbol | value | where |
|---|---|---|---|
| `C_C58` | `Device:C` | 0.1 µF | across the relay contacts, with `CR9`/`CR10`, `J3` and `K1` |
| `C_R67` | `Device:R` | 220 Ω | `CASSIN` to `GND`, with `C24` and `J3` pin 4 |

The prefix marks a **duplicate silkscreen designator**. The board has two positions labelled
`C58` and two labelled `R67`, so KiCad cannot use the printed name twice, and the Rev G bill of
materials disambiguates them by location in its own notes:

- `C58` — *"C58 is located to the right of ROM B; C58 next to the relay stays empty (!!!)"*
- `R67` — *"R67 is located to the left of Z42"*, against *"C_R67 is located to the left of K1"*

So `C_R67` (220 Ω) **is** in the bill of materials, in the row it shares with `R19`. `C_C58` is
not, and the note explains why: that position is drawn but deliberately left unfitted. Neither
is unconnected, and an earlier version of this document said both were.

## Two boards that turn out to be one

Comparing the generated files directly, with only the revision name normalised:

- **Rev D and Rev E are electrically identical** — same components, same nets, same
  connections, no differences at all.
- **Jap20 and Jap50 are electrically identical** — likewise.

Whatever separates those pairs is mechanical, or a revision digit, and not something software
or a circuit reader will ever see. Two documents can describe four boards.

## A defect in the US main-board sources, and the fix

**All four US main-board schematics used to short `D2` to `D6`.** They no longer do. The section
is kept because how it happened is worth knowing, and because the root cause is a trap anyone
drawing a bus ladder in KiCad can fall into.

### What it looked like

`D2` had no pins at all and `D6` had 20, where every other bit had 8 or 9:

| board | D0 | D1 | **D2** | D3 | D4 | D5 | **D6** | D7 |
|---|---|---|---|---|---|---|---|---|
| Rev A/D/E/G, before | 9 | 9 | **0** | 9 | 8 | 8 | **20** | 9 |
| Rev A/D/E/G, after | 9 | 9 | **9** | 9 | 8 | 8 | **8** | 9 |
| Jap20 / Jap50 | 7 | 7 | 7 | 7 | 6 | 6 | 7 | 8 |

The Japanese boards never had it.

### The cause: a pin offset equal to the row pitch

`74LS367_Split` unit 1 carries the package's `/1G` output-enable on pin 1, at symbol-local
`(0, +6.35)` — **pointing up**. The data ladder's row pitch is **exactly 6.35 mm**. So the
enable pin's tip always lands precisely on the data row above:

| symbol | placed on | enable tip lands on |
|---|---|---|
| `Z67` unit 1 | the D5 row | the **D6** wire |
| `Z68` unit 1 | the D1 row | the **D2** wire |

The `~{MEM}` line — the address decoder's memory-select, from `Z74` — drops onto both pins. So
`D6` — `Z67.1` — `~{MEM}` — `Z68.1` — `D2` became a single net, and the two 74LS367s that gate
ROM and RAM data onto the CPU bus had their output-enables tied to data bit 6.

**Nothing about the drawing looks wrong.** The ladder is regular, and the enable pin lands dead
on the row above, so it reads as a deliberate T-junction rather than a collision. That is what
made it survive so long.

It is also why KiCad's rule check named a different pair on different runs: three labels were on
one net, and the report names a *pair*. Both of these were real output from the same file:

```
[multiple_net_names]: Both D2 and D6 are attached to the same items; D2 will be used
    @(261.62 mm, 100.33 mm): Label 'D2'
    @(261.62 mm,  74.93 mm): Label 'D6'
```

```
[multiple_net_names]: Both D2 and ~{MEM} are attached to the same items; D2 will be used
    @(261.62 mm, 100.33 mm): Label 'D2'
    @( 27.305 mm, 42.545 mm): Hierarchical Label '~{MEM}'
```

**A single ERC run tells you a pair, not the set.** Reading one run and concluding the other
form was wrong is a mistake made here once already.

### The PCB was always right, and defined the fix

The copper never had the short, and its netlist is what the schematic should have said:

| PCB net | pads | membership |
|---|---|---|
| `/Address Decoder/~{MEM}` | 3 | `Z67.1`, `Z68.1`, `Z74.6` (`Z74.3` on Rev A/D/E — the gate moves in Rev G) |
| `/D2` | 9 | `J100.10`, `J4.32`, `Z18.2`, `Z44.3`, `Z46.11`, `Z59.12`, `Z68.5`, `Z75.13`, `Z76.4` |
| `/D6` | 8 | `J100.15`, `J4.24`, `Z14.2`, `Z44.13`, `Z55.10`, `Z60.5`, `Z67.5`, `Z75.9` |

9 + 8 + 3 = 20, exactly the pins that had been merged. Two independent sources in this folder
agree with it: `J100.10` on `D2` and `J100.15` on `D6` is what the keyboard adapter's Tandy pin
map says, and `Z59.12` on `D2` is the 1978 manual's *"D2 is connected to pin 12 of Z59 … controls
the status of the recorder's motor"*.

### The fix

On each of the four `RAM_ROM_Interface.kicad_sch` sheets, the horizontal data wire is broken
around each enable-pin tip — a 5.08 mm gap — and the orphaned left stub carries a fresh `D6` or
`D2` label. That stub holds the buffer's output (`Z67.5` / `Z68.5`), so without the label bit 6
and bit 2 would never reach the bus.

No symbol moved, no unit was re-assigned, no pin number changed, so the PCB stays valid. Moving
the symbol instead would not work: the enable offset equals the row pitch, so the tip lands on a
data row from any row and mirroring only moves the collision to the row below.

**Every US board's schematic netlist now equals its own PCB's copper on all three nets**, which
is what `us-boards-d2-d6-are-separate` checks — against the `.kicad_pcb`, not a hard-coded list.
`enable-pins-are-clear-of-the-data-rows` guards the geometry, so re-dragging one of those wires
over an enable pin fails the run.

## Reproducing them

```sh
TRS80_SCHEMATICS=~/schematics python3 research/verify/emit.py
```

That exports each board with `kicad-cli` and regenerates these files. It uses the same parser
as the assertions in [`../verify/claims.py`](../verify/claims.py), so the tables here and the
claims that cite them cannot disagree about what the netlist says.

The parser is itself checked — `run.py --self-test` re-exports every board as KiCad XML, a
different format down a different code path, and requires the component set, the node set and
the partition of pins into nets to agree. That check has caught two real bugs in it, both to do
with KiCad escaping `/` inside a net name.

## How the claims here are checked

Every factual claim in this document has an executable assertion in [`../verify/claims.py`](../verify/claims.py). They are run by:

```sh
TRS80_SCHEMATICS=~/schematics python3 research/verify/run.py --self-test
```

which also validates the netlist parser against KiCad's own XML export before testing anything. The assertions covering this document:

- `ei-37ex-decode-inputs`
- `ei-a4-reaches-other-things`
- `ei-timer-acknowledge-on-read`
- `ei-motor-oneshot`
- `ei-oneshot-clears-drive-select`
- `ei-sysres-distribution`
- `ei-interrupt-bits`
- `ei-r16-r24-are-not-int-pullups`
- `ei-drq-unconnected`
- `ei-j5-no-side-select`
- `us-boards-d2-d6-are-separate`
- `enable-pins-are-clear-of-the-data-rows`
- `net-names-may-contain-slashes`
- `no-kicad-escapes-leak-into-docs`

- `netlist-tables-match-the-netlists`
- `bom-references-all-appear-in-netlist`

- `netlists-are-internally-consistent`

- `revg-duplicate-silkscreen-designators`

- `erc-quotes-match-the-tool`

If a claim below and its assertion disagree, one of them is wrong and the run says so. See [`../verify/README.md`](../verify/README.md) for why this exists.
