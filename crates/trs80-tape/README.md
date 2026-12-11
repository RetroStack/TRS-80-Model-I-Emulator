# trs80-tape

TRS-80 cassette codecs: pulse timelines, CAS/CPT/WAV containers, and tape file framing.

The machine can perceive exactly one thing about a tape: the instants at which the read
circuit's one-shot fires. So everything a container carries — packed bits in a `.CAS`,
DAC codes in a `.CPT`, PCM samples in a `.WAV` — is reduced to a single `Pulses` timeline
before it reaches the emulator. One detector, three sources, rather than three subtly
different decoders.

`no_std` here is not a portability aspiration either. Integer arithmetic throughout makes
the WAV decoder **bit-exactly reproducible**, so "this recording decodes to these
1,247,993 pulses" is a testable assertion rather than something that drifts with the
host's floating point. Callers hand in bytes; opening files is the host's business.

## Using it

```rust
use trs80_tape::{cas_to_pulses, file, pulses_to_cas, Geometry, LEADER_LEN};

let cas = file::basic_tape(b'A', &[0x00, 0x1A, 0x2B, 0x00, 0x00, 0x00]);
let pulses = cas_to_pulses(&cas, Geometry::BAUD_500, 100_000);
let (back, report) = pulses_to_cas(&pulses, Geometry::BAUD_500);

assert_eq!(&back[..], &cas[LEADER_LEN..]);   // decoding starts at the sync byte
assert!(report.dropouts.is_empty());
assert!(report.baud.abs_diff(500) < 20);
```

## What is in it

| | |
|---|---|
| `Pulses` | the tape as pulse instants, in T-states. Everything reduces to this |
| `Geometry` | the bit-cell timings: `BAUD_500` for Level II, `BAUD_250` for Level I, and `nearest` for a recording that is off-speed |
| `Bits` | packed bits either way, plus the bit-aligned `find_sync` the ROM itself does |
| `Report` | what a decode saw: pulse and bit counts, the measured baud, and any dropouts |
| `cas_to_pulses` / `pulses_to_cas` | `.CAS` — packed bits, no header, no magic |
| `cpt_to_pulses` / `pulses_to_cpt` | `.CPT` — xtrs's cassette pulse train: a DAC code and a microsecond delta per step |
| `wav_to_pulses` / `pulses_to_wav` | `.WAV` — read liberally (8/16/24/32-bit integer, 32- and 64-bit float, A-law and µ-law, extensible, mono or stereo, any rate), written narrowly (8-bit mono at 11,025 Hz, which is what xtrs accepts) |
| `parse_tape` / `basic_tape` / `system_tape` / `level1_tape` | the framing above the bits: a BASIC tape's `D3 D3 D3` and one name byte, a SYSTEM tape's `55` records and additive checksum, and Level I's own frame, an address header, the bytes and a negated sum, read off its ROM |
| `segment` / `describe` | what a tape *sounded* like, as a few lines of tones with pitch and duration — because an agent cannot listen to a waveform |
| `TapeFile` / `SystemRecord` | what `parse_tape` found: a BASIC, SYSTEM or Level I tape, and a SYSTEM tape's records |
| `Format` / `Decoded` | which of the three containers a file is, with one way into and out of each, and what reading one found |
| `TapeError` / `WavError` | why a tape could not be read or written |
| `CPU_HZ`, `LEVEL_MV`, `LEADER_BYTE`, `LEADER_LEN`, `LEADER_LEN_LEVEL1`, `SYNC_BYTE`, `LEAD_IN` | the clock, the cassette port's voltages, and the leader and sync every tape opens with |

The types these name are public too; `cargo doc -p trs80-tape --open` lists every one.

Several published descriptions of this format are wrong and the code says so where it
matters. The encoding is a clock/data pulse train of roughly 256 µs spikes, not FSK and
not tone pairs. A leader is **255** bytes, not the 256 every document claims — the ROM's
loop is `LD B,0FFh` with the `XOR A` outside it. A BASIC tape carries one filename byte,
not a padded name, and no block structure at all.

## How it is checked

```sh
cargo test -p trs80-tape --release
cargo test -p trs80-core --release --test cassette
```

The unit tests here cover each container and the framing, including truncated leaders and
non-byte-aligned sync. The claim that actually matters is checked next door:
`crates/trs80-core/tests/cassette.rs` captures what the ROM's own write routine puts on
port `FF`, decodes it with this crate and compares byte for byte, then hands a
synthesised tape back and `CLOAD`s it. Every constant in `Geometry` was *measured* that
way rather than derived from T-state tables, and that test keeps the measurement honest.

## Where it sits

No dependencies. Used by `trs80-host` (the decks and the recorder), `trs80-agent`,
`trs80-retrostore` and `trs80-cli` (`trs80 tape`), and by `trs80-core`, `trs80-gui` and
`trs80-mobile` as a dev-dependency only — the codecs
know nothing about the machine, which is what lets the machine's tests point them at the
ROM and compare.

Part of [TRS-80 Model I](../../README.md).
