# TRS-80 Model I — Android

A TRS-80 Model I on a phone or a tablet: the real Level II ROM on a cycle-accurate Z80,
the same emulator core the desktop build uses, with a touch front end.

Nothing is reimplemented. The Z80, the video board, the FD1771, the cassette port and the
Expansion Interface are the emulator's own crates, unchanged; what is here is a JNI bridge
and a Compose app.

---

## What works

| | |
|---|---|
| Machine | 4K / 16K / 32K / 48K, with or without an Expansion Interface |
| Cards | Real-time clock, floppy controller, printer port, RS-232, lowercase modification. With the printer set to capture, what it prints shows in Media. The RS-232 card is fitted but has nothing to plug into on a phone: what a program sends goes nowhere |
| Display | 64 × 16 with the machine's own dot shape, 32-column wide mode, Green Phosphor and Scanline Gaps |
| Keyboard | The Model I's own layout, drawn to look like it — staggered rows, black caps with both legends printed and a light-grey `ENTER`, on a charcoal panel in the silver case, two `SHIFT` keys, and `@`, `BREAK`, `CLEAR` and the arrows where the machine has them. It covers the bottom of the screen rather than taking a share of it, opaque or up to 50% see-through (Settings › Display), and when it covers the row the cursor is on, that row is drawn just above it. Its case runs edge to edge; its keys keep clear of a camera cutout |
| Game pad | A joystick and up to six labelled buttons over the screen — SPACE and CLEAR by default. Any of them, and any control of a game controller, the D-pad, sticks and triggers included, can be given any key. Each mapping is a named profile, kept as it is edited and switched in Settings › Controls |
| Assembler | Write Z80 assembly — coloured by the assembler's own lexer, so the editor cannot disagree with the compiler — compile it, and see where each segment would land in the machine before loading it. Its controls are one row of icons, each named when held |
| Chat | A tab under the source where a model you choose — Claude, OpenAI, Gemini, Meta's Muse, OpenRouter, or Ollama on your own computer — reads the screen and memory, runs and steps the program, and edits the source, with an undo for its edits. It can be given the RetroStack plugin's skills, downloaded from GitHub and kept on the phone only when Download is pressed in its settings; Check for updates offers a newer version by its commit |
| Paste | A long press on the screen pastes what was copied, typed into the machine at the ROM's pace; what a Model I has no key for is left out and counted |
| Storage | Tapes (`.cas`, `.cpt`, `.wav`) and disks (`.dsk`, `.jv1`, `.jv3`, `.dmk`), written back, into any drive the machine has or either deck it can select, with write-protect, rewind and a new blank disk; and a recorder on deck 0 that saves what CSAVE wrote into the library under a name of its own, never over a file |
| Programs | `.cmd` unpacked, `.bas` tokenised and `.asm` assembled straight into memory |
| About | Settings' About page: the icon, the name, the app's version and build, the system and device, the engine's version, commit and snapshot format, the copyright lines, and Licences. Copy Diagnostics puts all of that and this machine's state on the clipboard, never a key, a chat or a source; Report a Problem opens the issues page |
| RetroStore | The store's Model I titles with their pictures, on the Media pane's second tab. One loads with a tap, or says why this machine cannot run it and offers to switch the machine |
| Sound | The cassette-port DAC, which is what every Model I game with sound uses |
| State | Quick save and restore |
| Debugger | The inspector's Debugger pane: registers, disassembly and a memory window, live while the machine runs |

Files open from a file manager as well as from the app: tapping a `.dsk` anywhere on the
device offers this app, and it goes into drive 0. Every format the app opens is offered, in
either case (`GAME.JV1` as well as `game.jv1`); a file manager that hands over an address with
no file name in it matches none of them, and Add a file… in the Media pane takes those. Only what a file manager hands over is taken,
a tape, a disk or a program behind a `content:` address; another app pointing the activity at a
`file:` path, or at anything else, is refused with a message, so it cannot have the app copy
its own private files into the library.

Files leave the app the same way they arrive, one at a time and only when asked. Each library
row has Share, which hands the file to an app you choose, Export…, which copies it to a place
you pick through the system's own save screen (a disk the machine has written to, with what it
wrote), and Delete, which will not take a disk or tape that is in a drive or deck. Shot hands
the picture to an app as it is taken; it is kept in the app as well.

## Where things are

The layout follows the desktop window's, after the RetroStack app Lectern.

- **The toolbar:**
  - the machine's switches, the speed, and what goes in and comes out;
  - at its right-hand end, More and Settings;
  - **More** holds every command, grouped as the desktop's menus (File, Machine, View, Help),
    each with its key. What does not fit on the bar is in it too.
- **The full-view button,** in the screen's top-left corner, puts the toolbar and the status bar
  away together and brings them back.
  - In full view the screen and the drawn keyboard reach every edge, and the system's own bars go
    too: the status and navigation bars hide, and a swipe in from an edge shows them for
    a moment.
  - While the status bar is away, its message and Undo show over the top of the screen, and a dot
    on the button says a message is waiting.
- **Settings** (the gear) has six pages: General, Machine, Display, Controls, Chat and About.
  - On a phone it is a list of pages. From 720 dp wide, the list is beside the page.
  - Each page says where its settings act: at once, at Save, or at Apply and Restart.
  - Each row has an ⓘ.
  - Machine is in the desktop's three parts (Model, Expansion and Drives), with its changes
    marked, and Apply and Revert.
  - A lamp opens the Machine part that sets it, Pad opens Controls, and the assembler's gear
    opens Chat.
- **The inspector** has three panes behind an icon switcher:
  - **Media:** the library and the RetroStore;
  - **Storage:** Write Back and Speaker, then the drives, the decks with the recorder, and the
    printer;
  - **Debugger.**

  It is a column beside the screen wherever the picture keeps most of its size with it there:
  every phone on its side, and every tablet. On a phone upright it is a half-height sheet. Media
  and Debug on the toolbar open it, and the drive and deck lamps open Storage.
- **A hardware keyboard** has the desktop's Windows and Linux keys, Ctrl standing for ⌘:
  - **F1**–**F4** set the speed, **F5** resets, and **F6**/**F7** save and restore the state;
  - **Ctrl+P** pauses, **Ctrl+E** shares a screenshot and **Ctrl+Shift+D** writes the disks back;
  - **Ctrl+1**, **Ctrl+2** and **Ctrl+4** open the panes, and **Ctrl+,** opens Settings;
  - **F12** opens the assembler;
  - **Ctrl+/** opens the Keyboard Reference, which lists them all.

Where each thing the app had before went:

| before | now |
|---|---|
| the settings sheet's machine, presets and Apply | Settings › Machine |
| the settings sheet's display switches, and sound | Settings › Display, Settings › General |
| the settings sheet's About and Copy diagnostics | Settings › About, and More's Help |
| the Pad sheet | Settings › Controls, which Pad opens |
| the chat's settings dialog | Settings › Chat, which the assembler's gear opens |
| the media sheet's library and RetroStore | the Media pane |
| the media sheet's drives, decks, recorder and printer | the Storage pane |
| the debugger sheet | the Debugger pane |
| More, for what did not fit on the bar | More, which now holds every command |

## What it asks of the device

**One permission: the internet,** for the RetroStore tab and the Chat tab, and nothing is
fetched until one of them is opened. The requests go over Android's own HTTP, since the Rust
library links no TLS. The store's carry nothing but what to list and which title to fetch.
Files arrive through the system document picker, which hands over one file rather than access
to storage, and everything is kept in the app's own sandbox.

**The chat sends your prompts, your source and what its tools read from the machine to the
provider you pick,** and to no one else; the settings say so beside the key. A key is checked
with its provider before it is kept, then sealed with a key of the Android Keystore that never
leaves it, in preferences that are left out of backups and device transfers. It is added to a
request on its way out, and never crosses into Rust. A request that carries one never follows
a redirect. Plain `http://` is allowed for one thing only: an Ollama server on your own
network, at the address you give.

Android 8.0 (API 26) and later, on `arm64-v8a`, `armeabi-v7a`, `x86_64` or `x86`.

---

## Building

### Once

```sh
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android i686-linux-android
cargo install cargo-ndk
```

an NDK installed through Android Studio's SDK Manager or `sdkmanager`, and a JDK 17 or newer.

**Nothing needs exporting.** The build knows where the SDK is — from `local.properties`'
`sdk.dir` or `$ANDROID_HOME` — and takes the newest NDK installed underneath it, so
`ANDROID_NDK_HOME` is honoured if set and worked out if not. It also runs the `cargo` that has
`cargo-ndk` *beside* it rather than the first one on the PATH, because a machine with two Cargo
homes otherwise fails with `no such subcommand: ndk`, which reads as a missing plugin and is
not one. Both paths are printed when the library is built, so a wrong NDK is visible rather
than inferred.

**A Homebrew JDK on macOS is keg-only.** `brew install openjdk@17` installs a working JDK and
deliberately does not symlink it, so `java`, `/usr/libexec/java_home` and Gradle all fail to
find it. `./test.sh` looks inside the keg and needs nothing from you; a bare `./gradlew` does
not, and wants either Homebrew's own one-line fix —

```sh
sudo ln -sfn /usr/local/opt/openjdk@17/libexec/openjdk.jdk \
             /Library/Java/JavaVirtualMachines/openjdk-17.jdk
```

— or `JAVA_HOME` set in your shell. Android Studio supplies its own JDK and needs neither.

### Then

The wrapper's jar is not committed — a binary that runs on every build is not something
anyone reviews, and the version and SHA-256 pinned in `gradle/wrapper/gradle-wrapper.properties`
are a stronger guarantee than committing it would be. Opening the project in Android
Studio creates it. Otherwise, with any Gradle on the path, give the wrapper task the pinned
version and sum, so it cannot write others into the properties:

```sh
gradle wrapper --gradle-version 8.11.1 \
    --gradle-distribution-sha256-sum f397b287023acdba1e9f6fc5ea72d22dd63669d59ed4a289a29b1a76eee151c6
git checkout gradle/wrapper/gradle-wrapper.properties   # the task drops its comments
git diff --exit-code gradle/wrapper/                     # nothing else changed
```

```sh
./gradlew assembleDebug        # or :app:installDebug onto a connected device
```

Gradle builds the Rust library first, through `cargo ndk`, and puts the result where
`jniLibs` expects it. If it says "No `cargo` with `cargo-ndk` beside it was found", or "No NDK
was found", the two commands above have not been run; it says which it looked for, and where.

**Build one architecture while developing.** The native half is a cycle-accurate Z80 whose
crates are optimised even in a debug build, so each ABI takes minutes; all four to install
on one device is four times the wait for no benefit:

```sh
./gradlew installDebug -Ptrs80.abis=x86_64      # an Intel Mac's emulator
./gradlew installDebug -Ptrs80.abis=arm64-v8a   # Apple silicon's emulator, or a phone
```

Narrowing applies to whatever task it is given, a release one included, so never pass it to
`bundleRelease` or `assembleRelease`: a bundle with an ABI missing installs fine and then
crashes on the devices it left out.

### On the emulator

Use the **host GPU**. With software rendering the guest's own `system_server` can spend
long enough over a frame to be killed for not responding, which looks like the app hanging
and is not:

```sh
emulator -avd <name> -gpu host
```

Any shape will do. The machine is 64 × 16 characters, so a phone is best on its side, where the
toolbar and the status bar fold away with the button in the screen's top-left corner. The drawn
keyboard covers the bottom of the screen rather than shrinking it; the **Keys** button on the
toolbar hides it.

### Testing

```sh
./test.sh                      # both of the below, in order
./test.sh --rust-only          # just the crate, for a quick loop
```

Or the two halves by hand:

```sh
cargo test -p trs80-mobile     # from the repository root: sandbox, frame, lamps, keyboard, audio
cd rust && cargo test          # the JNI surface itself
./gradlew testDebugUnitTest -Ptrs80.abis=x86_64   # the JNI contract, on the JVM, no device needed
```

`test.sh` runs all three. CI runs the first two (the shared crate with the root workspace,
the bridge in its `bridges` job), but the JVM tests run nowhere else, so `./test.sh` is what
checks the two languages against each other. They build the Rust library first, so they need
what Building needs, and the wrapper's jar; one ABI is enough for them.

Both run without a device. `cargo test` covers everything that decides what the app
*does*, because that is all in Rust; `./gradlew test` checks the boundary between the two
languages, which nothing else checks — see below.

---

## How it is put together

```
android/
  test.sh        everything in this folder that can be tested, tested
  rust/          A Rust library: the JNI surface over crates/trs80-mobile
    src/lib.rs       re-exports the shared half, and installs the panic logger
    src/jni_bridge.rs   type conversion, and nothing else
    tests/launcher_icon.rs   the launcher icon, written from the shared drawing
  app/           The Compose app
crates/trs80-mobile/   The portable half, shared with the iOS app
    src/emu/         every decision about what a control means, by subject
    src/frame.rs     video RAM to RGBA: phosphor, scanlines
    src/lamps.rs     the seven status lamps: presence, and activity
    src/keys.rs      the Model I keyboard, as data
    src/pad.rs       the game pad: its profiles, a controller's keys, and where the thumb is pointing
    src/syntax.rs    one line of source, classified and coloured for the editor
    src/audio.rs     a lock-free ring to the audio device
```

### The split, and why it is where it is

Everything that decides behaviour is in Rust, in `crates/trs80-mobile`'s `emu/`, and
everything in `jni_bridge.rs` is type conversion. That is not tidiness: it is what makes the port
testable. `cargo test` runs the sandbox rule, the frame cache, the lamp logic, the
keyboard layout and the audio ring on a development machine with no device and no NDK.
What is left to go wrong on a device is the conversion, which the compiler checks.

It is also what stops the two platforms drifting. The iOS app uses the same `emu/`, the
same files rather than a copy, behind a C ABI instead of a JNI one, so "what does the Reset
button do" has one answer. A change to the shared crate is a change to both apps: run both
`android/test.sh` and `ios/test.sh`.

### The one genuinely fragile seam

JNI resolves methods **by name, at the first call**. A method renamed on one side only is
an `UnsatisfiedLinkError` when somebody presses that button — possibly long after release.
A renumbered constant is worse: `nativeFile` would quietly eject a disk where it was asked
to insert a tape, with no error anywhere.

`NativeContractTest` reads the Rust source and compares: every `external fun` has an entry
point, every operation code matches, the frame buffer is the same size on both sides, and
the lamps are in the same order. It runs on the JVM, so it runs in a plain `./gradlew test`.

### Things that are decided in Rust on purpose

* **The keyboard layout, and its colours.** In `keys.rs`, so the drawn keyboard cannot
  invent a key the matrix does not have, and so both platforms show the same one. The table carries the row
  stagger, each cap's kind and the machine's own palette, so the app decides how a cap is
  *drawn* and nothing about what is on it or what colour it is.
* **The lamps.** Which lamp is lit, and whether it is flashing, is one table rather than
  two.
* **The game pad and a game controller.** In `pad.rs`:
  - what each control posts, a controller's "same as the pad" included;
  - the stick's dead zone and diagonals, and when a trigger counts as pressed;
  - the profiles, their names and their limits.

  The app sends where the thumb is and which control moved, and draws what comes back.
* **The chat.** `crates/trs80-chat` builds every request, reads every reply, runs the
  model's calls on the machine and keeps the transcript. The app carries the requests it is
  handed, adding the key only where a request names its header, and answers the model's reads
  and edits of the source, which Rust makes. So the conversation is the desktop's.
* **The machine's configuration, and the rules for changing it.** It crosses as the core's own
  serde JSON, so a field added to `MachineConfig` is carried through Apply and the saved
  machine with nothing to keep in step; a control for it is still a row on Settings' Machine
  page. Every control goes through `trs80_mobile::setup`, the desktop's own rules: ticking the
  controller fits a drive, 48K fits the Expansion Interface, and the page says what else moved. The
  doubler, the drives on the cable and their tracks, the printer's capture, how RAM fills at
  power-on and wide mode are all there.
* **The launcher icon.** `res/drawable/ic_launcher_foreground.xml` and
  `ic_launcher_monochrome.xml` are the drawing in `crates/trs80-icon`, the Model I every
  platform's icon is painted from, written out as vectors by `rust/tests/launcher_icon.rs`.
  That test fails when either file is anything else, so change the drawing rather than the
  XML, then rewrite them with `TRS80_WRITE_ICONS=1 cargo test` in `rust/`. The monochrome one
  is what a launcher tints when themed icons are on: the machine with its screen and keys cut
  out.

---

## Decisions worth knowing about

What both apps decide alike, the shape of a dot, the scanlines, the amber lamps, sound and
what Apply does, is in [crates/trs80-mobile/README.md](../crates/trs80-mobile/README.md#what-both-apps-decide-alike).
These are Android's own.

**The machine pauses when the app goes to the background,** and the disks are written back
at the same moment. Android kills a process that keeps a core busy off screen, and an
unflushed disk is the one kind of data loss this emulator can cause. Writing on
`onDestroy` would be too late: that callback is not guaranteed to run.

**Files are copied into the app's storage rather than opened where they lie.** A
`content://` grant does not survive a reboot, and a disk that cannot be written back after
one loses whatever was saved to it.

---

## When something goes wrong

Messages go to logcat under the tag `trs80`: `adb logcat -s trs80`, and `adb shell setprop
log.tag.trs80 DEBUG` for more. A key, a prompt, a request's body and a file's contents are never
logged. Settings' About block copies the diagnostics a report needs: the app's version, the
device and the machine. Paste them into the issue with what you did.

## Releasing

1. `./gradlew bundleRelease` produces `app/build/outputs/bundle/release/app-release.aab`.
2. Sign it with an upload key you keep outside this repository. `.gitignore` refuses
   `*.jks`, `*.keystore` and `keystore.properties` so that one cannot be committed by
   accident.
3. Keep, per version, `app/build/outputs/mapping/release/mapping.txt` and
   `app/build/outputs/native-debug-symbols/release/native-debug-symbols.zip`. The bundle
   carries both to the Play Console, which reads crashes with them; a crash reported any
   other way is read with the kept copy.
4. The Play Console needs a privacy policy URL even for an app that collects nothing.
   For the Data Safety form: no analytics and no identifiers. The RetroStore tab's requests
   carry nothing but what to list and which title to fetch. The Chat tab sends what the
   person types, their source and what the tools read from the machine to the provider they
   choose, which has to be declared as data shared with a third party at the user's request.
   Keys stay on the device.

The app carries Radio Shack's Level II ROM compiled in, which is what makes it a Model I
rather than a machine that looks like one; [NOTICE.md](../NOTICE.md) says whose it is. Check
the licence terms that apply to you before publishing it on Google Play.
