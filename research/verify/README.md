# Checking the claims

Every factual claim in `research/` that can be tested has an executable assertion here, and
the assertions run.

```sh
TRS80_SCHEMATICS=~/schematics python3 research/verify/run.py --self-test
```

Without `TRS80_SCHEMATICS` the netlist-backed claims skip and the run still passes — the same
convention `TRS80_TEST_DISKS` uses elsewhere in this project, because the KiCad sources are
third-party and are not in this repository. The ROM-backed claims always run; `roms/` is here.

## Why this exists

Two false claims shipped in four commits, both about the same sentence. The second was produced
*while correcting the first*. Neither was caught by review, because there was no step at which a
claim was tested — each was a query whose output was read and believed.

The first said "exactly two parts differ between Rev A and Rev G — the two ROM sockets". It came
from comparing each component's KiCad `Value` field, and it was wrong in a way that comparison
**could not have detected**: `Z3` is a 14-pin strapping block on Rev A and a 16-pin one on the
others, and its `Value` is empty on both.

That is the failure mode this folder guards against. The rule it produced:

> **A claim of the form "X is the only Y" must enumerate every Y and assert the complement is
> empty. A comparison that cannot produce the complement cannot support the claim.**

## What is here

| file | what |
|---|---|
| `netlist.py` | the KiCad netlist parser — the single parsing path for everything |
| `claims.py` | one assertion per documented claim, each carrying the sentence it defends |
| `run.py` | runs them, prints a report, exits non-zero on any failure |
| `emit.py` | regenerates `research/netlists/*.md` using the same parser |

`emit.py` sharing `netlist.py` with `claims.py` is deliberate: the published tables and the
assertions cannot disagree about what the netlist says, because they read it the same way.

## How the parser is trusted

Everything rests on `netlist.py`, so it is checked rather than assumed. `run.py --self-test`
re-exports every board as **KiCad XML** — a different format, produced by a different code path
inside `kicad-cli` — and asserts three things agree:

- the component set and every value,
- the node set, every `(reference, pin)`,
- the **partition of pins into nets**, with net names discarded.

That last one is the important one. It answers "are these two wired the same" without being
fooled by a rename, which is the trap that produced the second wrong claim.

All eleven boards pass: 1,894 components and 11,164 pin connections agreeing across two
independent parses.

The self-test has already earned its place twice. It found that KiCad escapes `/` as `{slash}`
inside a net name — and then, when the naive fix unescaped too early, that
`~{CLK{slash}2}` was being truncated to `2}`, because the hierarchy split must happen *before*
unescaping. Both are now regression claims.

## The assertions are not vacuous

An assertion that cannot fail is worse than none, so the harness is mutation-tested: corrupt the
data in exactly the way a claim denies, and confirm the claim fails. Twelve mutations, twelve
caught — a ROM select rewired, a socket pin moved, `Z3` given a sixteenth pin, the timer's `D`
input lifted off ground, its clock moved to the write strobe, `R25` changed to 220k, the
one-shot's reset repointed, `/SYSRES` extended to the drive-select latch, a diode added to the
key matrix, the two shift keys separated, a character generator swapped, and the keyboard
adapter's map emptied.

## Evidence classes

Only some claims can be mechanised. The rest say so rather than borrowing the confidence of the
ones that can:

| class | meaning | how it is checked |
|---|---|---|
| `NET` | connectivity | assertion against the exported netlists |
| `BOM` | a part's identity | assertion against the bill of materials |
| `ROM` | a byte in a ROM image | assertion against `roms/*.bin` |
| `RUN` | machine behaviour | running the emulator |
| `DOC` | a period document says it | quoted with a page number; not mechanisable |
| `DERIVED` | arithmetic over the above | assertion recomputing it |
| `UNRESOLVED` | sources conflict | carries the conflict table; never stated as fact |

## Adding a claim

Write the sentence in the document, then the assertion here with the same sentence as its text.
If you cannot write the assertion, the sentence is a `DOC` or `UNRESOLVED` claim and must be
marked as one in place.
