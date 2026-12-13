# TRS-80 Model I

A simple TRS-80 Model I emulator in Rust whose key feature is that an LLM can drive it.
Over the Model Context Protocol, Claude assembles Z80 or tokenises BASIC, injects the
result straight into memory, runs it on the real Level II ROM, and confirms what it did —
the registers, the screen, memory, even what the cassette port sounded like. It is also a
plain emulator: the real ROMs and character generator behind a desktop window, with a
person and an agent able to share one machine.

```
$ cargo run --release -p trs80-cli -- run --type '10 FOR I=1 TO 5\n' \
      --type '20 PRINT I;"SQUARED IS";I*I\n' --type '30 NEXT\n' --type 'RUN\n'
+----------------------------------------------------------------+
|MEM SIZE?                                                       |
|R/S L2 BASIC                                                    |
|READY                                                           |
|>10 FOR I=1 TO 5                                                |
|>20 PRINT I;"SQUARED IS";I*I                                    |
|>30 NEXT                                                        |
|>RUN                                                            |
| 1 SQUARED IS 1                                                 |
| 2 SQUARED IS 4                                                 |
| 3 SQUARED IS 9                                                 |
| 4 SQUARED IS 16                                                |
| 5 SQUARED IS 25                                                |
|READY                                                           |
|>_                                                              |
+----------------------------------------------------------------+
```

## Getting it

**A binary, no Rust needed** — `scripts/install-binary.sh` on macOS and Linux,
`scripts/install-binary.ps1` on Windows. Both fetch the right release asset into `bin/`,
and check it against the release's `SHA256SUMS` before unpacking it. A release that
publishes none (v0.1.0 is one) is refused unless `TRS80_ALLOW_UNVERIFIED=1` says otherwise;
[bin/README.md](bin/README.md) lists the other variables they read. To report a security
problem, see [SECURITY.md](SECURITY.md); to change something,
[CONTRIBUTING.md](CONTRIBUTING.md); for what each release changed, [CHANGELOG.md](CHANGELOG.md).
The checksums sit in the
release beside the archives, so they catch a damaged or mismatched download, not a release
whose archive and checksum were both replaced. From 0.2.0 each archive also carries a build
attestation, which they cannot fake:
`gh attestation verify <archive> --repo RetroStack/TRS-80-Model-I-Emulator`.

**With Claude** — [RetroStack/TRS-80-Model-I-Claude](https://github.com/RetroStack/TRS-80-Model-I-Claude)
wraps this emulator so Claude can drive a Model I, and installs the right binary for your
platform for you. That is the turnkey way in; the rest of this README is the emulator
itself.

**From source:**

```sh
cargo build --release                      # everything
cargo build --release --no-default-features # headless: no sound card, display or dev headers
```

On Linux a full build needs ALSA and X11/Wayland development packages
(`libasound2-dev libxkbcommon-dev libwayland-dev libx11-dev libxcursor-dev libxrandr-dev
libxi-dev libgl1-mesa-dev`). The headless build needs none of them, links nothing
outside libc, and still runs the entire agent surface — which is what a server or a
container wants. macOS and Windows need no system packages either way.

## Requirements

| Platform | What the release binaries need |
|---|---|
| macOS | 11 or later, Apple silicon or Intel. The binaries are not notarised: one downloaded with a browser is blocked until `xattr -d com.apple.quarantine trs80`; `scripts/install-binary.sh` fetches with curl, which does not mark it. |
| Linux | x86_64 or arm64 with glibc 2.35 or later (Ubuntu 22.04, Debian 12 and their contemporaries). The window needs a display, ALSA and OpenGL; `TRS80_HEADLESS=1` fetches the build that needs none. |
| Windows | 10 or later, x86_64; Windows on ARM runs it under emulation. SmartScreen may ask: More info, Run anyway. |
| Android | 8.0 (API 26) or later. |
| iOS and iPadOS | 17.0 or later. |

Building from source needs Rust 1.85 or later; see [How it is put together](#how-it-is-put-together).

## Running it

```sh
./target/release/trs80                        # the desktop window, no arguments needed
./target/release/trs80 gui --preset ei-48k    # the same, with a machine chosen
./target/release/trs80 run --type 'PRINT 2+2\n'
./target/release/trs80 serve                  # live screen you can type into, http://127.0.0.1:8080
./target/release/trs80 mcp --gui              # an agent and a person, one machine
./target/release/trs80 presets

./target/release/trs80 gui --media-dir ~/games      # a folder to pick games from
./target/release/trs80 gui --tape game.cas --audio   # a tape in deck 0, sound on
./target/release/trs80 run --preset ei-48k --disk0 trsdos23.dsk    # boots to DOS READY
./target/release/trs80 gui --doubler percom --disk0 trsdos27.dsk   # double density
./target/release/trs80 run --rom-image roms/system/level1.bin --ram 4k  # Level I, from a checkout
./target/release/trs80 dos fetch ldos && ./target/release/trs80 run --dos ldos

./target/release/trs80 run --tape game.cas \
  --type 'SYSTEM\nGAME\n' --type '/\n' --timeout-ms 60000 --ms 2000   # load a tape and start it
```

Every flag is described by its subcommand's `--help` (`trs80 run --help`, `trs80 gui --help`
and so on) and summarised, subcommand by subcommand, in
[crates/trs80-cli/README.md](crates/trs80-cli/README.md).

**Waiting for something.** `run` types and then prints the screen, which is no use when the
machine still has work to do: a `SYSTEM` tape is about forty seconds of emulated time, and a
`--type` that fires the next keystroke into a machine still reading tape loses it. So split the
typing — one `--type` per thing you want waited out — and say what to wait for:

| | |
|---|---|
| `--until idle` | the machine is back at its input loop. What a tape wants |
| `--until-text READY` | that text is on the screen. Case-sensitive; a stock machine is uppercase |
| `--until-pc 0x7000` | execution reached that address |
| `--timeout-ms MS` | the ceiling, default 60000 |

The budget is *emulated* time, not wall clock — `run` is unthrottled, so a minute of tape goes
by in a fraction of a second, and `--speed` does nothing here. It caps the settle after each
`--type` as well, which is what lets a tape longer than ten seconds finish at all. A wait that
expires prints the screen and **fails the command**, so `trs80 run --until … && …` does not
carry on with a half-loaded machine.

Operating systems, by name rather than by path:

```sh
trs80 dos list                        # what exists, which are here, where the rest are
trs80 dos fetch ldos                  # download one into the disks directory
trs80 dos add trsdos23 mydisk.dsk     # or take one you already have
trs80 run --dos ldos                  # boots to LDOS READY
```

The images are **not** shipped with this emulator — they are other people's operating
systems. What is shipped is knowing which exist, what hardware each needs, and where each
is archived, so `--dos` either works or says exactly what to do next. `--dos` fits the
machine the system expects: the doubler it needs, and the lowercase modification for one
that assumes it, which is why LDOS's banner reads `Copyright 1991 MISOSYS` this way and
`C/092)'(4 1991 MISOSYS` on a stock machine.

Images are looked for in `--disk-dir` (without it, the folder a settings file saved), then
`$TRS80_DISK_DIR`, then `./disks`; `trs80 dos where` prints that path and what it found in each.

**Settings that stick.** Switch on "Save These Settings" under "When the Window Closes" on the
Settings window's General tab, or press "Save Settings Now" further down, and the emulator writes
`trs80.toml` in the directory it was started from — the machine, the folders below, the
picture, the sound, what was loaded and what the RS-232 card was plugged into. A bare
`trs80` there then comes up the way you left it. A `tcp:` endpoint on another computer is
kept but not dialled from the file, which could be one nobody vetted; it says so, and
`--serial` or the Settings window plugs it in.

A command-line flag always beats the file, so `trs80 gui --preset base-16k` is a 16K machine
whatever the file says. `--config FILE` names another file and `--no-config` ignores the
lot. Machine flags, `--config` and `--no-config` go after a subcommand (`gui`, `run`, `mcp`,
`serve` or `tool`); a bare `trs80` takes none. The `[machine]` table is the emulator's own machine description written out
verbatim, so it is written with the code's names — `ram = "K48"` — but reads the flags'
spellings too: `ram = "48K"`, `doubler = "radioshack"`, `chargen = "switchable"`. It is
rewritten whole on each save, so comments added by hand do not survive. Something the
file names that is no longer any good, such as a ROM that was moved or a misspelled speed,
is reported and passed over, so the emulator still starts; a moved file's path is kept for
when it comes back. In a file named with `--config`, a bad value is an error instead.

Only a bare `trs80`, `trs80 gui` and `trs80 run` look for that file on their own. `mcp`,
`serve` and `tool` do not, because they are pointed at a directory by a model or a
script rather than by the person sitting there, and a settings file in a repository
someone cloned would otherwise get to choose what that session can reach. They take
`--config` instead. No settings file can name `--file-root` or widen what an agent
reads: the key does not exist.

**A folder of your own** is a separate thing: `--media-dir`, then `$TRS80_MEDIA_DIR`, then
`./media`, crawled a few levels deep for anything the machine reads — tapes, disks, `.cmd`
programs and `.asm` source. `trs80 media list` shows what it found and `trs80 media where`
shows where it looked. Both, and `trs80 dos`, also search the folder a settings file saves,
as the window does: `./trs80.toml`, or the file `--config` names; `--no-config` leaves it out. Point `--media-dir` at a folder of games and the
window's **Media** pane (the toolbar's Media, **⌘1** or **F8**) lists them, the browser view gets the same list,
and an agent reaches them with `trs80_file kind:"media"`. A row loads with one click: a
tape replaces whatever is in the deck, and a disk is written back to the file it came from
before it comes out. A tape the machine is in the middle of reading is the one swap that
is refused — rewinding the tape under the ROM's read loop wedges it. A `.bin` is listed and refused: it carries no
load address, so nothing can load it.

**The RetroStore** is the Media pane's second tab. It lists the Model I titles in the
[RetroStore](https://retrostore.org) catalogue, each with its picture, author and year, and
nothing is fetched until the tab is first opened. A title with a `/CMD` program is loaded and
started; one that comes only as a disk has it put in drive 0 and booted. Either way the file is
saved into the media folder first, beside whatever is there and never over it, so it is on the
Folder tab afterwards like anything else. A title this machine cannot run has its button
greyed, and hovering it says why: a program at 5200 on a 4K machine needs 16K. The same hover
holds a button that switches the machine to one that can. The switch is made as the edits Settings
would make, so a restart that would lose an unsaved disk or a recording asks first.

`dos fetch` and the RetroStore tab both use whatever downloader the machine already has —
curl, wget, or PowerShell — so no build of this emulator links a TLS stack. Without one, `dos
fetch` prints the URL, the expected size and digest, and the `dos add` command to finish by
hand, and the tab says so.

**Writing code in the window.** The toolbar's **Code** button, or **F12**, opens the assembler
in a window of its own beside the machine, so a program and the machine it runs on are both in
view:
- **New**, **Open…**, **Save** and **Save as…** work on `.asm` source.
- **Compile** assembles it and says where it would land, without touching the machine.
- **Load** puts it in the machine and stops at its entry point, where stepping through it
  starts. **Compile & run** puts it there and jumps to it.
- **Breakpoints are lines of the source,** set by clicking beside a line number. The strip
  above the source has Resume, Pause, Step, Over and At PC, which scrolls to the line the
  processor is on. Edit the source after compiling and the marks say the line numbers no longer
  match, until the next build.
- **The panel below the source:**
  - Registers, which is what to read after every step;
  - Errors, which says how many and flags new ones;
  - Report, where the last build would land and on what machine;
  - Memory and Watch;
  - Chat.

The **Debugger** pane (**⌘4** or **F9**) works on the machine rather than the source:
disassembly, registers and memory, with breakpoints by address.

**A chat in the assembler.** The assembler window's last tab, Chat, is a conversation with a
language model that works the machine you are looking at. It reads the screen and memory, runs
and steps the program, and edits the source in the editor through the same tools `trs80 mcp`
offers an agent, plus one for the source. Its edits land straight in the editor, where **Undo AI
edit** puts back the source from before them, until you type in it yourself. Enter sends,
Shift+Enter starts a new line, and Stop ends an answer.

| Provider | Key | Where it goes |
|---|---|---|
| Claude (Anthropic) | yes | `api.anthropic.com` |
| OpenAI | yes | `api.openai.com` |
| Gemini (Google) | yes | `generativelanguage.googleapis.com`, its OpenAI-compatible API |
| Meta (Muse) | yes | `api.meta.ai` |
| OpenRouter | yes | `openrouter.ai`, and on to the model's own provider |
| Ollama | none | the address you give it, `http://localhost:11434` unless you say otherwise |

The gear beside the panel's fold opens the settings: the provider, its key, and a model from
those it offers that can call tools.
- **Save checks a key before keeping it.** A key that is refused is kept nowhere.
- **Where the key is kept:** in the system's own store, under `org.retrostack.trs80.chat`: the
  macOS keychain, the Windows Credential Locker, or the Secret Service through `secret-tool` on
  Linux. Without one, a key lasts until the window closes. The store keeps a key from other
  people's accounts and out of backups, not from programs you run yourself: on macOS the key is
  saved through the `security` tool, so any program running as you can ask that tool for it
  without a prompt, and the other two stores answer such a program the same way.
- **Where the key never goes:** into `trs80.toml`, whose `[chat]` table holds only the provider,
  the model and Ollama's address, or onto a command line. Requests go out through curl, with
  their headers on its standard input, so the chat needs curl; macOS and Windows 10 and later
  ship it.
- **What is sent, and where:** the settings say it beside the key. Your prompts, your source and
  what the tools read from the machine go to the provider you chose, and nothing goes anywhere
  until you ask.

The model's files are confined:
- What it saves lands in a `chat` folder in the media folder (with no media folder, in your own
  folder, where the skills are), so it cannot write over a disk or a
  source of yours.
- It is not shown the media library, for the reason an agent is not shown `./media` (see
  [What an agent can reach](#what-an-agent-can-reach)).

**Your own models, through [Ollama](https://ollama.com).** Pull one that can call tools, such as
`ollama pull qwen3`, and choose Ollama in the settings.
- The chat asks Ollama for a 16,384-token context itself, so Ollama's default of 4,096 does not
  cut off its instructions.
- A reply may take up to ten minutes. A model that runs on the CPU alone can need all of that,
  and more for a large model.
- To use Ollama on another computer, start it there with `OLLAMA_HOST=0.0.0.0` and enter that
  computer's address. Only Ollama is ever sent over plain `http://`, and it is never sent a key.

**The RetroStack skills.** The chat can use the skills of the
[RetroStack plugin](https://github.com/RetroStack/TRS-80-Model-I-Claude), downloaded from GitHub
only when you say so:
- In the chat's settings, **Check for updates** asks GitHub for the latest commit of the plugin's
  `main`, and nothing more. **Download** fetches every skill and reference of that commit, and keeps
  them in your own folder: `~/Library/Application Support/trs80/skills.json` on macOS,
  `%APPDATA%\trs80\skills.json` on Windows, `$XDG_DATA_HOME/trs80/skills.json` on Linux
  (`~/.local/share/trs80/skills.json` when that is not set). Never in
  the folder you started in, so a folder of games cannot bring skills of its own. Nothing goes to GitHub until you press one.
- Until you download them, the chat works without them. Once downloaded, they are used at every
  start; a newer version is offered, with its commit, only when you check.
- The model is given each skill's name and description, and reads a skill's text, or one of its
  references, from the kept copy only when it needs it. That is how Claude Code loads them, and
  every provider gets them the same way.
- With no settings file (`--no-config`), and in the window beside `trs80 mcp --gui`, which keeps
  no settings, the skills last the session, and nothing is kept or read.
- Nothing of the plugin ships with the emulator.

Disks:

```sh
trs80 disk info trsdos23.dsk          # container, geometry, sectors, bad CRCs
trs80 disk info trsdos23.dsk --sectors
trs80 disk convert old.jv1 new.dmk    # or it says what the target cannot hold
trs80 disk new blank.dmk --density double
trs80 disk new odd.dmk --tracks 40 --sides 2 --sectors 18 --interleave 3
```

`disk new` takes every axis of a layout — `--tracks`, `--sides`, `--sectors`,
`--first-sector`, `--interleave`, `--density` — each defaulting to what TRSDOS writes at
that density, and refuses a geometry that will not fit a revolution rather than writing
sectors on top of one another. Two sides makes a valid container that no stock Model I
DOS can read, which is useful for exercising JV3 and DMK and not for making a disk to
use.

A disk goes in with `--disk0` through `--disk3` and its container is worked out from
its contents, not its name — JV1, JV3 and DMK all travel as `.dsk`. What the machine
writes is kept as an overlay, so a checkpoint restore really does undo it. It reaches the
file when the disk is ejected in the window or written back with the toolbar's Write, and
the write-back re-encodes the image in the container it came in. When a session ends, writes
that never reached the file are discarded, with a warning naming the drives, unless
`--save-disks` was given or the General tab's "Write Disks with Unsaved Changes Back to Their
Files" switch is on; `--save-disks false` overrides a saved setting. `--doubler percom|radioshack` fits a
double-density adapter; without one the FD1771 cannot see an MFM track at all, which is
what the hardware does.

A disk machine with nothing in drive 0 hangs at power-on, polling the data register for
ever. That is what the real one does; hold BREAK to skip the boot and reach BASIC.

Writing code for the machine:

```sh
trs80 asm demo.asm --run              # assemble into memory, call it, show the registers
trs80 asm demo.asm -o demo.cas        # or a file: .bin .cmd .cas .wav .cpt
trs80 basic run prog.bas              # tokenise into memory and RUN
trs80 basic detokenize game.cas       # a tape back to source
trs80 tape convert game.wav game.cas
trs80 tape info game.cas              # what is on it, and whether the signal is sound
trs80 run --load prog.asm --call 0x7D00
```

Sound is off unless `--audio` turns it on; [the CLI's README](crates/trs80-cli/README.md) says
why.

**The window.** Every command is in a menu, with its key: macOS's own menu bar, or a menu bar
inside the window on Windows and Linux.
- **The menus:** File, Edit, Machine, Debug, Build, View, Window and Help. On macOS, About and
  Settings… sit in the application's menu. Help has the Keyboard Reference, Copy Diagnostics,
  Report a Problem and the Licences.
- **The toolbar:** the machine's own switches (power, RESET, pause), the speed slider, what goes
  in and comes out (media, state slots, disk write-back, screenshot), full screen, and, held at
  the right-hand edge, the Assembler, the debugger and Settings. Everything on it has a tooltip.
- **The sidebar** beside the screen has four panes, switched by their icons:
  - **Media:** the media folder and the RetroStore;
  - **Storage:** the drives and decks, recording, the printer and the RS-232 card, with Write
    Back and Speaker at the top;
  - **Program:** loading a program, Run from, and the state slot;
  - **Debugger.**

  It widens the window rather than shrinking the screen.
- **Settings** is a window of its own, with a page list down its left: General, Display, Input,
  Chat, Machine (in three parts: Model, Expansion and Drives), Video, and a Search across them
  all.
  - Each row has an ⓘ that says what it does.
  - Each page says where its settings act: at once, or at Apply and Restart.
  - A change waiting for Apply is marked on its row, and on its part.
- **The bottom bar** is a readout: the measured clock, emulated time, `PC`, the memory fitted,
  and a lamp per peripheral that opens where it is set.

[`trs80-gui`'s README](crates/trs80-gui/README.md) has the table of where each control of the
window before this layout went.

**By key,** ⌘ on macOS and Ctrl on Windows and Linux:
- **F1–F4** set the speed and **F5** is the RESET button;
- **F6**/**F7** save and restore the state slot named on the Program pane;
- **⌘1**–**⌘4** show the panes (**F8** shows Media and **F9** the Debugger, as they did), and
  **Ctrl-⌘S** (**Ctrl-Shift-I** off macOS) shows or hides the sidebar;
- **⌘,** or **F10** opens Settings, **⌘P** pauses and **⌘E** saves a screenshot;
- **F12** opens the assembler and **Shift-F12** its Chat tab;
- **⌘/** opens the Keyboard Reference, which lists every key;
- **Esc** is BREAK, **Home** is CLEAR, **Backspace** is the left arrow;
- **⌘V** types what you copied into the machine at the ROM's pace, leaving out and counting
  anything a Model I has no key for.

For Claude Code, `.mcp.json` in this directory starts `scripts/trs80`, which runs the source
build in `target/release` or, failing that, the one `scripts/install-binary.sh` put in `bin/`,
so Claude can drive the machine directly after either. The
server's `initialize` reply carries `instructions` — the rules of engagement, the boot
recipe and the two injection calls — so Claude starts every session knowing how to work
the machine, and fetches the `trs80://guide` resource when it needs the character set, the
memory map, or the full recipe for checking code it wrote. For a packaged, cross-platform
setup rather than a source checkout, use
[RetroStack/TRS-80-Model-I-Claude](https://github.com/RetroStack/TRS-80-Model-I-Claude).

**When something goes wrong:**

| What happens | Why | What to do |
|---|---|---|
| "could not open a window" | No display: over SSH, or in a container | `trs80 mcp` for an agent, `trs80 serve` for a browser view, `trs80 run` for one-shot output; or the headless build |
| A bare `trs80` opens a window when an MCP client starts it | Only `trs80 mcp` speaks MCP | Put `mcp` in the client's arguments |
| The machine is not the one you asked for | A `trs80.toml` here, or a saved setting, is being used | Start with `--no-config` to rule the settings file out; `trs80 doctor` names the file |
| The browser view answers 403 from another computer | Off the computer it runs on, every request needs the token in the URL `serve` printed | Open that URL, token and all |
| The chat cannot keep a key on Linux | No keyring: keys are kept through `secret-tool` (libsecret) | Install GNOME Keyring or KWallet with `secret-tool`; until then a key lasts until the window closes |
| No sound on an iPhone or iPad | The silent switch mutes it | Turn the switch off |

Then, `trs80 doctor` says what this computer gives the emulator:
the settings file it found (or why it could not read it), the folders it looks in, the
downloader, the keyring, the sound output and the ROM. It reads only, and writes and sends
nothing. Then set `TRS80_LOG=1` and run it again. Every MCP request, every
request to the browser view, every download or web API call and every serial connection is
then named on stderr, with its status and how long it took. Never on stdout, so `trs80 mcp`
and `trs80 tool` work exactly as before, and never with a header, a body, a key or a query
string, so the log can be pasted into a bug report. Put `trs80 --version` beside it: that
names the commit the binary was built from (a release build says; a source build says
`unknown`), the features it has and the platform. If it panics, it says the same on stderr,
with where to report it, and keeps the whole report as `crash-<time>.txt` in the same folder
as the skills; nothing is sent anywhere. A panic on the machine thread is also named in the
"emulator thread has stopped" message the next request gets.

## Phones and tablets

The same emulator runs as an Android app and an iOS app, with the drawn keyboard, a game pad,
the media library and the RetroStore, the assembler and its chat, and the debugger. Both are laid
out as the desktop window is: Settings in pages, an inspector of Media, Storage and Debugger
panes, and every command in More, with the desktop's keys on a hardware keyboard. On a phone on
its side they keep the screen as large as they can:
- one button in the screen's top-left corner puts the toolbar and the status bar away together
  (full view), and the system's own bars with them;
- the drawn keyboard covers the bottom of the screen rather than taking a share of it, with the
  cursor's row lifted above it; its case runs edge to edge, its keys clear of a camera cutout or
  the Dynamic Island;
- the inspector sits beside the screen;
- the editor's controls are one row of icons.

Any control of the game pad, or of a game controller, can be given any key, in named profiles. Both are
built from this repository: see [android/README.md](android/README.md) and
[ios/README.md](ios/README.md) for what each does, how to build it and how it is tested.

**What each one remembers.** The desktop window writes its choices into `trs80.toml` when the
window closes, if "Save These Settings" is on under General's "When the Window Closes", or
when "Save Settings Now" is pressed. The phones keep theirs in the app's own preferences the moment
they change.

| | Desktop window | Android and iOS |
|---|---|---|
| The machine | yes | yes |
| Scanline gaps and green phosphor | yes | yes |
| Sound on or off | yes | yes |
| The speed | yes | no: each launch starts at 1x |
| The disks and tapes in the drives | yes, while the files are still there | no: the drives start empty; the library keeps the files |
| ROM and character-generator files, folders | yes | none to name: the ROM is built in |
| What the RS-232 card is plugged into | yes | nothing to plug it into |
| The game pad's profiles, each with its keys, its buttons' labels and a game controller's keys | no game pad | yes |
| Whether the drawn keyboard is out, and how see-through it is | no drawn keyboard | yes |
| Whether full view is on: the toolbar and the status bar put away | no full view | yes |
| The chat's provider, model and address | yes, as Save is pressed, when a settings file is kept | yes, as Save is pressed |
| The chat's key | the system keyring | the Android Keystore or the iOS Keychain |

A first launch has the scanline gaps on and the phosphor white everywhere.

## For an agent

```json
{ "mcpServers": { "trs80": { "command": "trs80", "args": ["mcp"] } } }
```

`mcp` is not optional. A bare `trs80` opens the desktop window and never speaks the
protocol, so a configuration that leaves it out will look like a server that hangs.

Seven tools, because their schemas are re-sent on every request and the detail belongs
in a resource that is fetched once. Every response opens with one line —
`ok t=5610ms v=94 cur=14,1 idle` — which is usually all the state a caller needs.

The three decisions that matter for token cost, in order:

1. **Run until something happens instead of polling.** Watching a program with fifty
   full-screen reads costs thousands of tokens; one `trs80_run` with `until_text` costs
   about thirty-five.
2. **Read a region, and read only what changed.** A trimmed screen is about seventy-five
   tokens, a three-row delta twenty-three, an unchanged screen exactly one.
3. **Send a PNG when real pixels are wanted.** An image is priced by its dimensions, so
   the entire 384×192 screen costs less than two text reads, against roughly three
   thousand tokens for ASCII art and twenty-seven thousand for full-resolution braille.

Two candidate optimisations turned out to *cost* tokens and are deliberately absent:
run-length encoding blank screen space (the tokeniser already merges space runs an
order of magnitude better) and row-number prefixes on non-delta reads.

The tape, assembler, BASIC and audio surfaces all arrived as new *kinds* on
`trs80_file` and new selectors on `trs80_state` rather than as new tools, inside a small schema
budget a test enforces. Three are worth calling out:

- `trs80_file load kind:bas` **tokenises and writes the program into memory** instead
  of typing it, which removes about 65 ms of emulated debounce per character. It types
  `NEW` first rather than replicating what `CLEAR` does, because that routine touches
  ten locations and two of them are easy to get wrong in ways that surface hours later
  as a corrupted string heap.
- `trs80_state what:["audio"]` answers *what the machine sounded like* — a few lines of
  segmented tones with their pitch and duration, about thirty tokens, against tens of
  thousands for the samples. An agent cannot listen to a waveform. This works whether
  or not a speaker is attached, because capture always runs and only playback is
  optional (`--audio`, or the checkbox in the window).
- `trs80_run call:` runs a routine to its `RET`, reports the registers and the cycle
  count, warns if the stack came back unbalanced, and puts every register back so the
  same call can be made again after an edit. `trs80_run start:` is the other half: it
  sets the program counter and leaves the program running, for a game loop or anything
  else that never returns.

### What an agent can reach

- **Files: one directory.** `trs80_file` reads and writes only under its file root: the working
  directory, or `--file-root`. Absolute paths, `..` and links pointing out are refused, a save
  never names a hidden file, and no settings file can name the root or widen it.
- **The media library: only one you named.** An agent lists and loads from the folder
  `--media-dir` or `$TRS80_MEDIA_DIR` names, never a `./media` found where it was started:
  that could be a folder someone else made, and what is in it is not yours to hand over. The
  window shows `./media`, because there a person picks.
- **Over HTTP:** `trs80 serve` binds `127.0.0.1:8080`, where nothing but an upload asks for a
  token. `--bind` to any other address and every route needs the token in the URL the banner
  prints. Uploads are off unless `--allow-upload` or `--upload-dir` is given: `--upload-dir`
  alone takes them from this machine only, `--allow-upload` from the page wherever it is
  opened. Each file is at most 8 MiB, and a run takes 64 MiB in all.
  [crates/trs80-http/README.md](crates/trs80-http/README.md) has the rest.

## What is emulated

- **Z80A at 1.774 MHz**, every documented and undocumented opcode, the `X`/`Y` flags,
  `MEMPTR`, the `Q` register behaviour of `SCF`/`CCF`, and exact T-state counts.
- **The memory map** including the `3000` hole, the four-byte aliasing of the
  Expansion Interface latches, and the floating bus that reads `FF` — which is what
  makes the ROM's own "is there a floppy controller?" probe come out right.
- **Video**, including the seven-bit video RAM whose `D6` is regenerated by a NOR gate
  from `D5` and `D7`. Text, the hardware 2×3 block graphics, and 32-column mode all go
  through the same 6×12 cell renderer, so the window, the agent and the tests cannot
  disagree about what is on screen. Port `FF` bit 6 reads the display width back, as the
  board really does — `INP(255)` is 127 in 64-column mode and 63 in 32.
- **Two character generators**, as the Japanese Model I has: a 74LS74 clocked by every
  `OUT` to port `FF` selects between them on bit 7, with the board's own jumper able to
  pin either one instead. `--charset-b` fits the second image.
- **Eight system ROMs and six character generators.** Level II v1.3 and all six
  generators are built in; the other seven ROMs (Level I, Level II v1.0 to v1.2, the patched
  v1.3 and the community test ROM) are in a checkout's `roms/system/`. The generators are the
  five Model I character sets and the Japanese Kana one. `--rom-image` loads any ROM from a
  file; `--charset-set` picks a generator by number, and `trs80 presets` lists those.
- **The keyboard matrix**, wire-OR'd across input sources so an agent and a person can
  type at once, with typing timings derived from the ROM's own debounce loops. Reachable
  from the desktop window, from `--type`, from the agent's `trs80_key`, and from the
  browser view `trs80 serve` puts up — click the screen there and type, paste included.
- **The Expansion Interface**, read from the Rev D schematics sheet by sheet: RAM
  expansion to 32K or 48K, the 40 Hz real-time clock on the `INT` line — acknowledged by
  *reading* `37E0`, not writing it — the printer port, the drive-select latch, and the
  2.97 s motor one-shot that clears it. A bare keyboard unit correctly has **no
  interrupt source at all**.
- **The floppy subsystem**: an FD1771 at `37EC` with all four command types, four
  drives, real rotation, and the Percom and Radio Shack doublers with an FD1791 beside
  it. Disks are held at track level — gaps, address marks and CRCs — in JV1, JV3 or DMK,
  sniffed by content because all three travel as `.dsk`. Writes are a copy-on-write
  overlay, so a checkpoint really does undo them, and reach the file on eject or a
  write-back; at the end of a session they are kept only with `--save-disks` or the
  General tab's write-back tick, and are otherwise discarded with a warning.
  TRSDOS 2.3 boots to `DOS READY`; TRSDOS 2.7DD boots on either doubler, from a disk
  of your own: `--dos` and `dos fetch` know only the single-density systems.
- **The RS-232-C card**: an HD6402 and a COM8116 on `E8`–`EB`, with the Expansion
  Interface decoding eight ports and the card claiming four. Both directions run at
  their own baud rate, the frame format changes how long a character takes, and
  `--serial` says what is on the other end: `loopback`, `tcp:HOST:PORT` to dial out,
  `listen:PORT` to wait for a connection on this machine (it binds `127.0.0.1` only), or `none` for a card with nothing attached. The
  Settings window's Storage tab, opened from the RS-232 lamp, plugs the card into any of those
  while the machine runs, shows what went each way and saves the transcript. A
  peer on a socket raises carrier and data set ready, with clear to send following the
  card's request, and drops them when it leaves; a `listen:` endpoint then waits for the
  next caller, and the coming and going is said once on stderr.
- **The cassette**, in `.CAS`, `.WAV` and `.CPT`, at 500 baud and Level I's 250, with
  two decks and a recorder, and CLOAD works on every Level II build. Level I's tapes have a
  frame of their own, read off its ROM: `trs80 tape info` names one and `tape extract`
  writes its bytes, a deck plays a `.cas` at 250 baud in a Level I machine, and the CLI
  refuses to write a Level II tape at 250 baud, which would load on neither machine. Port `FF` bit 7 is
  modelled as what it is — a flip-flop
  that a tape pulse sets and *any* `OUT` to the port clears — which is the fact the
  whole subsystem turns on and which no document states. The pulse geometry was
  measured from the ROM's own write routine rather than computed.
- **Sound.** The machine has no sound hardware; games drive the cassette DAC as a
  speaker. Its four levels come from the schematics (rest is 0.46 V, not zero), and the
  output is resampled by an integrating filter so a 256 µs pulse survives.
- **Speed** from 0.1× to unthrottled, defaulting to authentic. Roughly 450 MHz
  emulated on a modern machine — about 250× the original.

## How it is put together

```
trs80-z80     the CPU. no_std, no required dependencies, generic over a Bus trait
trs80-core    the machine: memory map, video, keyboard, cassette, floppy, serial
trs80-tape    tape codecs: pulses <-> bits <-> CAS/CPT/WAV, and file framing
trs80-disk    disk codecs: tracks <-> JV1/JV3/DMK, gaps and CRCs included
trs80-basic   Level II tokeniser and detokeniser
trs80-asm     Z80 assembler, undocumented instructions included
trs80-icon    the application's icon: the machine on a desk, drawn once
trs80-retrostore  the RetroStore's Model I titles, and what loading one takes
trs80-host    a thread, a mailbox and a pacer. the only thing that sleeps
trs80-audio   the cpal device. the only crate that links platform audio
trs80-agent   token-efficient encodings and the tool dispatcher
trs80-mcp     Model Context Protocol over stdio
trs80-chat    a conversation with a language model that works the machine
trs80-http    the tool dispatcher over HTTP, and a browser view
trs80-gui     the desktop window
trs80-cli     the `trs80` binary
trs80-mobile  what both phone apps share: the machine, its readouts and the chat, behind one type

android/rust  the JNI bridge the Android app calls, over trs80-mobile
ios/rust      the C ABI the iOS app calls, over trs80-mobile (include/trs80.h)
```

Each crate has a README of its own in `crates/<name>/`, with what it is, what it is used
for, its public surface and how it is checked. The two bridges are workspaces of their own,
with lockfiles of their own, outside `crates/`; they depend on the workspace crates by path.

`trs80-tape`, `trs80-disk`, `trs80-basic` and `trs80-asm` are `no_std` and know
nothing about the machine — they are pure codecs, which is what lets the tests point them at the ROM and
compare. `trs80-tape` is integer-arithmetic throughout, so decoding a noisy `.WAV` is
bit-exactly reproducible rather than drifting with the host's floating point.
`trs80-audio` exists purely so `trs80-host` never links CoreAudio or ALSA and the
workspace still tests on a machine with no sound card.

`trs80-core` is `#![no_std]`. That is not portability ambition — it makes
`std::time::Instant`, `thread::sleep` and `std::fs` unnameable inside the emulator, so
the determinism the agent interface and the test suite both rely on cannot quietly
erode. The machine advances to absolute cycle targets and reports what happened;
mapping that onto wall-clock seconds is the host's job, and emulation speed is a
pacing ratio rather than a change to the clock constant. (If speed *were* implemented
by changing the clock, the real-time clock divisor and the cassette bit cell would move
with it, and a tape saved at 4× would be unreadable at 1×.)

A `Session` handle is `Clone`. That is the whole of hybrid operation: the window holds
one clone and the agent holds another, and every mutation is serialised through one
mailbox on one thread.

## Tests

```sh
cargo test --workspace --release
cargo run --release -p trs80-z80 --example zex -- tests/fixtures/zexall.com
```

The CPU is held to two independent suites. **ZEXDOC and ZEXALL** — Frank Cringle's
exercisers, which CRC the machine state after every addressing-mode variant of every
instruction against values taken from real silicon — pass all 68 groups, undocumented
flag bits included. **SingleStepTests/z80** contributes 1,604,000 single-instruction
vectors that additionally pin exact T-state counts; all pass. Those fixtures are about
1.5 GB and are not in the repository:

```sh
git clone --depth 1 --filter=blob:none --sparse \
    https://github.com/SingleStepTests/z80.git tests/fixtures/z80-single-step
cd tests/fixtures/z80-single-step && git sparse-checkout set v1
```

Without them that test reports what it skipped and passes, so a fresh clone still
builds green.

The phone apps are tested by `android/test.sh` and `ios/test.sh`: each runs its bridge's Rust
tests and then the app's own (JVM unit tests on Android, the iOS simulator's XCTest), and
`--strict` makes a missing SDK or simulator a failure rather than a skip. CI builds, lints and
tests both bridges on every push, but the Kotlin and Swift halves only through those scripts,
so a change to a crate the bridges use (`trs80-core`, `trs80-host`, `trs80-agent`,
`trs80-chat`, `trs80-retrostore`, `trs80-mobile`) is checked with both before it lands. The `zex` example above is a manual check, not part of `cargo test`: it
needs `zexall.com` and `zexdoc.com` (Frank Cringle's exercisers, about 8 KB each), which
are not in the repository either — drop them in `tests/fixtures/`.

Above the CPU, the tests run the real ROM: booting to `MEM SIZE?` and on to `READY`
in both the bare and Expansion Interface configurations, typing a long line with
repeated letters and checking `LIST` gives it back exactly, `PEEK`ing video RAM to
confirm the regenerated bit, `SET`/`POINT` agreeing with the emulator's own view of
the graphics grid, BREAK interrupting a running program, the RESET button warm-starting
without losing it, the real-time clock ticking exactly forty times a second, snapshots
round-tripping, and two identical scripted sessions coming out bit-identical.

The subsystems added later are all held to the ROM rather than to a specification,
because the specifications turned out to be wrong:

- **The cassette.** `CSAVE` output is captured, decoded and compared byte for byte
  against what the ROM actually writes; a synthesised tape is fed back and `CLOAD`ed;
  and the closed loop — the machine writes a tape, we decode it, hand it back, and it
  loads — pins the pulse-edge convention against itself with no external ground truth.
  A separate test corrupts a SYSTEM checksum and asserts the loader prints `C` and
  **keeps going**, which every document says it does not.
- **The tokeniser.** A corpus of programs is typed into a real machine through the real
  keyboard, and `[TXTTAB, VARTAB)` is compared byte for byte with what the crate
  produces from the same text. That validates against CRUNCH itself, edge cases
  included — it found a genuine gap on its first run.
- **The assembler.** Every reachable encoding is disassembled, the text fed back
  through the assembler, and the result must disassemble to the same text: 4,870
  encodings plus all 7,418 instructions in the ROM. Byte equality would be the wrong
  property, since `NEG` has eight encodings and any instruction can carry a redundant
  prefix, so the ambiguity classes are computed inside the test rather than listed by
  hand.
- **The floppy subsystem.** The most valuable single test is the ROM's own boot loader
  reading track 0 sector 0 into `4200` and jumping to it: one assertion covering the
  drive-select latch, the motor one-shot, the READY line the board synthesises, a
  Restore, the BUSY poll, Read Sector, the data-request poll and the data register. Two
  bugs survived every unit test and died the moment a real disk was in the drive — a
  transfer that started before the sector had come round, and a doubler command decoded
  one bit too strictly. Point `TRS80_TEST_DISKS` at a directory of images and the suite
  boots each one and requires an operating system prompt rather than an error message;
  leave it unset and it skips, which is what CI does, because those images are not
  redistributable. `real_system_disks_take_a_write` in that file is the one that boots a
  DOS, saves a program, reloads it and requires no error — so if a disk write is
  suspected, that is the test to run:

  ```sh
  TRS80_TEST_DISKS=~/disks cargo test -p trs80-core --test real_disks -- --nocapture
  ```

  A disk from `trs80 disk new` cannot stand in for one: it is a formatted surface with
  no filesystem on it, and a DOS refusing to write to it is correct rather than a bug.
- **Contention.** A stress harness runs whole MCP sessions across more threads than the
  machine has cores. Repeating a test never catches a scheduling-dependent bug;
  oversubscribing does. It found one here: a hard reset that left the previous screen up
  while the ROM re-booted, so a caller waiting for `MEM SIZE` matched the run before
  last and typed into a machine that was still booting.

## The ROMs

`roms/` holds Level II BASIC v1.3 and the six character generators, built into the binary
so every test and every front-end can make a working machine with no path to get wrong.
Beside v1.3 in `roms/system/` are the other seven system ROMs, one **combined image**
each — ROM A and ROM B written end to end, which is exactly what goes into the address
space, so `--rom-image <FILE>` needs nothing but the file:

| `roms/system/` | |
|---|---|
| `level1.bin` | Level I BASIC. Four kilobytes; ROM B is not fitted |
| `level2-v1.0.bin` … `level2-v1.2.bin` | the earlier Level II builds, which ask `MEMORY SIZE?` |
| `level2-v1.3.bin` | the default, and what is embedded |
| `level2-v1.3-patched.bin` | the keyboard-bounce patch, which is ROM A only |
| `diagnostic.bin` | the community test ROM by Frank IZ8DWF, Dave KI3V and Adrian Black. Four kilobytes |

`--rom <ROM_A> <ROM_B>` loads a split pair instead, and the six character generators in
`roms/char/` are reachable by number through `--charset-set` with no file at all:

| `--charset-set` | |
|---|---|
| `1` | **CG0**, the first: a floating `a`, no arrows or `£`, no descenders |
| `2` | no floating `a`; still no arrows or `£`, still no descenders |
| `4` | arrows and `£` arrive |
| `8` | descenders arrive |
| `16` | **CG2**, the last one, and the default here: codes `00`–`1F` drawn as `@` to `_` |
| `17` | Japanese Kana, for the second socket |

`--rom A B --charset C` loads images from files instead, and `--charset-b D` or
`--charset-b-set 17` fits the Japanese machine's second character generator —
`--chargen a|b|switchable` picks the jumper position that decides whether port `FF`
bit 7 can reach it.

The board is written up sheet by sheet, along with the Japanese variant, the Expansion
Interface, the doublers and the serial card, in a separate repository:
[**TRS-80-Model-I-Info**](https://github.com/RetroStack/TRS-80-Model-I-Info),
whose `docs/` holds `schematics-model-1-rev-g.md`, `schematics-japanese-model-1.md`,
`schematics-model-1-ei-rev-d.md`, `schematics-percom-doubler.md` and
`schematics-model-1-rs232.md`. Every claim in it is checked by an executable assertion
against the KiCad netlists, and the harness that does the checking is in its `verify/`.

Where the emulator departs from the period documentation — the port-`FF` width readback,
the mode-select inversion, the cassette DAC's rest voltage — the reasoning is in the code
at the point of use, traced back to those sheets.

## Licence

MIT — see [LICENSE](LICENSE).

The ROM images that travel with this repository, and the operating systems the catalogue
names but does not ship, are other people's work. [NOTICE.md](NOTICE.md) says what and
whose.
