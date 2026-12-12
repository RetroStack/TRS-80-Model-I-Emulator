# trs80-mobile

The portable half of the Android and iOS apps: everything the phone apps decide, as ordinary
Rust with no platform in it.

Each app has a bridge crate, [`android/rust`](../../android/rust) and
[`ios/rust`](../../ios/rust). A bridge converts types at its platform's boundary (JNI on
Android, a C ABI on iOS) and nothing else, and re-exports this crate's modules, so the code on
either side of the boundary reads the same on both phones. What the app does is decided here,
once, and drawn by Kotlin and Swift.

This crate used to be two copies, one in each bridge, kept in step by hand. Each bridge is its
own Cargo workspace, so CI built neither copy. Here it is a member of the root workspace, and
`cargo test` builds and tests it with everything else, on a machine with no phone toolchain.

## What is in it

| | |
|---|---|
| `keys` | the Model I keyboard as data: every matrix position, the layout an app draws, its families and shades, and which control is holding a key down |
| `lamps` | the status row: which of the seven lamps is lit, at what level, and which is flashing with activity |
| `pad` | the two-handed game pad over the screen and any game controller: up to six labelled buttons, a controller's 24 controls each bound to the pad's own, nothing or a key, and named profiles of all of it, kept as JSON and repaired when read; and the stick geometry and axis thresholds that turn a thumb or a stick into matrix keys |
| `syntax` | one line of assembly as coloured runs, from the assembler's own reading of each word, flat so it can cross JNI and a C ABI |
| `frame` | the screen as RGBA bytes: the phosphor colour, the scanline gaps and the cache that skips a frame nothing changed |
| `audio` | the lock-free ring between the machine thread and the platform's real-time audio callback, and the port the audio thread pulls from without touching the machine |
| `panics` | the sentence both phones say when the emulator panics inside a call, and the hook that keeps the panic's thread, place and message, from any thread, for the app's log |
| `abi` | the numbers the apps pass across both bindings (file operations, readouts, chat actions, why a request got no answer) and the one table each dispatches through, with the rule for a machine handed over and the order of the per-frame status; the apps' contract tests read the numbers here |
| `emu` | `Emu`, the whole app as one object with a plain-Rust surface: the machine and its session, media and the library, the editor and debugger, the RetroStore, the chat and the game pad, every decision a button stands for, and every message the app shows |

## How it is checked

```sh
cargo test -p trs80-mobile
./android/test.sh   # the Android bridge and app, against this crate
./ios/test.sh       # the iOS bridge and app, against this crate
```

The apps' contract tests (`NativeContractTest.kt`, `NativeContractTests.swift`) read this
crate's source by path, and check that the numbers and names each app keeps match it.

## What both apps decide alike

**A dot is half as wide as it is tall.** The machine draws 384 active dots inside a
112-character line and 192 scanlines inside a 264-line frame, so the lit area is about 57%
of the width and 73% of the height of a 4 : 3 tube. Square pixels stretch everything
horizontally — which is what most screenshots of this machine on the internet do, and why
the letters look wrong in them.

The width the apps draw a dot at is the core's `PIXEL_ASPECT`.

**Scanlines are half a dot tall.** At one output row per emulated dot the dimming could only
darken whole rows, which at four screen pixels per dot is a four-pixel bar under every
four-pixel dot: half the picture, in stripes. So the texture is twice as tall as the machine's
screen, and the lower half of each dot is dimmed.

**Activity is amber, not yellow.** A drive light is yellow, and pure yellow measures 1.01 : 1
against a light background: invisible, not merely weak. The row is held to the 3 : 1 floor for
a graphic carrying meaning with no words beside it.

**Sound is off until it is switched on, and stays as it was left.** The sound lamp is the
switch, as well as the one in Settings. "Why can I not hear anything" is a real question, and
the answer is visible on the status bar rather than buried in a sheet.

**Applying a machine change is a power cycle,** and the sheet says so. A Model I sizes its
memory once, at power-on; pretending a running machine could gain RAM would be a lie with
consequences.

**A saved machine that this build refuses is dropped, not fatal.** If a preset is renamed or
a configuration comes from a newer version, the app says why and forgets it, so the next
launch is a working machine rather than the same failure for ever.

Each app's README has the decisions that are its platform's own: when it pauses, where files
are kept, and on iOS the kind of audio session.

## Where it sits

Depends on `trs80-core`, `trs80-host`, `trs80-asm`, `trs80-agent` (loading a program, the
editor, snapshots), `trs80-chat` and `trs80-retrostore`. Used by the two bridge crates, `trs80-android` and `trs80-ios`.

Part of [TRS-80 Model I](../../README.md).
