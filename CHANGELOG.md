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
