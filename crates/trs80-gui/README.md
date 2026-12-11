# trs80-gui

The desktop front-end for the TRS-80 Model I emulator: the machine's screen, with a menu bar, a
toolbar, a sidebar of panes beside the screen, and a Settings window, laid out after the
RetroStack app Lectern.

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
About panel shows. `closed` says how the window was left, for the caller's own teardown:
whether to write disks back, and what the window already kept on its way out.

## What is in it

Every command is in the menus, with its key. A key is ⌘ on macOS and Ctrl on Windows and Linux,
except where the two columns differ. **Help › Keyboard Reference** lists them all.

| key | macOS | Windows and Linux |
|---|---|---|
| Speed: quarter, authentic 1.774 MHz, four times, unthrottled | **F1**–**F4** | **F1**–**F4** |
| The RESET button: a warm start, not a power cycle | **F5** | **F5** |
| Save and restore the state slot named on the Program pane | **F6** / **F7** | **F6** / **F7** |
| Write Disks Back | **⌥⌘S** | **Ctrl+Shift+D** |
| Save Screenshot… | **⌘E** | **Ctrl+E** |
| Settings… | **⌘,** or **F10** | **Ctrl+,** or **F10** |
| Pause or Resume | **⌘P** | **Ctrl+P** |
| Step, Step Over | **⌘T**, **⇧⌘T** | **Ctrl+T**, **Ctrl+Shift+T** |
| The Media, Storage, Program and Debugger panes | **⌘1**–**⌘4** (**F8**, **F9** for Media and the Debugger) | **Ctrl+1**–**Ctrl+4** (**F8**, **F9**) |
| Show or hide the sidebar | **⌃⌘S** | **Ctrl+Shift+I** |
| Full screen | **⌃⌘F** | **Ctrl+Shift+F** |
| The assembler / its Chat tab | **F12** / **Shift-F12** | **F12** / **Shift-F12** |
| Keyboard Reference | **⌘/** | **Ctrl+/** |
| BREAK, CLEAR, left arrow | **Esc**, **Home**, **Backspace** | **Esc**, **Home**, **Backspace** |
| Type what was copied into the machine, at the ROM's pace | **⌘V** | **Ctrl+V** |
| Tab | left alone, so it can still move focus | left alone |
| @, in positional mode | **`** | **`** |

The commands' keys are consumed by the emulator and never reach the machine. Everything else
does, in one of two modes:
- *Symbolic* (the default) takes what your keyboard layout actually produced, so a `"` is a `"`
  wherever it lives.
- *Positional* maps host keys to matrix positions one for one, which is what a game expecting a
  1979 keyboard wants.

A press and release inside one frame is detected as a tap and re-scheduled through the machine's
input queue, or the ROM's debounce would swallow it.

| part | |
|---|---|
| the screen | integer-scaled, squeezed to `PIXEL_ASPECT = 0.52` — the real board's dots are twice as tall as they are wide — with optional scanline gaps and green phosphor |
| menus | on macOS the system menu bar (through `muda`); on Windows and Linux one inside the window. The app's menu, then File, Edit, Machine, Debug, Build, View, Window and Help. Each item is greyed with its reason while it cannot act; the speeds and panes are ticked. `menus.snapshot` holds both platforms' menus |
| toolbar | the machine's switches (power, RESET, pause), the speed slider, what goes in and comes out (media, state slots, disk write-back, screenshot), full screen, and — held at the right-hand edge — the Assembler, the debugger and Settings. Icons are drawn from primitives rather than typed as glyphs, because two of the fonts egui bundles are unreliable on some machines |
| sidebar | beside the screen, widening the window rather than shrinking the screen, with four panes behind an icon switcher. **Media:** the media folder, each file loaded with a click, and the RetroStore, whose titles are saved into the folder and started, or booted from drive 0; one the machine cannot run says why and offers to switch the machine. **Storage:** Write Back and Speaker, then the drives (operating system, mount, insert, a new blank disk, write protect), the cassette decks and the recorder, what a capturing printer printed, and what the RS-232 card is plugged into. **Program:** loading a program, Run from, and the state slot, saved to and loaded from files. **Debugger:** step and run, the registers as grouped pills, the listing following the PC, breakpoints by address and a memory dump, all from `trs80-agent`, so it shows exactly what an agent would be told. Its sections fold. `panes.snapshot` holds each pane |
| status bar | read-only, apart from the lamps: measured MHz, emulated seconds, `PC`, the RAM and Expansion Interface configuration, a lamp per peripheral that opens the pane or the Settings part that sets it, and a marker while an agent is running |
| Settings (**⌘,**) | a window of its own with its page list down the left: General, Display, Input, Chat, Machine (Model, Expansion and Drives), Video (ROMs, Characters and Options) and Search, which finds a setting across the pages by its name or what it does. Each page says where its settings act: at once, or at Apply and Restart. Each row has an ⓘ, and a change waiting for Apply is marked on its row and on its part. Closing the window with changes waiting asks first. `settings/tabs.snapshot` holds every page |
| About | the app's menu on macOS, Help on Windows and Linux: the icon, the name, the build as `--version` gives it, the copyright lines, and Licences. Help also has Copy Diagnostics (the build, this computer as `trs80 doctor` reports it, the machine, its ROM's digest and its state, never a key) and Report a Problem |
| assembler, Chat tab | a conversation with a language model that works the machine and edits the source, through `trs80-chat`. Undo AI edit puts the source back. Its settings are Settings' Chat page: the provider, a key checked before it is kept in the system's keychain, and the model. Requests go out through curl, with their headers on its standard input |

### Where the window's old controls went

The window before this layout had a Setup window of seven tabs, a media window and a debugger
window. Every control it had has a home, which `homes::every_old_control_has_a_home` checks
against today's snapshots:

| before | now |
|---|---|
| toolbar: Power, Reset, Pause | the toolbar, and the Machine menu (Power Cycle, Reset, Pause) |
| toolbar: Media (**F8**), media window | the Media pane (**⌘1**, **F8**) |
| toolbar: Save, Load | the toolbar, File › Save State and Load State, and the Program pane |
| toolbar: Write | the toolbar, File › Write Disks Back, and the Storage pane's Write Back |
| toolbar: Shot | the toolbar, and File › Save Screenshot… |
| toolbar: Full | the toolbar, and View › Enter Full Screen |
| toolbar: Code (**F12**) | the toolbar, and Window › Assembler (**F12**) |
| toolbar: Debug (**F9**), debugger window | the Debugger pane (**⌘4**, **F9**) |
| toolbar: Settings (**F10**) | the toolbar, and Settings… (**⌘,**, **F10**) |
| Setup › General: saving settings, writing disks back on close | Settings › General |
| Setup › General: Copy diagnostics | Help › Copy Diagnostics |
| Setup › Display: scanline gaps, green phosphor, crisp scaling | Settings › Display |
| Setup › Display: Full screen, Save screenshot… | View › Enter Full Screen, File › Save Screenshot… |
| Setup › Input: symbolic or positional | Settings › Input |
| Setup › Machine | Settings › Machine, in its Model, Expansion and Drives parts |
| Setup › Video | Settings › Video, in its ROMs, Characters and Options parts |
| Setup › Storage: drives, decks, recording, Write all disks back, Speaker | the Storage pane (**⌘2**) |
| Setup › Program: load a program, Run from, the state slot | the Program pane (**⌘3**) |

The icon the window, the Dock and the taskbar show is `trs80-icon`'s drawing of the machine,
on a tile with rounded corners, painted at 512 pixels as the window opens.

## How it is checked

```sh
cargo test -p trs80-gui --release
```

The tests drive the window headlessly, through `egui_kittest` and the crate's `testkit`:
- the key map: Esc stops a running program, Home clears, Backspace is the left arrow, F1 is
  not forwarded at all, and every key in the 8x8 matrix has a host key in positional mode;
- the Settings window's model, and every page against `tabs.snapshot`;
- the menus against `menus.snapshot`, the panes against `panes.snapshot`, every control of the
  window before this layout against a home today, and the three front ends' names for the same
  things against each other (`terms.rs`);
- the editor's highlighting, value tips and debugging, the chat tab, the Media pane and the
  store, the toolbar, the status bar and its lamps;
- that every source file draws only glyphs the bundled fonts have.

The emulation itself is not in this crate, and is tested where it is.

## Features

`audio` — on by default; pulls in `trs80-audio` and lets the Storage pane's Speaker open a real
device. Without it Speaker reports that this binary was built without audio support,
and nothing else changes: the capture behind the tape recorder and
`trs80_state what:["audio"]` runs either way. The feature exists so the window can be
built on a machine with no audio development headers.

`accessibility` — on by default; turns on eframe's AccessKit adapters, so the labels the window
carries (the screen's text, each lamp's state, every button) reach VoiceOver, Narrator and Orca.
`--no-default-features --features audio` leaves it out, and with it the platform adapters: on
Linux, the D-Bus connection Orca listens on.

## When something goes wrong

Start it with `--no-config` to rule the settings file out. Help › Copy Diagnostics copies what a
report needs, and Help › Report a Problem opens the issues page: paste them into the issue, with
what you did and what you saw. A panic is kept as `crash-<time>.txt` beside the downloaded skills.

## Where it sits

Depends on `trs80-core`, `trs80-host`, `trs80-agent`, `trs80-asm`, `trs80-icon`,
`trs80-retrostore`, `trs80-chat`, optionally `trs80-audio`, `rfd` for the file dialogs, `muda`
and `objc2` for the macOS menu bar (on macOS only), `image` with only its PNG decoder for the store's pictures (eframe
builds it anyway), and `eframe`/`egui` pinned to `=0.32.3` — 0.35 removed the docked panel
containers and reshaped the `App` trait, which the control panel and the status bar are
built on. Used by `trs80-cli`, behind its own optional `gui` feature.

Not a workspace default member. On Linux a build needs X11/Wayland and GL development
packages; macOS and Windows need none.

Part of [TRS-80 Model I](../../README.md).
