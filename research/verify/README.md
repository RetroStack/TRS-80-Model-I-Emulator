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

The largest application of that rule is `us-revision-differences-are-complete`, which holds all
71 nets that differ between the US boards and requires the set to match exactly. It is what
turns "here are the differences we found" into "here are the differences". Two of the nine
listed differences had been missed by reading the drawings, and were found only once every net
was compared mechanically.

## What is here

| file | what |
|---|---|
| `netlist.py` | the KiCad netlist parser — the single parsing path for everything |
| `claims.py` | one assertion per documented claim, each carrying the sentence it defends |
| `run.py` | runs them, prints a report, exits non-zero on any failure |
| `emit.py` | regenerates `research/netlists/*.md` using the same parser |
| `mutate.py` | corrupts the data one claim at a time and requires that claim to fail |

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

An assertion that cannot fail is worse than none: it looks like verification and provides none.
So the harness is mutation-tested, and the mutations are a committed script rather than
something done once by hand:

```sh
TRS80_SCHEMATICS=~/schematics python3 research/verify/mutate.py
```

Most mutations corrupt the parsed data in memory. Two write into `research/`, and one edits a
KiCad source sheet — the only way to prove that `enable-pins-are-clear-of-the-data-rows` really
watches the drawing rather than a copy of it. All of those restore from the original bytes, and
the run checks afterwards that nothing was left behind.

Each mutation corrupts the data in exactly the way one claim denies, and that claim is
then required to fail. **Fifty-nine mutations, fifty-nine caught.** A mutation the claim
survives is printed as `SURVIVED`, and that is a defect in the claim.

Writing it down as a script immediately paid for itself. The first run reported **ten
survivors**, against claims that a hand-run had previously "confirmed":

- **Six were the harness's own fault.** `nets` is the authoritative structure and
  `_pin2net`/`_pin2short` are derived from it, so a mutation that wrote only the derived maps
  was not a mutation at all — every claim using `pins_on` or `partition` read straight past it.
  Three more aimed at the wrong pin, and one tried to rename a net that has no pins on it, which
  is precisely the defect that claim exists to describe.
- **Four were real.** `alps-row-drivers` and `alps-column-buffers` each checked that the *set*
  `A0`–`A7` (or `D0`–`D7`) appeared somewhere on the two packages, while the document prints the
  full row-by-row and element-by-element table. Swapping two rows left the set intact and the
  claim passed. `port-ff-identical-across-us-revisions` checked the DAC resistor values on Rev G
  only, so changing Rev A's `R55` went unnoticed. Both now assert the whole table on every
  board.

The tables turned out to be correct — but nothing in the harness had been checking them, and a
count of passing assertions had said otherwise.

## Evidence classes

Only some claims can be mechanised. The rest say so rather than borrowing the confidence of the
ones that can:

| class | meaning | how it is checked |
|---|---|---|
| `NET` | connectivity | assertion against the exported netlists |
| `BOM` | a part's identity | assertion against the bill of materials |
| `ROM` | a byte in a ROM image | assertion against `roms/*.bin` |
| `RUN` | machine behaviour | running the emulator; `run.py` cannot do this, so the document carries the steps to reproduce it |
| `DOC` | a period document says it | quoted with a page number; not mechanisable |
| `DERIVED` | arithmetic over the above | assertion recomputing it |
| `UNRESOLVED` | sources conflict | carries the conflict table; never stated as fact |

## Claims about the documents themselves

Four assertions police the prose rather than the hardware, and both belong to this file:

- `claims-and-docs-do-not-drift`
- `documents-invent-no-designators`
- `documents-have-no-dangling-links`
- `harness-counts-are-not-stale`

The second sweeps every netlist-backed document for `Z`/`R`/`C`/`CR`/`SW`/`J`/`CN`/`K`/`TP`/`RP`
references and requires each to name a real part on a board that document is about. It exists
because `keyboard.md` once credited the keyboard's LED to an `R9` that has never been on that
board. Documents about boards with no KiCad source — the RS-232 card, the Percom Doubler — are
out of its scope and say so in the assertion, rather than being silently exempt.

It checks the *union* of a document's boards, which is weaker than it first reads: `keyboard.md`
is about the keyboard and the main boards, so a reference is accepted if any one of them has it.
Deleting the keyboard's `R2` does not fail the claim, because the main boards have an `R2` too.
It catches a designator that exists nowhere — which is the mistake that has actually happened —
and not one attributed to the wrong board.

`documents-have-no-dangling-links` requires every relative link in `research/` to resolve. The
documents still being written are referred to as `` `video.md` *(planned)* `` rather than linked,
so the folder has no dead link at any commit and the check will catch a planned document that
lands under a different name.

Both are mutation-tested by writing into `research/` — a probe file with a link to nothing, and a
stray `Z999` appended to `revisions.md` — and `restore()` puts the folder back from the original
bytes.

## Verified, not yet documented

A claim may declare no document. That means the fact is verified and the assertion runs, but no
prose has been written for it yet — the remaining documents are still being written. The drift
check requires every such claim to appear in this list, so nothing verified can be quietly
forgotten:

- `level2-leader-is-255-bytes` — awaiting `cassette.md`.

## Adding a claim

Write the sentence in the document, then the assertion here with the same sentence as its text.
If you cannot write the assertion, the sentence is a `DOC` or `UNRESOLVED` claim and must be
marked as one in place.
