# trs80-agent

A token-efficient control surface over a TRS-80 Model I, for LLM agents.

Everything above this crate — the MCP server, the HTTP server and the `trs80` command —
is a transport. This is where the tools are defined and dispatched, and where the scarce
resource is tokens rather than cycles: run until something happens instead of polling,
read a region and then only what changed in it, and send a PNG when real pixels are
wanted. The root README's [For an agent](../../README.md#for-an-agent) section has the
numbers those rest on; `src/encode.rs` has the measured token densities behind them,
including the two candidate optimisations that turned out to cost *more* than they saved.

## Using it

`Agent::new(session, &roms)` and then `dispatch_json` — the same call the three
front-ends make. The quickest way to see what an agent sees is the CLI:

```sh
trs80 tool '{"tool":"trs80_key","text":"PRINT 2+2\n"}' '{"tool":"trs80_screen","region":"cursor"}'
```

```text
ok t=12267ms v=1091 cur=1,6 idle
 4
READY
>_
ok t=12301ms v=1091 cur=1,6 idle region=0,4,20,5
 4
READY
>_
```

Every response opens with that one line — emulated milliseconds, screen version, cursor,
and state. It costs about fourteen tokens and removes the need for a follow-up query
after almost every call, which is the single cheapest saving in the design.

## What is in it

Seven tools, because their schemas are re-sent on every request: seven terse ones cost
under 1,700 tokens per request, which `trs80-mcp`'s budget test holds, where twenty verbose
ones would cost several times that. Each is
polymorphic over an operation field rather than split into siblings.

| | |
|---|---|
| `trs80_run` | advance the machine, reset it, call a routine or start a program — ideally with `until_text` rather than a fixed number of milliseconds |
| `trs80_key` | type text or press named keys; the timing satisfies the ROM's debounce automatically |
| `trs80_screen` | text, block graphics, pixels or raw, whole screen or a region, in full or as a delta |
| `trs80_mem` | read memory or write it, as hex, run-length encoded, or disassembled |
| `trs80_state` | registers, BASIC pointers, screen, keyboard, config, cassette, disks, audio, events |
| `trs80_debug` | breakpoints, stepping with disassembly, watchpoints, tracing |
| `trs80_file` | checkpoints and snapshots, BASIC and assembler programs, cassettes, floppy images |

| | |
|---|---|
| `Agent` | holds the `Session` and dispatches; `dispatch` for typed requests, `dispatch_json` for the wire |
| `Request` / `Response` / `Body` | the tool enum, and a reply that is a header plus text, an image, or nothing |
| `GUIDE` | `src/guide.md`, compiled in — the character set, memory map, block-graphics layout, keyboard and the code-checking recipe, served as a resource that is fetched once rather than described in every schema |
| `INSTRUCTIONS` | `src/instructions.md`, compiled in — the couple of dozen lines the MCP server returns from `initialize`, which a client shows the model at session start; it carries the rules of engagement and the boot and injection calls, and points at `GUIDE` for the rest |
| `encode` | screen text and deltas, PNG, braille, hex dumps, RLE and disassembly — chosen for how they tokenise, not how they compress |
| `inspect` | what a register, an address or a label in a line of source holds, worded once for the tip every editor shows over the word |
| `symbols` | 77 ROM entry points and system variables, each checked against the images in `roms/`, plus an overlay so a caller's own labels win |
| `maximal_requests` | every field of every request, which is how `trs80-mcp` proves its schemas and the dispatcher have not drifted apart |
| `RunReq`, `KeyReq`, `ScreenReq`, `MemReq`, `StateReq`, `DebugReq`, `FileReq` | each tool's request, as the wire carries it |
| `ToolError` | why a call was refused |
| `asm` | assembling for an editor: a build that never fails, its report, and the line map and breakpoints |
| `browse` | the memory browser every front end draws: paging, the character column, readings of the cursor's bytes, and search |
| `root` / `Root` | the one directory a file request may reach, and why a path is refused |
| `snapshot_from`, `file_at`, `folder_and_name` | a saved state read version first; a file request for a path anywhere, with an agent rooted at its folder; and a path split into that folder and the name inside it |

The types these name are public too; `cargo doc -p trs80-agent --open` lists every one.

Later subsystems arrived as new *kinds* on `trs80_file` and new selectors on
`trs80_state` rather than as new tools, so the schema budget has not moved. Two are worth
calling out: `trs80_file load kind:bas` tokenises a program and writes it into memory
instead of typing it, which removes about 65 ms of emulated debounce per character; and
`trs80_state what:["audio"]` answers what the machine *sounded* like in about thirty
tokens of segmented tones, because an agent cannot listen to a waveform.

The eleven selectors are `all`, `cpu`, `basic`, `screen`, `kbd`, `config`, `audio`,
`tape`, `disk`, `serial` and `events`. The last two are the ones with no other way in:
bytes the machine sends over `--serial tcp:…` have left the emulator, so `serial`
reports the host's transcript of them (the last 256 bytes each way, quoted), and `events` *drains* what the machine has
reported since the previous call — printer output above all — which makes it a report
on the interval rather than on the whole run.

## How it is checked

```sh
cargo test -p trs80-agent --release
```

The unit tests hold the dispatcher to its contract: an unrecognised reset is refused
rather than guessed at, a misspelled field is an error rather than a silent default, and
a malformed request never panics. `tests/tooling.rs` drives the tape, assembler, BASIC
and audio surfaces end to end.

Six game suites used to live here as well, driving whole arcade games through this
dispatcher frame by frame. They went with the games, to
[TRS-80-Model-I-Games](https://github.com/RetroStack/TRS-80-Model-I-Games); what they asserted were
game rules, not properties of this crate. `tests/tooling.rs` is what remains of that
evidence, and it exercises the same path an agent takes.

## Where it sits

Depends on `trs80-core`, `trs80-host` and all four codecs (`trs80-tape`, `trs80-disk`,
`trs80-basic`, `trs80-asm`), plus `serde`, `serde_json`, `png`, `postcard` and
`thiserror`. Used by `trs80-mcp`, `trs80-http`, `trs80-gui` (the debugger panel), `trs80-chat`,
`trs80-mobile` (and through it both phones) and `trs80-cli`.

Part of [TRS-80 Model I](../../README.md).
