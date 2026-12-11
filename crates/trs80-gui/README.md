# trs80-gui

The desktop front-end for the TRS-80 Model I emulator: a monitor, a control panel and a
debugger.

This crate holds no emulation. It reads the lock-free `MachineView` that the machine
thread publishes each slice, and posts input back through a `Session` handle — the same
handle an agent holds, which is what lets a person type into the window while an agent is
working. It renders through `trs80_core::render_ram`, so the window, the agent and the
tests cannot disagree about what is on screen.

## Using it

```sh
trs80 gui --preset ei-48k
trs80 gui --tape game.cas --audio
trs80 mcp --gui                  # a person and an agent, one machine
```

From Rust it is one call, which blocks until the window closes:

```rust
let closed = trs80_gui::run(session, roms, media, started, save_to, keep, version)?;
```

`media` is the media library to list, `started` the settings the machine was started with,
`save_to` where the window's settings are written (or why this run writes none), `keep` the
recording, serial log and loaded source the command line asked for, and `version` what the
About group shows. `closed` says how the window was left, for the caller's own teardown:
whether to write disks back, and what the window already kept on its way out.

## What is in it

| key | |
|---|---|
| **F1**–**F4** | quarter speed, authentic 1.774 MHz, four times, unthrottled |
| **F5** | the RESET button — a warm start, not a power cycle |
| **F6** / **F7** | save and restore the state slot named on the Program tab |
| **F8** | the media library |
| **F9** | the debugger window |
| **F10** | the Settings window |
| **F12** / **Shift-F12** | the assembler / its Chat tab |
| **Esc** | BREAK |
| **Home** | CLEAR |
| **Cmd-V** / **Ctrl-V** | types what was copied into the machine, at the ROM's pace |
| **Backspace** | left arrow |
| **Tab** | left alone, so it can still move focus |
| **`** | @, in positional mode |

The function keys are consumed by the emulator and never reach the machine. Everything
else does, in one of two modes: *symbolic* (the default) takes what your keyboard layout
actually produced, so a `"` is a `"` wherever it lives; *positional* maps host keys to
matrix positions one for one, which is what a game expecting a 1979 keyboard wants. A
press and release inside one frame is detected as a tap and re-scheduled through the
machine's input queue, or the ROM's debounce would swallow it.

| panel | |
|---|---|
| the screen | integer-scaled, squeezed to `PIXEL_ASPECT = 0.52` — the real board's dots are twice as tall as they are wide — with optional scanline gaps and green phosphor |
| toolbar | the machine's switches (power, RESET, pause), the speed slider, what goes in and comes out (media, state slots, disk write-back, screenshot), full screen, and — held at the right-hand edge — the Assembler, the debugger and Settings. Icons are drawn from primitives rather than typed as glyphs, because two of the fonts egui bundles are unreliable on some machines |
| status bar | read-only, apart from the lamps: measured MHz, emulated seconds, `PC`, the RAM and Expansion Interface configuration, a lamp per peripheral that opens the tab configuring it, and a marker while an agent is running |
| Settings (**F10**) | a window of its own, in seven tabs (General, Display, Input, Machine, Video, Storage and Program): machine configuration and restart — RAM, Expansion Interface, controller, doubler and drive count — speed, both cassette decks with record, save and eject, the four floppy drives with head track, write protect and write-back, the speaker checkbox, what a capturing printer printed (read, saved to a text file or cleared, and opened from the printer lamp), what the RS-232 card is plugged into (plugged in, unplugged, what went each way, and the transcript saved, opened from the RS-232 lamp), display options, keyboard mode, RESET and power cycle, and an About group on General: the build as `--version` gives it, where to report a problem, and Copy diagnostics (the build, this computer as `trs80 doctor` reports it, the machine, its ROM's digest and its state, never a key) |
| media window | two tabs. **Folder** lists the tapes, disks and programs in the media folder, each loaded with a click. **RetroStore** lists the store's Model I titles with their pictures: one is saved into the media folder and started, or booted from drive 0, with a click, and one the machine cannot run says why on hover and offers to switch the machine |
| assembler, Chat tab | a conversation with a language model that works the machine and edits the source, through `trs80-chat`. Undo AI edit puts the source back. A gear beside the panel's fold opens the settings: the provider, a key checked before it is kept in the system's keychain, and the model. Requests go out through curl, with their headers on its standard input |
| debugger (**F9**) | step and run, the registers as grouped pills — what the last stop changed lit yellow for a moment — with the nearest symbol (the assembler's labels while its build is in memory, the ROM's names otherwise), disassembly at an address that follows the PC when the machine stops out of sight, with `>` on the PC's line, `*` on an armed one and paging either way, breakpoints armed, listed and removed by address (an agent's included), and a memory dump, all from `trs80-agent`, so it shows exactly what an agent would be told |

The icon the window, the Dock and the taskbar show is `trs80-icon`'s drawing of the machine,
on a tile with rounded corners, painted at 512 pixels as the window opens.

## How it is checked

```sh
cargo test -p trs80-gui --release
```

The tests drive the window headlessly, through `egui_kittest` and the crate's `testkit`:
- the key map: Esc stops a running program, Home clears, Backspace is the left arrow, F1 is
  not forwarded at all, and every key in the 8x8 matrix has a host key in positional mode;
- the Settings window's model, and every tab against `tabs.snapshot`;
- the editor's highlighting, value tips and debugging, the chat tab, the media window and the
  store, the toolbar, the status bar and its lamps;
- that every source file draws only glyphs the bundled fonts have.

The emulation itself is not in this crate, and is tested where it is.

## Features

`audio` — on by default; pulls in `trs80-audio` and lets the speaker checkbox open a real
device. Without it the checkbox reports that this binary was built without audio support,
and nothing else changes: the capture behind the tape recorder and
`trs80_state what:["audio"]` runs either way. The feature exists so the window can be
built on a machine with no audio development headers.

`accessibility` — on by default; turns on eframe's AccessKit adapters, so the labels the window
carries (the screen's text, each lamp's state, every button) reach VoiceOver, Narrator and Orca.
`--no-default-features --features audio` leaves it out, and with it the platform adapters: on
Linux, the D-Bus connection Orca listens on.

## When something goes wrong

Start it with `--no-config` to rule the settings file out. The About group at the foot of
Settings' General tab copies the diagnostics a report needs: paste them into the issue, with what
you did and what you saw. A panic is kept as `crash-<time>.txt` beside the downloaded skills.

## Where it sits

Depends on `trs80-core`, `trs80-host`, `trs80-agent`, `trs80-asm`, `trs80-icon`,
`trs80-retrostore`, `trs80-chat`, optionally `trs80-audio`, `rfd` for the file dialogs, `image` with only its PNG decoder for the store's pictures (eframe
builds it anyway), and `eframe`/`egui` pinned to `=0.32.3` — 0.35 removed the docked panel
containers and reshaped the `App` trait, which the control panel and the status bar are
built on. Used by `trs80-cli`, behind its own optional `gui` feature.

Not a workspace default member. On Linux a build needs X11/Wayland and GL development
packages; macOS and Windows need none.

Part of [TRS-80 Model I](../../README.md).
