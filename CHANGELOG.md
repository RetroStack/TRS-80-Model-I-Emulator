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

### Phase 2 — high priority

Every item ranked high in any dimension, most severe first, each bug fix test-first. Behaviour
changes here are fixes of what was broken or the completion of what was half built.

**Security**

- **Writes never follow a planted link.** Every file the program writes, the settings file and
  disk write-back included, goes through one link-safe replace: a new file renamed into place.
  The media library's "never replace" placing has its own fresh-file helper.
- **The agent's saves** replace a file whole (a hard-linked twin is left alone), say
  `replaced` rather than `wrote` when a file was there, and refuse a hidden name. Overwriting
  itself stays, because the chat and the RetroStack skills rely on it.
- **The browser view decides who is local by the peer's address,** not the `Host` header a
  client sends; `Host` must still name loopback, which is the DNS-rebinding defence.
- **The chat asks before sending anything to an Ollama off this machine** whose address came
  from a settings file: the settings open on that address, naming the host, and nothing is sent
  until Save. A confirmed address is remembered in the user's own folder.
- **The chat's files stay in a real folder** inside the media folder (a link is refused), and
  without a media folder in the user's own folder rather than the shared temporary directory.
- **Adding a file to a phone's library never replaces or deletes one:** a different file of
  the same name goes in as "name (2)", and the same file is used as it is.

**Lost work and wrong results**

- **Disks:** a saved disk takes the identity of what it holds, so a state file saved after a
  write-back keeps later writes; a DMK track with no address marks keeps its length across
  saves (it doubled each time, then failed); a JV3 disk of more than 2,901 sectors is written
  as the two blocks it is read as; putting a disk in over a modified one writes the old one back
  first, or refuses; Write Track formats a whole track at the density written, on a cylinder or
  side the image lacks, and the disk grows to it.
- **The machine:** maskable interrupts are taken between instructions, as on the chip, not only
  between 29,568-cycle slices. No timing test needed a new baseline.
- **The assembler:** a forward-referenced `EQU` assembles with its real value, and a symbol whose
  value changes between passes is an error; errors carry the token they are about, so the caret
  no longer depends on the message's wording.
- **The host:** pausing ends a run in progress (it used to creep on at full CPU) and the end of a
  turbo run keeps a speed chosen meanwhile; the recorder's Stop ends the take, so a later save
  writes only what was recorded; printer output is kept in a host transcript that other events
  cannot push out, and lost events are counted (`events dropped N` in the agent's reply).
- **The CLI:** every session ends through one path, so `trs80 serve` (now on Ctrl-C or SIGTERM,
  through the one new dependency, `ctrlc`), `asm --run`, `basic run`, `mcp --gui` and a failed
  `run` keep what `--save-disks`, `--record` and `--serial-log` ask; a disk no longer resets the
  machine's doubler; unticking the window's write-back is honoured at exit; status lines go to
  stderr when stdout carries data; a stale ROM path or bad value in a found `trs80.toml` is
  reported and passed over instead of stopping a bare `trs80`.
- **The agent:** hex with a non-ASCII character is refused instead of panicking; `call` with
  `sp` puts the machine's own SP back; the editor's Run wakes a halted processor; an address
  above FFFF is refused everywhere, in one wording, rather than wrapping.
- **The browser view** runs again (its script declared `send` twice, a SyntaxError), "Load and
  start" starts the program, and uploads are offered over an empty media list.
- **The desktop window:** Open… and quitting ask before replacing unsaved assembler source, and
  Cmd-Q keeps it to come back; a restart forgets disks and tapes it did not put back; keys held
  when focus leaves are let go; deck 1 is offered only with an Expansion Interface; a failed
  "Save settings now" says so; unknown settings values are reported.
- **The phones:** a saved machine the build refuses no longer crashes either app at launch (on
  iOS a double free); "Load and start" jumps to the program and returns at once instead of
  running ten emulated seconds at turbo; the Expansion Interface switch makes a machine the core
  accepts; the game pad is kept across a rebuild and a relaunch; Apply and presets write disks
  back and put disks and tapes back in (the restart plan moved from the window into
  `trs80-host`); a failure shows inside the sheet it happened in; program loads show the reply,
  not the agent's header; the library asks the host what a file is (a `.z80` was unusable, a
  `.bas` said "Load and start"); Android opens a handed-over file once rather than on every
  recreation, and names a picked file after the file, not its document id; an address typed
  into the iOS debugger cannot crash the app.

**Gaps filled**

- **`trs80 --version`** names the commit (from `TRS80_BUILD_COMMIT`, set by CI and the release
  builds), the features and the target; the MCP serverInfo carries the commit as semver build
  metadata.
- **The desktop window shows what the printer printed,** on the Storage tab, with Save… and
  Clear; the printer lamp opens it and counts the bytes.
- **New and Save as in the assemblers:** New on the desktop; New, Save as and an Origin field on
  both phones, which also ask for a name rather than overwrite `src/program.asm`. The phones take
  the default origin and the template from Rust.
- **Asking before throwing work away:** disk Discard, and the chat's Clear (which says that Undo
  AI edit goes with it) and Forget key, on every surface.
- **Load guidance from the tape itself:** CLOAD for a BASIC tape, SYSTEM and its name for machine
  code, on the desktop, the browser view, both phones and in the agent's reply; F5 is offered
  for a disk in drive 0 only.
- **The phones fit a phone:** the toolbar gives the speed slider way to a menu, then moves the
  least-used actions into More, dropping nothing; the drawn keyboard's caps are sized from the
  height there is, and whether it is out is remembered (a phone on its side starts with it
  away).
- **Files leave the Android app:** Share, Export… and Delete on library rows, through a
  FileProvider over the app's own folders, and Shot hands the picture to an app on both phones.

**Documentation that said something false**

- The MCP `trs80_file` schema shows kind `media` and every typed key a reply carries (the
  schema budget test moves from 6,350 to 6,600 characters, deliberately); the agent guide lists
  every word the header can carry; the README's commands parse (a new test feeds them all
  through the parser), it says when disk writes reach the file and when they are dropped, it
  names the phone apps and their bridges, and the ROM READMEs say CLOAD hangs on Level II v1.0
  to v1.2.

**Not done as the cards had it**

- The audit's "refuse every existing target without `force`" for agent saves (SEC-04): overwriting
  stays, and is now reported (decision 3).
- UI-02's question before a mobile preset or Apply: with write-back and remounting in place, there
  is nothing left that a question could save.
- UI-30's "Replace" choice when re-adding a file to a phone's library: keeping both is the only
  answer that cannot lose a write.
- The plan's re-baselining of timing tests after the interrupt fix (BUG-18): none was needed.
- Keeping Undo AI edit across Clear (UI-18) would change the chat's behaviour; the question says
  it goes instead.
- `--version`'s string is not yet passed to the window; the About group (SUP-13, Phase 4) will
  take it.
- The JVM tests build their media table directly, because `org.json` is a stub there; parsing
  is covered on iOS.

**To check on a device:** the toolbar and keyboard on a phone on its side and upright; the
keyboard toggle surviving a relaunch; Share, Export and Delete, and Shot's share sheet; a file
opened from Files surviving a font-size change on Android; Apply over a written disk.
