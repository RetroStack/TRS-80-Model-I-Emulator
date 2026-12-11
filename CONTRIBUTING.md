# Contributing

The conventions of this repository that no compiler checks. It is short on purpose: a rule is
here because the code had drifted without it.

## Messages

Every string a person or a language model reads: errors, refusals, status lines, tooltips, help
text, what a tool call answers.

### Shape

- An error, a refusal or a status line is a lowercase fragment with no full stop:
  `unknown preset "nonsense"; use one of base-4k, base-16k, …`.
- Text that stands on its own in a window is a sentence, with a capital and a full stop: a hint
  under a field, a paragraph in a sheet, a note in the chat.
- A message about a value quotes the value. A message about a file names the file. A message
  about a drive, a deck or an endpoint says which one.
- A refusal says what would have been accepted, as `unknown <thing> "<given>"; use one of …`.
  The list comes from the table the parser itself reads (`pick()` in the CLI, `Speed::ACCEPTS`,
  an enum's `ALL`), never from a second copy typed into the message.
- A message describes the condition that raised it. If one sentence is raised from two places,
  it has to be true in both.
- An error is printed once. A wrapper that adds context does not repeat its cause's text, and a
  caller does not print what it also returns.

### Who is reading

- A person never sees words meant for a model. The agent's reply header (`ok t=… v=…`) and the
  names of tool arguments (`type:true`, `checkpoint`) stay on the agent surface. A front end
  that shows an agent error to a person rewords it or strips those parts.
- A Rust `Debug` rendering is not a message. `Sp`, `AfAlt` and `MachineEvent { … }` are type
  names, and the person reading has no use for them.

### Characters

- A dash between clauses is ` — `, not ` - `.
- An ellipsis is `…`, one character, not three full stops.
- Text a window draws carries no Markdown. egui and both phones print a backtick as a backtick,
  so a flag in a tooltip is written `--save-disks` without them.
- Anything the desktop window draws must exist in its proportional font. The test
  `every_glyph_the_window_draws_exists_in_the_font` in `crates/trs80-gui` checks every string
  literal in the crates that feed the window, and fails on a character that would render as a
  box.

### Numbers

- In a readout (a register line, a listing, a memory dump) hexadecimal is bare, upper case and
  fixed width: `7D00` for an address, `3E` for a byte.
- In a sentence it is written `0x7D00`, with the same width and case, so that `5000` in an error
  is never taken for a decimal number.
- Lines and columns are counted from 1.

### Where it goes

- On the command line a result goes to stdout and everything said about it goes to stderr. A
  warning starts `trs80: `.
- `trs80 mcp` owns stdout for the protocol. Nothing else may be written there.

### Text that is a contract

Two renderings are read by agents as a format, not as prose. Changing either is a change to the
tool contract and needs the agent guide and a changelog line:

- `Registers::text`, in `crates/trs80-core/src/regs.rs`
- `tone::describe`, in `crates/trs80-tape/src/tone.rs`

### Tests that pin wording

Several hundred assertions check a message by a piece of its text, mostly as
`assert!(text.contains("…"))`. That is deliberate: the wording is part of what a caller sees.
A commit that rewords a message changes the assertions it breaks in the same commit, and its
message lists them. They are concentrated here:

| Surface | Where the assertions are |
|---|---|
| Agent | `crates/trs80-agent/tests/tooling.rs`, and the test modules in `src/lib.rs`, `src/asm/tests.rs` and `src/asm/breaks/tests.rs` |
| MCP | the test module in `crates/trs80-mcp/src/lib.rs` |
| Chat | `crates/trs80-chat/src/chat/tests.rs`, and the test module in `src/chat/settings.rs` |
| Command line | `crates/trs80-cli/tests/` |
| Assembler | the test modules in `crates/trs80-asm/src/lib.rs` and `src/out.rs` |
| Desktop window | the test modules in `crates/trs80-gui/src/`, and `settings/tabs.snapshot`, which holds the setup window's text whole |
| Phones | the test modules in `crates/trs80-mobile/src/emu/tests.rs` and `ios/rust/src/ffi.rs`, and the contract tests in each app |

After a rewording, run the workspace's tests and both `android/test.sh` and `ios/test.sh`: the
two bridge crates are outside the workspace and carry their own copies of some of this text.

## Where code and tests go

- A module with submodules is a folder with a `mod.rs` in it: `settings/mod.rs` beside
  `settings/setup.rs`, never `settings.rs` beside a `settings/` folder. One spelling, so a
  file is found where its siblings are.
- A file's tests are a `#[cfg(test)] mod tests` at the end of that file, after all of its
  code and never between two items.
- When that module passes about 300 lines it becomes a file of its own beside the code,
  `tests.rs` in the same folder, declared `#[cfg(test)] mod tests;`.
- A test sits with the code it tests. A test of `MachineConfig` belongs in `config.rs`,
  whichever file first needed it.
- A test that drives more than one crate, or the `trs80` binary, goes in the crate's `tests/`
  folder, with what several of them share in `tests/common/mod.rs`.
- A commit that moves code changes nothing else, and moves about 450 lines at most: a moved
  line shows twice in a diff, once leaving and once arriving. A test keeps its name when it
  moves, and `cargo test -p <crate> -- --list` before and after is the check.
- A new source file in `trs80-gui`, `trs80-chat` or `trs80-retrostore` is added to
  `GLYPH_SOURCES` in `crates/trs80-gui/src/lib.rs`. `the_glyph_test_reads_every_source_file`
  fails until it is.
- The phones keep one file map: `Store` and `Chat` decode, `ChatCarry` carries, `StoreModel`,
  `ChatModel` and `EditorModel` hold the state, and `StoreTab` and `ChatTab` draw. A model is a
  `Model` on both platforms.
- On iOS a view is a `View` when it is a whole part of the window, the way `ScreenView`,
  `KeyboardView`, `ToolbarView`, `StatusBarView`, `EditorView` and `GamePadView` are, or when it
  draws a model of the same name, so the two names differ: `StickView` draws a `Pad.Stick`. A
  view inside one of those is named for what it is, with no suffix: `MediaSheet`, `MemoryPane`,
  `StoreTab`, `LibraryRow`, `SpeedChip`.

## Where an explanation lives

- **Once.** A crate's README holds the detail of what that crate does; the root README says it
  in a line and links there. Two copies of a paragraph drift apart, and a reader finds
  whichever is wrong.
- **The two phone READMEs mirror each other** section for section, and differ only where the
  platforms do. What both apps decide alike is in
  [crates/trs80-mobile/README.md](crates/trs80-mobile/README.md), and each links there.
- **Help text is the exception.** `--help`, the MCP instructions and the agent's guide are read
  where no README is, so they repeat what they need.
- **Prose is British:** tokenise, colour, behaviour. A name keeps its own spelling: the
  subcommands are `basic tokenize` and `basic detokenize`, and the functions behind them
  `tokenize` and `detokenize`.

## Checking a change

What CI runs, in the order it runs it (`.github/workflows/ci.yml`):

```sh
cargo fmt --all --check
sh scripts/check-lockfiles.sh
cargo check -p trs80-core --locked --no-default-features
cargo clippy --workspace --all-targets --release --locked -- -D warnings
cargo clippy --all-targets --release --locked --no-default-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked --document-private-items
cargo test --workspace --release --locked --no-fail-fast
cargo test --release --locked --no-default-features --no-fail-fast
```

- **The oldest Rust it builds with is 1.85.** CI builds the headless binary with it:
  `RUSTUP_TOOLCHAIN=1.85 cargo build --release --locked --no-default-features`.
- **The phones' bridges sit outside the workspace.** CI lints and tests each with
  `--manifest-path`. A change to a crate they use, `trs80-mobile` above all, is also run
  through `android/test.sh` and `ios/test.sh`, which test the apps against it; CI cannot run
  the apps.
- **What some tests read from the environment:**

  | | |
  |---|---|
  | `Z80_STRICT=1` | a missing set of SingleStepTests vectors fails instead of skipping; CI sets it |
  | `Z80_TESTS=cb,dd` | run only the vector files with those prefixes |
  | `TRS80_TEST_DISKS=<dir>` | the real-disk tests in `trs80-core` and `trs80-disk` read every image there; without it they skip |
  | `TRS80_WRITE_ICONS=1` | the icon tests write the app icons instead of comparing them |

  The vectors are fetched as the README's Tests section says, at the commit `SST_COMMIT` in
  `ci.yml` names.

## Releasing

A release is a tag, `v` and the version: `v0.2.0`. Pushing it runs
`.github/workflows/release.yml`, which builds every archive, writes `SHA256SUMS` and an
attestation, and publishes the release once all of it is in place.

Before tagging, the version is written in six places, and the workflow refuses a tag that
any of them disagrees with:
- `version` in `Cargo.toml`, `android/rust/Cargo.toml` and `ios/rust/Cargo.toml`;
- `versionName` in `android/app/build.gradle.kts`;
- every `MARKETING_VERSION` in `ios/TRS80.xcodeproj/project.pbxproj`.

The phones' build numbers, Android's `versionCode` beside `versionName` and iOS's
`CURRENT_PROJECT_VERSION` beside `MARKETING_VERSION`, are not checked. A store needs each
upload's to be higher than the last.

The entry for the release goes at the top of `CHANGELOG.md`, headed
`## <version> - <day month year> - <title>`.
