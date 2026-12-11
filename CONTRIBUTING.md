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
