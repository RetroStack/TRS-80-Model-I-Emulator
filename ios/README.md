# TRS-80 Model I — iPhone and iPad

A TRS-80 Model I on an iPad or an iPhone: the real Level II ROM on a cycle-accurate Z80,
the same emulator core the desktop build uses, with a touch front end.

Nothing is reimplemented. The Z80, the video board, the FD1771, the cassette port and the
Expansion Interface are the emulator's own crates, unchanged; what is here is a C ABI and
a SwiftUI app.

---

## What works

| | |
|---|---|
| Machine | 4K / 16K / 32K / 48K, with or without an Expansion Interface |
| Cards | Real-time clock, floppy controller, printer port, RS-232, lowercase modification. With the printer set to capture, what it prints shows in Media. The RS-232 card is fitted but has nothing to plug into on a phone: what a program sends goes nowhere |
| Display | 64 × 16 with the machine's own dot shape, 32-column wide mode, Green Phosphor and Scanline Gaps |
| Keyboard | The Model I's own layout, drawn to look like it — staggered rows, black caps with both legends printed and a light-grey `ENTER`, on a charcoal panel in the silver case, two `SHIFT` keys, and `@`, `BREAK`, `CLEAR` and the arrows where the machine has them. It covers the bottom of the screen rather than taking a share of it, opaque or up to 50% see-through (Settings › Display), and when it covers the row the cursor is on, that row is drawn just above it. Its case runs edge to edge; its keys keep clear of the Dynamic Island |
| Game pad | A joystick and up to six labelled buttons over the screen — SPACE and CLEAR by default. Any of them, and any control of a game controller, the D-pad, sticks, triggers, Menu and Options included, can be given any key. Each mapping is a named profile, kept as it is edited and switched in Settings › Controls |
| Assembler | Write Z80 assembly — coloured by the assembler's own lexer, so the editor cannot disagree with the compiler — compile it, and see where each segment would land in the machine before loading it. Its controls are one row of icons, each named by VoiceOver and a pointer's tooltip |
| Chat | A tab under the source where a model you choose — Claude, OpenAI, Gemini, Meta's Muse, OpenRouter, or Ollama on your own computer — reads the screen and memory, runs and steps the program, and edits the source, with an undo for its edits. It can be given the RetroStack plugin's skills, downloaded from GitHub and kept on the device only when Download is pressed in its settings; Check for updates offers a newer version by its commit |
| Paste | A long press on the screen pastes what was copied, typed into the machine at the ROM's pace; what a Model I has no key for is left out and counted |
| Storage | Tapes (`.cas`, `.cpt`, `.wav`) and disks (`.dsk`, `.jv1`, `.jv3`, `.dmk`), written back, into any drive the machine has or either deck it can select, with write-protect, rewind and a new blank disk; and a recorder on deck 0 that saves what CSAVE wrote into the library under a name of its own, never over a file |
| Programs | `.cmd` unpacked, `.bas` tokenised and `.asm` assembled straight into memory |
| About | Settings' About page: the icon, the name, the app's version and build, the system and device, the engine's version, commit and snapshot format, the copyright lines, and Licences. Copy Diagnostics puts all of that and this machine's state on the clipboard, never a key, a chat or a source; Report a Problem opens the issues page |
| RetroStore | The store's Model I titles with their pictures, on the Media pane's second tab. One loads with a tap, or says why this machine cannot run it and offers to switch the machine |
| Sound | The cassette-port DAC, which is what every Model I game with sound uses |
| State | Quick save and restore |
| Debugger | The inspector's Debugger pane: registers, disassembly and a memory window, live while the machine runs |

Files open from the Files app and from other apps' share sheets, and the app's own library
is visible in Files — so a disk written inside the emulator can be got back out. Files offers
the app for every format it opens: tapes, a `.wav` recording, disks, `.cmd` programs and
`.bas`, `.asm` or `.z80` source, without claiming any of them as its own.

## Where things are

The layout follows the desktop window's, after the RetroStack app Lectern.

- **The toolbar:**
  - the machine's switches, the speed, and what goes in and comes out;
  - at its right-hand end, More and Settings;
  - **More** holds every command, grouped as the desktop's menus (File, Machine, View, Help),
    each with its key. What does not fit on the bar is in it too.
- **The menu bar** on an iPad has the same commands, under the app's menu, File, Machine, View
  and Help, with their ⌘ keys.
- **The full-view button,** in the screen's top-left corner, puts the toolbar and the status bar
  away together and brings them back.
  - In full view the screen and the drawn keyboard reach every edge, and the system's own bars go
    too: the home indicator fades, and the first upward swipe from the bottom edge goes to
    the keyboard.
  - While the status bar is away, its message and Undo show over the top of the screen, and a dot
    on the button says a message is waiting.
- **Settings** (the gear) has six pages: General, Machine, Display, Controls, Chat and About, in
  grouped forms.
  - Where there is room (a phone on its side, and on an iPad a page-sized sheet), the list of
    pages is beside the page. Otherwise a page is pushed onto the list.
  - Each page says where its settings act: at once, at Save, or at Apply and Restart.
  - Each row's ⓘ opens a popover.
  - Machine is in the desktop's three parts (Model, Expansion and Drives), with its changes
    marked, and Apply and Revert.
  - A lamp opens the Machine part that sets it. Pad opens Controls at half height, with the pad
    still answering. The assembler's gear opens Chat.
- **The inspector** has three panes behind an icon switcher:
  - **Media:** the library and the RetroStore;
  - **Storage:** Write Back and Speaker, then the drives, the decks with the recorder, and the
    printer;
  - **Debugger.**

  It is a column beside the screen on an iPad and on an iPhone on its side, and a sheet on an
  iPhone upright. Media and Debug on the toolbar open it, and the drive and deck lamps open
  Storage.
- **A hardware keyboard** has the desktop's macOS keys:
  - **F1**–**F4** set the speed, **F5** resets, and **F6**/**F7** save and restore the state;
  - **⌘P** pauses, **⌘E** shares a screenshot and **⌥⌘S** writes the disks back;
  - **⌘1**, **⌘2** and **⌘4** open the panes, and **⌘,** opens Settings;
  - **F12** opens the assembler;
  - **⌘/** opens the Keyboard Reference, which lists them all.

  Control does what ⌘ does, for a keyboard made for another computer.

Where each thing the app had before went:

| before | now |
|---|---|
| the settings sheet's presets, machine and Apply | Settings › Machine |
| the settings sheet's display switches, and sound | Settings › Display, Settings › General |
| the settings sheet's About and Copy diagnostics | Settings › About, and More's Help |
| the game pad sheet | Settings › Controls, which Pad opens |
| the chat's settings sheet | Settings › Chat, which the assembler's gear opens |
| the media sheet's library and RetroStore | the Media pane |
| the media sheet's drives, decks, recorder and printer | the Storage pane |
| the debugger sheet | the Debugger pane |
| More, for what did not fit on the bar | More, which now holds every command |

## What it asks of the device

**Two uses of the network, and one permission:** the RetroStore tab and the Chat tab, over
HTTPS through URLSession, since the Rust library links no TLS. Nothing is fetched until one of
them is opened. The store's requests carry nothing but what to list and which title to fetch.
Files arrive through the document picker, which grants one file rather than access to
storage, and everything is kept in the app's own container. For App Privacy: no tracking, no
analytics, no identifiers; see Releasing for the chat.

**The chat sends your prompts, your source and what its tools read from the machine to the
provider you pick,** and to no one else; the settings say so beside the key. A key is checked
with its provider before it is kept, in the Keychain, readable only while the device is
unlocked and only on this device, so it is never in a backup. It is added to a request on its
way out and never crosses into Rust, and a request that carries one never follows a redirect.

Plain `http://` is for one thing: an Ollama server on your own network, at the address you
give. That is the one permission: iOS asks the first time the app reaches a device on the
local network. Give the address as an IP address, a `.local` name or a name without dots, as
App Transport Security refuses plain http to any other name.

iOS and iPadOS 17 or later.

---

## Building

### Once

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios
```

Xcode 16 or later. Nothing else: no CocoaPods, no Swift Package dependencies, no
XCFramework to fetch. On an Intel Mac only `x86_64-apple-ios` is needed for the simulator;
`aarch64-apple-ios-sim` is the Apple silicon equivalent.

**An installed Xcode is not necessarily the selected one.** `xcode-select -p` can point at
`/Library/Developer/CommandLineTools`, and then `xcodebuild` refuses with "requires Xcode" even
though Xcode is in `/Applications`. `./test.sh` finds it and sets `DEVELOPER_DIR` for itself, so
it needs nothing from you; pointing `xcode-select` at Xcode is the permanent fix and needs
`sudo`, which is why the script does not depend on it:

```sh
sudo xcode-select -s /Applications/Xcode.app/Contents/Developer
```

### Then

Open `TRS80.xcodeproj` and run, or build for the simulator, which needs no signing:

```sh
xcodebuild -scheme TRS80 -destination 'generic/platform=iOS Simulator' build
```

A device build signs automatically and so needs a development team, chosen in Xcode under
Signing & Capabilities. To check that the device slice builds and links without one, add
`CODE_SIGNING_ALLOWED=NO` to `-destination 'generic/platform=iOS'`.

A build phase runs `rust/build-rust.sh`, which builds the emulator for whichever platform
and architecture Xcode is currently building — one target, not four, so an incremental
build does not rebuild the world because a Swift file changed. The result is a static
library the app links.

If that phase fails with "cargo is not on the PATH", that is the usual one: Xcode does not
read a login shell's profile, so `~/.cargo/bin` is missing from a build phase. The script
looks in `$CARGO_HOME/bin` and the obvious places first (`scripts/find-cargo.sh`, which both
test scripts share) and says so plainly when it cannot find it.

### Testing

```sh
./test.sh                      # both of the below, picking whichever simulator you have
./test.sh --rust-only          # just the crate, for a quick loop
```

Or the two halves by hand:

```sh
cargo test -p trs80-mobile                              # from the repository root
cd rust && cargo test                                   # the C ABI itself
xcodebuild -scheme TRS80 -destination 'platform=iOS Simulator,name=<simulator>' test
```

`<simulator>` is one `xcrun simctl list devices available` names. `test.sh` runs all three. CI
runs the two Rust ones (the shared crate with the root
workspace, the bridge in its `bridges` job), but the simulator pass runs nowhere else, so
`./test.sh` is what checks the two languages against each other. It picks the first numbered iPhone
simulator the machine has, rather than naming one that a later Xcode may not ship.

`cargo test` needs no simulator and covers everything that decides what the app *does*,
because that is all in Rust: the sandbox rule, the frame cache, the lamp logic, the
keyboard layout, the audio ring, and the ABI's behaviour on a freed handle. The Xcode tests
cover the boundary between the two languages, which nothing else checks — see below.

Run the Xcode tests on the **simulator**. The contract tests read source files from the build
machine's filesystem, which the simulator shares and a device does not: the bridge's `ffi.rs`
and `trs80.h`, the shared crate's `abi.rs`, `audio.rs`, `keys.rs`, `pad.rs`, `syntax.rs`,
`theme.rs` and `emu/`, the core's video constants, and the app's own Swift files.

### What has actually been run, and what has not

Worth stating plainly, because "it compiles" and "it works" are different claims and the gap is
where this port's remaining risk lives.

Run: the app builds, installs, launches and passes its unit tests in an iOS 26.3 simulator
(iPhone 17 Pro, on an Intel host, Xcode 26.3), and the arm64 device slice builds and links
(`xcodebuild build -destination 'generic/platform=iOS' CODE_SIGNING_ALLOWED=NO`).

Not run: everything a simulator cannot be honest about — the audio session against a real
silent switch, the document picker and share sheet, suspend-and-flush when the system takes the
app away, and the Z80's speed on real hardware. None of those are covered by a passing test
suite, and a green `./test.sh` should not be read as covering them.

One thing to know about the test bundle: `libtrs80_ios.a` is linked into `TRS80Tests` as well
as into the app, so `LibraryTests` exercises the bundle's own copy of the emulator rather than
the app's. Harmless — they are built from the same source in the same build — but it means these
tests check the library, not the app's instance of it.

---

## How it is put together

```
ios/
  test.sh        everything in this folder that can be tested, tested
  rust/          A Rust static library: the C ABI over crates/trs80-mobile
    build-rust.sh    Xcode's build phase: the one target Xcode is building
    src/lib.rs       re-exports the shared half
    src/ffi.rs       type conversion, and nothing else
    include/trs80.h  the boundary, hand-written and pinned by a test
    include/module.modulemap   the header as the `TRS80Core` module Swift imports
    tests/app_icon.rs   the app icon, painted from the shared drawing
  TRS80/         The SwiftUI app
  TRS80Tests/    The contract tests
crates/trs80-mobile/   The portable half, shared with the Android app
    src/emu/         every decision about what a control means, by subject
    src/frame.rs     video RAM to RGBA: phosphor, scanlines
    src/lamps.rs     the seven status lamps: presence, and activity
    src/keys.rs      the Model I keyboard, as data
    src/pad.rs       the game pad: its profiles, a controller's keys, and where the thumb is pointing
    src/syntax.rs    one line of source, classified and coloured for the editor
    src/audio.rs     a lock-free ring to the audio device
```

### The split, and why it is where it is

Everything that decides behaviour is in Rust, in `crates/trs80-mobile`'s `emu/`, the same
files the Android app uses; everything in `ffi.rs` is type conversion. A change to the shared
crate is a change to both apps: run both `ios/test.sh` and `android/test.sh`. That is not tidiness, it is what makes the port testable. `cargo test` runs on
a development machine with no simulator; what is left to go wrong is the conversion, which
a compiler checks.

### The seam nothing else checks

A C ABI has no type checking across it. The header is hand-written, and a header that
disagrees with the library it describes is **not a compile error** — it is a wrong call at
run time, which on a C ABI is a crash with no useful stack. A renumbered constant is worse
still: `trs80_file` would quietly eject a disk where it was asked to insert a tape, with no
error anywhere.

`NativeContractTests` reads `ffi.rs` and `trs80.h` and compares them: every exported
function is declared, every declared function exists, the operation and readout numbers
match, the lamps are in the same order as in `lamps.rs`, and the RetroStore and Chat tabs read
only keys and states that `emu/` writes. `LibraryTests` then asks the
real library about itself — the frame size, the lamp count, the keyboard, the chat's
providers — so the ABI is exercised rather than described.

### The chat, decided in Rust too

`crates/trs80-chat` builds every request, reads every reply, runs the model's calls on the
machine and keeps the transcript, so the conversation is the desktop's. The app carries the
requests it is handed (`ChatCarry.swift`), adding the key only where a request names its
header, and answers the model's reads and edits of the source, which Rust makes.

### Memory, in one place

Every string the library returns is a Rust allocation that Swift cannot free: different
allocators, and `free()` on one of ours is undefined behaviour that usually appears to
work, which is the worst way for it to be wrong. `Native.takingString` frees it, and
nothing else calls a string-returning function directly.

### Things that are decided in Rust on purpose

* **The keyboard layout, and its colours.** In `keys.rs`, so the drawn keyboard cannot
  invent a key the matrix does not have. The table carries the row
  stagger, each cap's kind and the machine's own palette, so the app decides how a cap is
  *drawn* and nothing about what is on it or what colour it is.
* **The lamps.** Which lamp is lit, and whether it is flashing.
* **The game pad and a game controller.** In `pad.rs`:
  - what each control posts, a controller's "same as the pad" included;
  - the stick's dead zone and diagonals, and when a trigger counts as pressed;
  - the profiles, their names and their limits.

  The app sends where the thumb is and which element moved, and draws what comes back.
* **The machine's configuration, and the rules for changing it.** It crosses as the core's own
  serde JSON, so a field added to `MachineConfig` is carried through Apply and the saved
  machine with nothing to keep in step; a control for it is still a row on Settings' Machine
  page. Every control goes through `trs80_mobile::setup`, the desktop's own rules: ticking the
  controller fits a drive, 48K fits the Expansion Interface, and the page says what else moved. The
  doubler, the drives on the cable and their tracks, the printer's capture, how RAM fills at
  power-on and wide mode are all there.
* **The app icon.** `AppIcon.appiconset/icon-1024.png` is the drawing in `crates/trs80-icon`,
  the Model I every platform's icon is painted from, on its tile at 1024 pixels. It is
  written by `rust/tests/app_icon.rs`, which fails when the image is anything else, so change
  the drawing rather than the PNG, then rewrite it with `TRS80_WRITE_ICONS=1 cargo test` in
  `rust/`. It is RGB with no alpha channel, as the App Store requires. iOS rounds its corners,
  and with no dark or tinted image of its own, derives those looks from this one.

---

## Decisions worth knowing about

What both apps decide alike, the shape of a dot, the scanlines, the amber lamps, sound and
what Apply does, is in [crates/trs80-mobile/README.md](../crates/trs80-mobile/README.md#what-both-apps-decide-alike).
These are iOS's own.

**Audio is `.ambient` and mixes with others.** An emulator is not a media player: it must
respect the silent switch, must not stop what someone is already listening to, and has no
business in the lock screen's transport controls. A BASIC program beeping is exactly the
sound that category exists for.

**The render block takes no lock.** It runs on a thread the scheduler has promised the CPU
to, and a lock there is a priority inversion whose symptom is a dropout. The ring behind it
is lock-free for that reason, and `trs80_audio_pull` is the one entry point deliberately
*not* wrapped in a panic guard — recording an error would take a mutex. It pulls from a port
taken with `trs80_audio_port`, not from the machine, which a rebuild (Apply, a preset, a store
switch) replaces whole while the block runs; the port is the same one throughout.

**The machine pauses when the app leaves the screen,** and the disks are written back at
the same moment. iOS suspends a backgrounded app within seconds and terminates one that
keeps a core busy, and an unflushed disk is the one kind of data loss this emulator can
cause. Doing it at `deinit` would be too late: that is not guaranteed to run.

**Files are copied into the container rather than opened where they lie.** A
security-scoped URL is not guaranteed past the launch that produced it, and a disk that
could not be written back after a restart would lose whatever was saved to it.

---

## When something goes wrong

Messages go to the unified log under the subsystem `org.retrostack.trs80`: Console.app, or
`log stream --predicate 'subsystem == "org.retrostack.trs80"'` with the device attached; debug
lines show with `--level debug`. A key, a prompt, a request's body and a file's contents are never
logged. No sound
is most often the silent switch. Settings' About section copies the diagnostics a report needs:
paste them into the issue with what you did.

## Releasing

1. Set a development team in the target's Signing & Capabilities.
2. `xcodebuild -scheme TRS80 -archivePath build/TRS80.xcarchive archive`, then export and
   upload from Xcode's Organizer.
3. Keep the archive's `dSYMs` folder per version: a crash report is read against it, and
   the Rust library's line tables are in it (`debug = "line-tables-only"` in
   `rust/Cargo.toml`).
4. App Privacy: no tracking, no analytics, no identifiers. The RetroStore tab's requests
   carry nothing but what to list and which title to fetch. The Chat tab sends what the
   person types, their source and what the tools read from the machine to the AI provider
   they choose. Guideline 5.1.2(i) asks that data shared with a third-party AI be disclosed,
   and permitted before it is sent: the settings name the provider and what goes to it beside
   the key, and nothing is sent until the person saves them. The privacy policy has to say the
   same.
5. `ITSAppUsesNonExemptEncryption` is already `false` in `Info.plist`, so no export
   compliance questionnaire appears on every upload.

The app carries Radio Shack's Level II ROM compiled in, which is what makes it a Model I
rather than a machine that looks like one; [NOTICE.md](../NOTICE.md) says whose it is. Check
the licence terms that apply to you before publishing it on the App Store.
