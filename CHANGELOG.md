# Changelog

One entry per piece of planned work, newest first, headed
`## <version> - <day month year> - <title>`. The revision moves for additions and fixes, the
minor version for a change that breaks something a script or an agent relies on, the major
version for a rewrite.

## 0.2.0 - 21 November 2026 - Sweep at bc72d53

A sweep of the whole repository as it stood at `bc72d53`: dead code, documentation, messages,
duplication, structure, bugs, logging, usability, inconsistencies, supportability, half-built
features and security. It is the first since the sweep at `3c66587`, and the first to cover the
Android and iOS apps, the chat, the assembler editor and the saved settings.

No feature is removed. Behaviour changes only where something was broken or half built, and each
such change is listed below under the phase it landed in.

The version is 0.2.0 because some of the fixes change what a script or an agent can observe.
`Cargo.toml` moves to 0.2.0 with the last commit of the sweep; until then a binary still reports
0.1.0.

This entry grows as each phase lands.

### Phase 0 — foundations

Nothing here changes what the emulator does. It makes the checks honest before anything else is
changed.

- **CI can pass again.** The Intel Mac job named `macos-13`, an image GitHub has retired, so it
  never started; it runs on `macos-15-intel`, and so does the Intel release build, without which
  no release could be published. Four tests failed on Windows: the file tool's sandbox now
  refuses any rooted path there, including `/etc/passwd` and `C:name`, which `is_absolute()`
  let through to a later check; one test escapes a Windows path inside JSON; one that relied on
  an empty `PATH` is not built on Windows, where that hides nothing. Eight doc links that
  rustdoc refused are fixed.
- **The two mobile bridge crates are in CI.** They are workspaces of their own, so nothing on
  GitHub had compiled them. A new job formats, lints, tests and documents each, and the audit
  covers all three lockfiles. Every build of a bridge passes `--locked`. Both test scripts take
  `--strict` (and honour `CI`), so a missing toolchain is a failure rather than a pass with a
  note. A successful Gradle build prints its Rust warnings, the bridges build with the root's
  development profiles, and `./gradlew assemble` puts release Rust in the release APK.
- **Tests that could not fail now can.** The snapshot golden writes the drive-select latch it
  described; the HTTP echo test parses the reply instead of looking for text no reply contains;
  the glyph scanner follows a string across lines and through raw strings, has a test of its
  own, and reads every source file of the three crates the window draws from, with a test that
  fails when a file is missing from its list.
- **Two conventions written down,** in a new `CONTRIBUTING.md`: how messages are worded and
  where the tests that pin them are, and where a module and its tests go. Five exceptions to
  the second were moved, with no change to any test.
- rustdoc also checks links on private items, in the workspace and both bridges; four were dead.

### Phase 1 — enabling restructures

Mostly mechanical, to make later phases cheaper. Two additions are labelled below.

- **The phones share one crate.** The half of each phone bridge that decides what the app does
  (the emulator object, the keyboard, the game pad, the lamps, the screen, the audio ring and the
  editor's colouring) was two copies, about 5,500 lines each, kept in step by hand. It is now
  `crates/trs80-mobile`, a member of the root workspace, so `cargo test` and CI test it. The
  bridges re-export it and keep only their boundary code. Both test scripts run it, and both
  READMEs show where it is.
- **The window's crate publishes only `run`.** `trs80-gui`'s modules and `App` are private, so
  the compiler can see dead code in it. `App`'s members carry `pub(crate)` exactly when another
  file uses them. `trs80-chat`'s internal modules are crate-private too.
- **Feature: a character generator from a file.** Setup's Video tab offers "From file…" for
  both generators. The model could already hold such a source and the settings file could name
  one, but nothing could choose it. A generator named that way used to restart with the old
  glyphs and no error. The file is now read and size-checked, and a wrong one is refused by
  name.
- **The window's tests share one kit:** one way to build a window over a real machine, one
  scratch folder, one status reader and one walk of the accessibility tree, in place of eight,
  three, two and six copies.
- **One `png`, and lockfiles that agree.** The workspace moves to `png` 0.18, the version
  `image` uses, so the root build stops compiling two copies. Both bridges' lockfiles are pinned
  to the versions the root workspace is tested with. A new `scripts/check-lockfiles.sh`, run by
  CI, fails when they drift. Each bridge now depends only on what it calls itself.
- **Feature: `TRS80_LOG`.** Set it and every MCP request, browser-view request, download or web
  API call and serial connection is named on stderr, with its status and time. stdout is
  untouched, and no header, body, key, query string, password or control character a peer sent
  reaches the log.
- **The phone apps log.** Every failure an app shows is also a warning in logcat (tag `trs80`)
  or the unified log (subsystem `org.retrostack.trs80`), on Android with the exception that
  caused it. `adb shell setprop log.tag.trs80 DEBUG` also raises the Rust side's level there,
  and a Rust panic names its thread.
