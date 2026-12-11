# trs80-host

Runs a TRS-80 Model I on its own thread, paced against wall-clock time.

`trs80-core` is a machine with no clock in it. This crate is the thread it runs on, the
mailbox that serialises everything done to it, and the pacer that decides when to sleep.
It is the only place in the workspace that reads a clock or sleeps at all; everything
below it deals in T-states.

A `Session` handle is `Clone`, and that is the whole answer to "one machine, two
front-ends": the window holds one clone, the agent interface holds another, and every
mutation travels through a single mailbox to a single thread. Determinism comes for free,
because there is exactly one place where state changes. Letting the GUI own the machine
instead was tempting and wrong — a live window resize on macOS blocks the event loop for
hundreds of milliseconds, which would freeze the emulated machine mid-tape-load.

## Using it

```rust
use trs80_core::{MachineConfig, Roms};
use trs80_host::{Session, Speed};

let session = Session::spawn(MachineConfig::base_16k(), Roms::embedded(), Speed::AUTHENTIC)
    .unwrap();
let gui = session.clone();                    // the window
let agent = session.clone();                  // the LLM interface
let pc = agent.with(|c| c.machine.cpu.pc);    // runs on the machine thread
```

`with` hands a closure to the machine thread and waits for its result; `post` is the
fire-and-forget form; `view()` is a lock-free read of the last published frame and never
blocks the machine at all.

## What is in it

| | |
|---|---|
| `Session` | the clonable handle: `spawn`, `spawn_with`, `with`, `post`, `run`, `view`, `set_speed`, `pause`, `reset`, `screen_text`, `take_events`, `shutdown` |
| `Ctx` | what the machine thread owns, and what a `with` closure gets: the `Machine`, the pacer, checkpoints, events, the tape decks, the drives, the serial endpoint, the printout, a count of events lost before anything read them, and the optional audio bridge |
| `MachineView` | the lock-free snapshot republished once per slice — video RAM and its version, cursor, `PC`, speed, measured MHz, cassette state, how much printout is held |
| `RunRequest` / `Pace` | what to run and how: a `StopSet`, a mandatory `max_cycles` so no request can wedge the thread, and whether to run at the configured speed or flat out |
| `Session::run_with` / `run_around` | setup and run in a single mailbox turn, which is the only way to close the window in which a free-running slice would execute first |
| `Session::spawn_with` | work done before the machine executes a single instruction, for things that have to be true at power-on. A disk is the case: the ROM probes the controller about 151,000 T-states in |
| `Speed` | `Paused`, `Ratio(f64)`, `Unthrottled`, plus `parse` for the forms a person types (`max`, `1x`, `0.25`) |
| `Pacer` | slice sizing and the sleeping. Slices are sized in *wall* time, so input latency stays about 8 ms at any speed |
| `TapeHost` / `TapeFormat` | the decks, the recorder, and reading and writing `.cas`/`.wav`/`.cpt` |
| `DiskHost` / `DriveState` | the four drives: reading an image, deciding what happens to what the machine writes, and putting it back |
| `RestartPlan` / `Lost` | what building a new machine is about to do to what is loaded: which disks and tapes can go back in, which writes are still unsaved, and what cannot come back and why |
| `SerialHost` / `Endpoint` | what the RS-232 card is plugged into — nothing, a loopback plug or a socket — and the transcript of what went over it |
| `PrinterHost` | everything the printer printed, copied out of the event stream as it passes, so other events cannot push a printout out; bounded at a megabyte, and says how many bytes it dropped off the front |
| `AudioSink` / `AudioBridge` | the trait a real device implements, and the integrating resampler in front of it |
| `MediaLibrary` / `media::place` | the folders playable media is looked for in, the one a new file goes to, and adding a file there without ever replacing a different one |
| `fetch` | a transfer through whatever the machine already has, curl, wget or PowerShell: `downloader()`, then `get` or `post`, each with a time limit and temporary files of its own; and `exchange`, a call to a web API that brings back its status and body whatever the status, with its headers on curl's standard input |
| `files` | `replace(path, bytes)`: a file written whole or not at all, through a sibling temp file made new (a link left there is never written through) and a rename, the temp file removed again if anything fails. `user_dir()`: this user's own folder for what is kept between runs, whichever folder the app was started in. `read_at_most(path, most)`: a whole file of at most `most` bytes, a larger one refused from its size before any of it is read, with the limits every loader uses (`DISK_MOST`, `TAPE_MOST`, `WAV_MOST`, `TEXT_MOST`) |
| `keychain` | a secret such as an API key kept in the system's own store, through a program it already has: `security` on macOS, `secret-tool` on Linux, the PasswordVault through Windows PowerShell 5.1. The secret goes in on standard input and never in an argument; `Keychain::system()` is `None` where there is no store |
| `diag` | what the program says about itself on stderr: `warn` always, `debug` only when `TRS80_LOG` is set (and then the line is built), `place` to strip a URL's query before it is logged; `build_commit` and `version`, the commit the build was made from when it named one (`TRS80_BUILD_COMMIT`) and the version with it as semver build metadata. Never stdout, never a header, body or key |
| `HostError` | a bad config, or a machine thread that has stopped |
| `Settings` / `settings` | what `trs80.toml` holds, and reading and writing it whole |
| `DosLibrary` / `dos` | where catalogued operating systems are looked for and kept: `--disk-dir`, `$TRS80_DISK_DIR`, then `./disks` |
| `screen`, `lamps`, `readout` | what the desktop window and both phones draw the same way: the screen's colours, the row of lamps and the register readout |
| `paste`, `restart`, `doctor` | text turned into keys at the ROM's pace, what a rebuilt machine keeps and loses, and `trs80 doctor`'s report |

The types these name are public too; `cargo doc -p trs80-host --open` lists every one.

Two behaviours are worth knowing before they surprise you. The pacer resyncs rather than
fast-forwards once it is more than 100 ms behind, so a closed laptop lid cannot race the
real-time clock and destroy a tape operation in flight. And a recording that overran the
capture window is refused outright rather than silently truncated — a tape that is
quietly missing its middle is the worst thing this subsystem could hand back.

`fetch` is how this project reaches the network without linking a TLS stack: it runs a program
the machine already has. A URL never goes into a command a shell reads; curl gets it after
`--url`, wget after `--`, and PowerShell from an environment variable. An `exchange` can carry an
API key, so only curl makes one: its headers arrive on standard input rather than as arguments
that `ps` would show, `-q` keeps `~/.curlrc` from turning on redirects or a trace, and an exchange
that carries a secret never follows a redirect.

## How it is checked

```sh
cargo test -p trs80-host --release
```

All of it is inline. The tests boot a session and inspect it from a second clone, assert
that authentic speed really is slow and that turbo restores the speed setting afterwards,
that a paused machine does not advance but still answers, and that commands are serviced
while a long run is in flight. One test runs the setup-and-run pairing 200 times: the
naive two-message version was measured atomic 200 times out of 200, and that
near-certainty is exactly what made relying on it a bad idea.

## Where it sits

Depends on `trs80-core`, `trs80-tape` and `trs80-disk`, plus `crossbeam-channel`, `arc-swap`,
`spin_sleep`, `serde`, `thiserror` and `toml`. It deliberately links no platform library:
`AudioSink` is defined here and implemented in `trs80-audio`, which is what keeps
`cargo test --workspace` runnable on a machine with no sound card.

Used by `trs80-agent`, `trs80-audio`, `trs80-chat`, `trs80-gui`, `trs80-http`, `trs80-mcp`,
`trs80-mobile` and `trs80-cli`.

Part of [TRS-80 Model I](../../README.md).
