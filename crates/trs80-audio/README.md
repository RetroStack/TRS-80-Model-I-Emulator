# trs80-audio

Live audio output for the TRS-80 emulator, over cpal.

This crate exists so that no platform audio library is linked into `trs80-host`. The host
defines the `AudioSink` trait and does the resampling; everything CoreAudio-, WASAPI- or
ALSA-shaped is confined here. That is what keeps `cargo test --workspace` runnable on a
machine with no sound card, and what lets a server or a container build the whole agent
surface without a single audio development header.

The machine has no sound hardware at all, incidentally. Its only sound is games driving
the cassette DAC as a speaker, which is why playback is off by default and why capture
runs whether or not anything is listening.

## Using it

One function, and the caller decides what a failure means. From
`crates/trs80-cli/src/main.rs`:

```rust
match trs80_audio::open() {
    Ok(sink) => session.with(move |ctx| ctx.set_audio(Some(sink))),
    Err(e) => eprintln!("trs80: no audio ({e}); continuing silently"),
}
```

`open` returns an error rather than panicking when there is no device, so a headless or
CI run simply has no audio.

## What is in it

| | |
|---|---|
| `open` | opens the default output device and returns a boxed `trs80_host::AudioSink` |
| `CpalSink` | the sink itself; dropping it stops the stream |
| `AudioError` | `NoDevice`, `Config`, `Format`, `Build` or `Thread`: which stage of opening the device failed |

**A dedicated thread owns the stream.** `cpal::Stream` is not `Send` on every backend,
while the sink has to live on the emulator thread inside `Ctx`. So a thread named
`trs80-audio` creates the stream and parks; the two sides share only a ring buffer behind
an `Arc`, which is `Send` everywhere. The ring holds about 200 ms, an underrun fades the
last frame rather than writing zeros — a click is more audible than a fade — and a mono
signal is duplicated into every channel.

## How it is checked

```sh
cargo test -p trs80-audio --release
```

Three unit tests, all of them on the ring rather than on a device: that it holds what it
is given and no more, that an underrun fades instead of clicking, and that stereo gets
the same signal in both channels. Nothing here opens a sound card, so the tests run on a
machine that has none.

## Where it sits

Depends on `trs80-host` — for the `AudioSink` trait alone — and on `cpal`. Used by
`trs80-gui` and `trs80-cli`, in both cases behind an optional `audio` feature that is on
by default, so `--no-default-features` produces a binary that links nothing.

Not a workspace default member: a bare `cargo build` does not select it, though the CLI's
default features pull it in anyway. On Linux it needs ALSA development headers
(`libasound2-dev`); macOS and Windows need no system packages.

Part of [TRS-80 Model I](../../README.md).
