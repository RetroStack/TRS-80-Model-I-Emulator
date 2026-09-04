# research/

What the emulator's development established about the TRS-80 Model I — the machine, not the
emulator. The Model I across all its revisions is the subject; the emulator is the instrument
that proves things about it, alongside RetroStack's schematic reconstructions, the period
manuals, and the ROMs.

**Every factual claim here that can be tested has an executable assertion behind it**, and the
assertions run:

```sh
TRS80_SCHEMATICS=~/schematics python3 research/verify/run.py --self-test
python3 research/verify/mutate.py
```

Without `TRS80_SCHEMATICS` the netlist-backed claims skip and the run still passes.

## The documents

| file | what it is |
|---|---|
| [`revisions.md`](revisions.md) | **Which machine are we talking about.** The four US main boards, the two Japanese ones, and every wiring difference between them — a list that is asserted to be complete. |
| [`keyboard.md`](keyboard.md) | The matrix, the wire-OR that makes a read the sum of the selected rows, the numeric keypad the machine cannot see, and the ROM scan timings that make emulated typing drop characters. |
| [`video.md`](video.md) | **The screen.** A kilobyte at `3C00`, seven bits stored and the eighth rebuilt by a NOR gate, block graphics, the character generators, and what 32-column mode really does. |
| [`cassette.md`](cassette.md) | **Tape.** A two-bit DAC whose rest state is not zero, an input flip-flop that any port `FF` write clears, the motor relay, and the 255-byte leader. |
| [`sources.md`](sources.md) | Every source, what kind of thing it is, how much it can carry, and where each has been caught being wrong. |
| [`netlists/`](netlists/README.md) | All eleven boards as text: every component, every pin, every connection, `grep`-able. Generated, not transcribed. |
| [`verify/`](verify/README.md) | The harness. One assertion per documented claim, a parser validated against a second format, and mutation tests proving the assertions can fail. |

### Board-by-board readings

| file | what it is |
|---|---|
| [`schematics-model-1-rev-g.md`](schematics-model-1-rev-g.md) | The Rev G main board, sheet by sheet. |
| [`schematics-japanese-model-1.md`](schematics-japanese-model-1.md) | The Japanese board: two character generators and a flip-flop selecting between them from port `FF` bit 7, and how it differs from Rev G. |
| [`schematics-model-1-ei-rev-d.md`](schematics-model-1-ei-rev-d.md) | The Expansion Interface Rev D: the `37Ex` decode, the 40 Hz timer and how it is acknowledged, the interrupt buffers, the FD1771 and its drive-select latch, the printer, the cassette relay and the RAM banks. |
| [`schematics-percom-doubler.md`](schematics-percom-doubler.md) | The Percom Doubler: two controllers on one board and the `37EC` write that chooses between them. |
| [`schematics-model-1-rs232.md`](schematics-model-1-rs232.md) | The RS-232-C card: an HD6402 and a COM8116 on ports `E8`–`EB`, and why a status register that reads zero deadlocks a driver. |

Where the emulator does something the period documentation gets wrong — the port-`FF` width
readback, the mode-select inversion, the cassette DAC's rest voltage, the two Japanese
character generators — the reasoning is carried in the code at the point of use and traced
back to the sheet here.

Documents still to be written are referred to as `` `floppy.md` *(planned)* `` rather than
linked, so nothing in this folder is a dead link.

---

Checked by `readme-lists-every-document`:

- `readme-lists-every-document`
