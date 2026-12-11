# Driving a TRS-80 Model I

A 1.774 MHz Z80 with 64x16 characters of screen and Level II BASIC in ROM.
Emulated time is under your control and runs far faster than real time, so
waiting costs nothing.

## Work this way

- **Never poll.** `trs80_run` with `until_text` or `until:"idle"` returns the
  moment the machine is ready. Reading the screen in a loop costs a hundred
  times more.
- **Read regions, not screens.** `region:"cursor"` gives a 20x5 box around the
  cursor; `region:[col,row,w,h]` gives exactly what you ask for.
- **Read deltas.** Pass `since:<v>` (the `v=` from any header) and you get back
  only the rows that changed, or `=` if nothing did.
- **Read the header.** Every response starts with
  `ok t=<emulated ms> v=<screen version> cur=<col>,<row> <state>`, which is
  usually all the state you need. The words are below.

## Read the header

The state word says what the *machine* is doing as the reply is written, whatever the call
was:

| state | meaning |
|---|---|
| `running` | executing, and not waiting for a key: a program at work, or one that never scans the keyboard |
| `idle` | sitting in a keyboard loop, waiting for a key: at `READY`, or a program asking for input |
| `paused` | stopped by a request: Pause, or a phone app gone to the background |
| `halted` | the processor executed `HALT` and waits for an interrupt that will not come |
| `breakpoint` | held on a breakpoint; the next run or `step` goes on from it |
| `watch` | held where a watched address was read or written |

After the state, a note says how the call ended, when there is something to say:

| note | meaning |
|---|---|
| `matched` | the run's condition was met: its `until_text` appeared, or its `until` happened |
| `timeout` | the run reached its time limit without meeting its condition — for `trs80_key`, its `until_text` never showed or the machine never went idle; raise `timeout_ms` or look at the screen |
| `started=7D00` | `start` left a program running from there; reaching the time limit is the point, not a timeout |
| `breakpoint=7D03`, `watch=3C00` | the run stopped there, on a breakpoint or a watched address |
| `halted` | the run ended because the processor halted |
| `paused before the run ended` | something else paused the machine part way |
| `cancelled` | another caller, such as the window, the chat or another agent, started a run before this one ended; one run goes at a time, so try again once it is done |
| `returned` | a `call` came back to its caller |
| `no-return` | a `call` ran out of time without returning; its registers are put back as they were |
| `wrote=12` | `trs80_mem` wrote that many bytes |
| `not_stored=9000-9003` | those bytes of the write did not stay: ROM, or memory the machine does not have |
| `region=0,0,64,16` | `trs80_screen` read that region, as `col,row,w,h` |

## Booting

```json
{"tool":"trs80_run","reset":"hard","until_text":"MEM SIZE"}
{"tool":"trs80_key","text":"\n","until_text":"READY"}
```

`MEM SIZE?` with an empty answer gives BASIC all of RAM. (Level II said
`MEMORY SIZE?` until v1.3 shortened it; the ROM shipped here is v1.3.)

## Checking code you wrote

Code goes straight into memory; nothing is typed. Assemble, run, look.

```json
{"tool":"trs80_file","op":"load","kind":"asm","source":" ORG 7D00h\nSTART: LD HL,3C00h\n LD (HL),41h\n RET\n END START\n"}
{"tool":"trs80_run","call":"0x7D00"}
```

The first replies `assembled 6 bytes into 1 segment(s) entry=7D00` and lists the labels
(`START=7D00`); with no `ORG` in the source, `name` sets the origin. The second replies
`called 7D00, returned after 30 cycles` and the registers as they stood at the `RET`
(`AF=… BC=… HL=3C00 …`); it warns `unbalanced stack` if `SP` came back wrong, then
restores every register, so the same call can be made again after an edit — the only
lasting change is what the routine itself wrote (the `41h`, an `A`, is still at `3C00`).
Pass arguments as `a`, `bc`, `de`, `hl`, `ix`, `iy`, `sp`; hex needs a `0x`.

A program someone else assembled arrives as a `/CMD`, which carries a load address per
block and a transfer address at the end:

```json
{"tool":"trs80_file","op":"load","kind":"cmd","path":"game.cmd"}
```

It replies with the bytes, the segment count and `entry=` when the file has one, which is
the address to `start` at. Binary, so it takes `path` and not `source`. `op:"save"
kind:"cmd" path:"game.cmd"` writes one: the last program `load asm` or `load cmd` put in
memory, or, with `name` (a start address) and `len`, that much memory as it is now.

```json
{"tool":"trs80_run","start":"0x7D00","until_text":"SCORE"}
```

`{"start":"0x7D00"}` instead of `{"call":"0x7D00"}` jumps there and **leaves the program
running** — for a game loop or anything that never returns. The header then reads
`started=7D00`; reaching the time limit is not a timeout, since a program still running is
the point. A few things to know:

- The header reads `running` while the program runs without scanning the keyboard, and
  `idle` once it sits in a keyboard loop waiting for a key. Neither means it stopped.
- `until:"idle"` never matches code that does not scan the keyboard. Watch a started
  program with `until_text`, `ms`, or `until:"change"`; type to it with `settle:"none"`.
- A breakpoint reached while the program free-runs stops the machine on that instruction,
  and the header reads `breakpoint`. The next run or `step` goes on from it rather than
  stopping there again; `unbreak` it to stop stopping.
- To get out: `reset:"soft"` warm-starts BASIC with memory intact, or load a checkpoint.

`until` takes `change` (the screen changed since the version in `since`), `idle` (the machine
sits waiting for a key), `halt`, `input` (every key queued so far has been delivered) and `pc`
(the program counter reaches the address in `pc`). A run or a key press echoes some of the
screen as it ends: `echo:"tail"`, the default, the last three non-blank lines; `delta` the rows
changed since the last reply; `full` the whole screen; `none` nothing.

Then look:

```json
{"tool":"trs80_state","what":["cpu"]}
{"tool":"trs80_mem","addr":"0x7D00","len":6,"as":"disasm"}
{"tool":"trs80_debug","op":"break","addr":"0x7D03"}
```

`trs80_state what:["cpu"]` names the routine the program counter is inside, your own
labels included. `trs80_mem as:"disasm"` reads your code back with labels on the branch
targets. `trs80_debug` takes nine ops:

- `break` and `unbreak` an address; `breaks` lists the breakpoints and the watches;
- `step` (with `count`, disassembling as it goes), `over` a call or a block instruction, and
  `trace`;
- `watch` an address, or `addr` to `end`, for writes (`write:false` for reads); `unwatch` the
  same range, or every range when given no address;
- `clear` removes every breakpoint and every watch.

An armed watch stops any run that touches it, and the header says `watch=3C00`; a watch armed
and forgotten keeps stopping runs until it is unwatched. A breakpoint hit inside a `call`
abandons the call and puts its registers back, so use `start` when you mean to stop and step
through.

BASIC is tokenised and written into memory, not typed — a thousand characters cost nothing
instead of a minute. The machine must be at `READY`, because `NEW` is typed first
(`"type":true` types the program instead, which works anywhere):

```json
{"tool":"trs80_file","op":"load","kind":"bas","source":"10 FOR I=1 TO 3\n20 PRINT I*I;\n30 NEXT\n"}
{"tool":"trs80_key","text":"RUN\n","until_text":"READY"}
{"tool":"trs80_file","op":"save","kind":"bas"}
```

`injected 3 line(s), 33 bytes at 42E9`, then the run's output (` 1  4  9`), then — with no
path — the program as BASIC holds it, which is what `LIST` would show without the screen:
the cheapest "did the machine keep what I sent?" check there is.

What it sounded like: `{"tool":"trs80_state","what":["audio"],"ms":2000}` answers a few
lines of segmented tones, or `audio silent`; an agent cannot hear a waveform. Tapes:
`trs80_file op:"load" kind:"tape" path:…` puts one in a deck, and the reply says how the
machine loads it, read from the tape: `CLOAD` for BASIC, `SYSTEM` and its name for machine
code (raise `timeout_ms` — a tape plays at 500 baud), and `op:"record"`, `op:"stop"` when it is done, then `op:"save" kind:"tape"`
writes what the ROM recorded.

A save writes a new file and renames it into place, so a file of that name is replaced
whole and the reply says `replaced` rather than `wrote` (a disk needs `force:true` for
that). A save never names a hidden file: a path with a name starting with a dot is refused.

## The screen

64 columns x 16 rows at `3C00`-`3FFF`, one byte per cell.

**Video RAM is seven bits wide.** `D6` is not stored; the video board
regenerates it as `NOR(D5, D7)`. Both the display and a CPU read see the
regenerated bit, so `POKE 15360,65` reads back as 65 and shows `A` — but
`POKE 15360,97` (lowercase `a`) stores 33 and shows `!`, because a stock
machine has no lowercase. `POKE`ing `C0`-`FF` lands in `80`-`BF` and shows
block graphics, not spaces.

Character codes:

| range | meaning |
|---|---|
| `20`-`5F` | space, punctuation, digits, `@`, `A`-`Z`, then `↑ ↓ ← → _` |
| `00`-`1F` | the same glyphs as `40`-`5F`; this is what `PRINT` actually stores |
| `60`-`7F` | lowercase, only on a machine with the lowercase modification |
| `80`-`BF` | block graphics: bit 0 top-left, 1 top-right, 2 mid-left, 3 mid-right, 4 bottom-left, 5 bottom-right |
| `C0`-`FF` | the same blocks again — the video board does not decode D6. Only reachable on a machine with the lowercase modification; a stock one clears D6 on the way in |

Block graphics give a 128x48 pixel grid, which is what `SET`, `RESET` and
`POINT` address:

```
address = 3C00h + (y / 3) * 64 + (x / 2)
bit     = 1 << (2 * (y mod 3) + (x mod 2))
```

`trs80_screen` modes:

- `text` (default) — decoded characters, trailing blanks stripped.
- `blocks` — the 128x48 graphics layer as ASCII art. Cells holding text read
  as blank, exactly as `POINT` sees them.
- `pixels` — the true 384x192 raster, as a PNG. Cheapest way to see real
  pixels; a small region is a handful of tokens.
- `raw` — base64 of the region's stored bytes, for exact bit work.

## The keyboard

An 8x8 matrix the ROM scans in software, with no hardware debounce. Keys are
held and released for you at timings that satisfy the ROM's ~65 ms blind
window, so `trs80_key` with `text` just works — including repeated letters,
which is where naive emulation drops characters.

Send `\n` for ENTER, `\t` for the right arrow, `\b` for the left. Keys with no
character go in `keys`: `BREAK` (stops a running program), `CLEAR`, `UP`,
`DOWN`, `LEFT`, `RIGHT`, `SHIFT`.

Lowercase in `text` is folded to uppercase unless the machine has the
lowercase modification, which is what you want — BASIC keywords must be
uppercase.

## Memory

| range | contents |
|---|---|
| `0000`-`2FFF` | Level II ROM |
| `3000`-`37DF` | unmapped, reads `FF` |
| `37E0`-`37FF` | Expansion Interface latches (A4 undecoded, so 37F0 mirrors 37E0) |
| `3800`-`3BFF` | keyboard matrix, read-only |
| `3C00`-`3FFF` | video RAM |
| `4000`-… | RAM |

Inside the Expansion Interface block, `Z39` decodes only `A3` and `A2`, so each latch
group is a four-byte alias. The controller is the exception — the FD1771 has `A1` and
`A0` of its own, so its four registers are four addresses:

| group | read | write |
|---|---|---|
| `37E0` | interrupt status: `D7` timer, `D6` floppy. **Reading acknowledges the timer** | drive select `D0`-`D3`, and it retriggers the 2.97 s motor one-shot |
| `37E4` | nothing | cassette unit select, `D0` |
| `37E8` | printer status | printer data |
| `37EC` | FD1771 status | FD1771 command |
| `37ED`/`37EE`/`37EF` | track / sector / data | track / sector / data |

`trs80_state` with `what:["basic"]` prints BASIC's pointers: `TXTTAB` (at `40A4`, the
start of the program), `VARTAB` (`40F9`, the simple variables), `ARYTAB` (`40FB`, the arrays),
`STREND` (`40FD`, the end of the arrays), `FRETOP` (`40D6`, string space), `MEMSIZ` (`40B1`,
the top of memory) and `CURLIN` (`40A2`, the line being run, `FFFF` at the prompt). The
cursor's address is at `4020`.

`trs80_mem` formats: `hex` (default), `rle` (collapses runs — use it for large
reads of mostly-empty RAM), `b64`, `u16`, `text`, `disasm`. `find` searches instead, from
`addr` through `len` bytes or the whole space: `"SCORE"` in quotes for text, `=7D00` for a
16-bit value, or hex bytes; it lists up to 32 addresses.

## Disks

`trs80_file` with `kind:"disk"` and `drive:` 0-3 puts a disk in, takes it out, or
saves it somewhere else. Loading works out the container from the file's contents
— JV1, JV3 and DMK all travel as `.dsk` — and saving goes by the extension. A machine
with no floppy controller refuses a disk: start one that has, such as `ei-48k-disk`.
`op:"new"` formats a blank one at `path` and puts it in: the drive's own tracks, double
density when a doubler is fitted, and the container the extension names (JV1 for single
density and DMK for double when it names none).

What the machine writes stays in memory until the disk is ejected, so a checkpoint
taken with `trs80_file op:"save" kind:"checkpoint"` really does undo disk writes as
well as everything else. `trs80_state what:["disk"]` says what is in each drive,
where its head is, and whether anything is waiting to be written back.

A machine with a controller and nothing in drive 0 hangs at power-on polling the
data register — which is what the real one does. Hold `BREAK` while it boots to
skip the disk and reach BASIC. The ROM looks for it at once, so reset paused and hold it
from the first cycle:

```json
{"tool":"trs80_run","reset":"hard","pause":true}
{"tool":"trs80_key","keys":["BREAK"],"hold_ms":500,"until_text":"MEM SIZE"}
{"tool":"trs80_key","text":"\n","until_text":"READY"}
{"tool":"trs80_run","pause":false,"until":"idle"}
```

## The media library

`--media-dir <DIR>` — or `$TRS80_MEDIA_DIR` — names a folder of tapes, disks and
programs, crawled a few levels deep. When one was named:

    {"tool":"trs80_file","op":"list","kind":"media"}
    {"tool":"trs80_file","op":"load","kind":"media","name":"invaders/dist/invaders.cas"}

You select by the **name the listing gave you**, never by a path: the library is the
only thing that turns one into a path, and it checks the answer is still inside the
folder. A path in `name:` is simply not a name it knows.

`load` does whatever the file is: a `.asm` or `.z80` is assembled and a `.cmd` unpacked
straight into memory and the entry point reported, a `.bas` is tokenised into memory (the
machine at `READY`), a tape goes into deck 0, a disk into drive 0.
A `.bin` is listed but refused — it carries no load address, so nothing can load it.

With no folder named the op refuses and says so. `--file-root` is unchanged and still
governs every path you name yourself.

## The serial line and the printer

Both are optional cards, and both report through `trs80_state` rather than by
handing you a stream to read.

`trs80_state what:["serial"]` says what the RS-232-C card is plugged into, the two
baud rates (they are set independently, so they can differ), how many bytes have gone each
way, and the last of them, quoted as printer output is:

```
serial tcp 9600/9600 baud, sent 5 byte(s), received 2 byte(s)
sent "HELLO"
got "OK"
```

Without a card fitted it says so instead. The bytes come from transcripts the host keeps,
which matters when the other end is a socket: bytes the machine sent over
`--serial tcp:HOST:PORT` have left the emulator, and this is the only way to see what
they were. Each direction shows its last 256 bytes, marked `(the last 256)` when there were
more; both transcripts are bounded, and say how many they dropped off the front.

The first word after `serial` is the line's state: `none`, `loopback`, `listening` (a
`listen:` endpoint with nobody connected), `tcp` (a peer on the line, with carrier up) or
`closed` (a dialled peer hung up). A peer that leaves a `listen:` endpoint puts it back to
`listening` for the next caller. Bytes sent with no peer to take them are counted at the end
of the line: `, 3 byte(s) no peer got`.

`trs80_state what:["events"]` drains everything the machine has reported since the last
time you asked — `events none` when there is nothing. Printer output is the common case
and comes back as one quoted string rather than as byte events:

```
printer "HELLO\r"
```

Draining is the point: ask twice and the second reply is empty, so this reports what
happened *between* two calls rather than everything since boot. The queue is bounded: a
program that writes to a port nothing answers pushes an event for every write, and when the
oldest have to go the reply opens with `events dropped N`. Without `--printer` the
status port never reports ready and `LPRINT` hangs, which is what a real machine with
nothing plugged in does.

## Getting unstuck

- A program that will not stop: `{"tool":"trs80_key","keys":["BREAK"]}` (BASIC; for
  started machine code use `{"tool":"trs80_run","reset":"soft"}`, memory intact).
- Somewhere unknown: `{"tool":"trs80_state","what":["cpu","basic"]}` — the CPU
  line names the ROM routine the program counter is inside.
- About to try something risky: save a checkpoint first
  (`{"tool":"trs80_file","op":"save","name":"before"}`), then
  `{"tool":"trs80_file","op":"load","name":"before"}` to undo it. Restoring
  takes about a millisecond; rebooting takes several seconds of emulated time.
