# trs80-cli

The command-line front-end for the TRS-80 Model I emulator: the `trs80` binary.

Every other crate in the workspace is a library. This one is the program: it parses the
arguments, builds a `Session`, and hands it to whichever front-end the subcommand names.
The subcommands are thin — the work is always in the crate behind them, and `run`, `tool`,
`serve` and `mcp` all reach the machine through the same `trs80-agent` dispatcher, so what
you can do from a shell and what an agent can do are the same set of things.

## Using it

```sh
trs80 run --type 'PRINT 2+2\n'          # boot, type, print the screen
trs80                                   # the desktop window, no arguments needed
trs80 gui --preset ei-48k               # the same, with a machine chosen
trs80 gui --media-dir ~/games           # a folder to pick games from
trs80 serve                             # live screen at http://127.0.0.1:8080
trs80 mcp --gui                         # an agent and a person, one machine
trs80 asm demo.asm --run                # assemble into memory, call it, show registers
trs80 basic run prog.bas                # tokenise into memory and RUN
trs80 tape info game.cas                # what is on it, and whether the signal is sound
trs80 presets
trs80 doctor
```

Every subcommand prints something a person can read rather than a blob — `tape info`
reports what a cassette actually holds, record by record. This is a real tape, from the
[games repository](https://github.com/RetroStack/TRS-80-Model-I-Games) that grew out of this
one:

```text
breakout.cas — CAS, 2447 bytes on disk
  2447 bytes of tape data
  SYSTEM file "BRKOUT", 9 record(s), 2136 bytes
    7000..7100  256 bytes
    ...
    7800..7858  88 bytes
  entry 7000
```

Results go to stdout: the screen, a tool's reply, a file written with `-`. Everything the
emulator says about the run goes to stderr, each line starting `trs80: `, apart from a
failure (`Error: …`) and a failed call in `tool` (`error: …`). `trs80 mcp` keeps stdout for
the protocol alone. `TRS80_LOG=1` adds a debug line per request, on stderr too.

## What is in it

| subcommand | what it drives |
|---|---|
| `run` | boot headlessly, optionally type or load something, print the screen — `trs80-core` and `trs80-host` |
| `gui` | the desktop window — `trs80-gui` |
| `mcp` | Model Context Protocol on stdio, `--gui` to share the machine with a person — `trs80-mcp` |
| `tool` | one or more tool calls as JSON, in order, printed as an agent would see them; the exit status is non-zero if any failed — `trs80-agent` |
| `serve` | the tool dispatcher over HTTP, with a browser view — `trs80-http` |
| `asm` | assemble to a file or straight into a running machine — `trs80-asm`, with `trs80-tape` for tape output |
| `basic` | `tokenize`, `detokenize`, `run` — `trs80-basic` |
| `tape` | `convert`, `info`, `extract` — `trs80-tape` |
| `disk` | `info`, `convert`, `new` — `trs80-disk` |
| `presets` | the named machines and the six character generators |
| `doctor` | what this computer gives the emulator: the settings file found and where saving goes, the disk and media folders, the user's own folder, the downloader, the keyring, the sound output and the ROM; reads only, writes and sends nothing |
| `media` | `list`, `where` — the folder of tapes, disks and programs `--media-dir` names |
| `dos` | `list`, `where`, `add`, `fetch` — the catalogued operating systems `--dos` boots |

`--config <file>` reads settings from a named file, and `--no-config` reads none, not even
`./trs80.toml`; both go after the subcommand. `--no-config` is the first thing to try when a
machine is not the one you asked for.

The machine flags are shared by every subcommand that boots one: `--preset`, `--ram`,
`--ei`, `--lowercase`, `--speed`, `--rom`, `--rom-image`, `--charset`, `--charset-set`,
`--media-dir`,
`--charset-b`, `--charset-b-set`, `--chargen`, `--tape`, `--record`, `--dos`,
`--disk-dir`, `--disk0` through `--disk3`, `--save-disks`, `--doubler`, `--serial`, `--serial-log`, `--printer`, `--file-root` and
`--audio`. Tape
and program containers are
chosen by extension throughout — `.bin`, `.cmd`, `.cas`, `.wav`, `.cpt` — and `--load`
will assemble a `.asm` or `.z80`, tokenise a `.bas`, load a `.cmd` or put a tape in deck 0 as
appropriate. A disk
image is the exception: JV1, JV3 and DMK all travel as `.dsk`, so a disk being *read* is
identified by its contents and only a disk being *written* goes by its name.

The on/off flags — `--ei`, `--lowercase`, `--printer`, `--audio` and `--save-disks` — take
an optional value: bare they mean on, and `false` takes out what a preset or a settings file
put in (`--printer false` unplugs the printer and leaves its card fitted). A path given to
`--load` means what the shell meant by it, relative to the working directory and `..`
included, whatever `--file-root` says: that flag confines the agent, not you.

`--dos <name>` puts a catalogued operating system in drive 0 and fits the hardware it
expects, instead of you finding the file: see `trs80 dos list`. The images are not
shipped with this emulator; `trs80 dos fetch` downloads one and `trs80 dos add` takes one
you already have.

`--tape` plays a cassette and `--record` captures one: a deck carries no path to write
back to, and a real machine cannot read and record at once, so the two are separate
flags rather than one read-write one. A run that records nothing says so and still
succeeds.

What the machine writes to a disk stays in a write overlay and is **discarded when the
session ends**, which is what a checkpoint restore relies on and what keeps a mounted
image from being modified behind your back. `--save-disks` writes each dirty drive back
to the file it came from instead. Either way you are told which drives were written to,
so work is never dropped silently. Write-back re-encodes the whole image rather than
patching changed sectors, so a DMK can come back a different size than it went in.

`serve` runs until you stop it with Ctrl-C or SIGTERM, and its session then ends the same
way: disks written back or warned about, the recording and the serial log saved. A second
Ctrl-C leaves at once, without saving.

Disks go in before the machine executes anything. The ROM probes the floppy controller
about 151,000 T-states into the boot, which an unthrottled machine reaches in well under
a millisecond, so inserting them afterwards would be a race that is usually won — which
is worse than one that is always lost.

`--audio` is off by default. The machine's only sound is games toggling the cassette port,
which is not always something you want to hear, and a headless run should be silent. The
capture behind it runs regardless, so an agent can ask what was played either way.

## How it is checked

```sh
cargo test -p trs80-cli --release
```

The inline tests cover the argument handling with a right answer: that shell escapes in
`--type` become control characters, that asking for 32K or 48K implies an Expansion
Interface, and that asking for it *without* one is refused rather than quietly ignored.
One test cross-checks this crate's extension table against `trs80-host`'s, so `.wav` can
never come to mean two different things in one program.

The files in `tests/` drive the real binary, one subject each:

| file | what it holds the binary to |
|---|---|
| `blank_disk.rs` | what a freshly formatted disk can and cannot do |
| `diagnostics.rs` | `TRS80_LOG`: its debug lines go to stderr, and stdout does not change by a byte |
| `doctor.rs` | `trs80 doctor`'s report, which reads and writes nothing |
| `dos.rs` | naming an operating system with `--dos` instead of finding a file |
| `level_one.rs` | Level I's 250-baud tapes |
| `load_paths.rs` | `--load` and the path you typed, against `--file-root` |
| `media.rs` | the media library, from the command line and through the agent |
| `persistence.rs` | what survives the end of a session: disks, recordings, the serial log |
| `settings.rs` | `trs80.toml` end to end, in a real directory |
| `stdout.rs` | when stdout carries data, it carries nothing else |
| `waiting.rs` | `--until` and the ceilings that make a tape finish |

The claim that matters most is checked by CI rather than by a test: the headless job
builds `--no-default-features`, greps `ldd` for ALSA, X11, GL and Wayland, and fails if it
finds any — then runs `trs80 run --type 'PRINT 2+2\n'` and checks the machine answered.

## Features

`gui`, `audio` and `accessibility` (the window's screen-reader support), all on by default. They exist for one reason: `--no-default-features`
must produce a binary with no native dependencies at all. `cpal` links ALSA through
pkg-config on Linux and `eframe` wants X11/Wayland/GL, so a server or a container running
the agent over MCP could not otherwise be built without installing a desktop's worth of
headers. Without them, `trs80 gui` and `trs80 mcp --gui` refuse with an explanation and
`--audio` says it is continuing silently; everything else works unchanged.

## Where it sits

The leaf. Nothing depends on it. It depends on `trs80-core`, `trs80-host`, `trs80-agent`,
`trs80-mcp`, `trs80-http`, all four codecs, and optionally `trs80-gui` and `trs80-audio`,
plus `clap`, `anyhow`, `ctrlc` (to end `serve` on a signal) and `flate2` (for `trs80 dos fetch`).

Part of [TRS-80 Model I](../../README.md).
