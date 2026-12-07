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
| `pad` | the two-handed game pad over the screen: its mapping, kept as JSON and repaired when read, and the stick geometry that turns a thumb into matrix keys |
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

## Where it sits

Depends on `trs80-core`, `trs80-host`, `trs80-asm`, `trs80-agent` (loading a program, the
editor, snapshots), `trs80-chat` and `trs80-retrostore`. Used by the two bridge crates, `trs80-android` and `trs80-ios`.

Part of [TRS-80 Model I](../../README.md).
