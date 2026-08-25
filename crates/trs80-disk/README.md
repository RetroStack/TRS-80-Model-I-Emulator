# trs80-disk

TRS-80 floppy disk images: the byte stream a head reads, address marks, and the
JV1/JV3/DMK containers.

A floppy controller does not see sectors. It sees a continuous stream of bytes coming off
a spinning surface — gaps, an ID address mark, four ID bytes, a CRC, more gap, a data
address mark, the data, another CRC — and it hunts through that stream for the one it was
asked for. So `Track` is that stream plus an index of where the marks are, and every
container reduces to it: `.dmk` because that is already what it stores, `.jv1` and `.jv3`
by synthesising the gaps and CRCs their sector-oriented layouts leave out.

That is more work than a sector lookup table and it buys the things a table cannot say:
deliberately bad CRCs, two sectors with the same number, an ID field that lies about its
own track, mixed density on one track, and `Read Track` and `Write Track` behaving the way
the chip does.

`no_std`, and it knows nothing about the emulated machine — `trs80-core` depends on this
crate, never the other way. Unlike `trs80-tape` it does carry `serde`, because the
machine's copy-on-write overlay is made of these types and has to survive a snapshot.

## Using it

```rust
use trs80_disk::{jv1, Density};

let img = jv1::parse(&bytes)?;                  // 35 tracks, synthesised in full
let track = img.track(0, 0).unwrap();
let found = track.find(0, 0, None, Density::Single).unwrap();

assert!(!found.id_crc_error);
assert_eq!(found.id.len(), 256);
assert_eq!(track.read_sector_data(&found).unwrap().len(), 256);
```

## What is in it

| | |
|---|---|
| `Track` | one revolution of one side: every byte, plus where the address marks are |
| `Idam` | an address mark's offset and its density — per sector, because a double-density TRSDOS disk keeps track 0 in FM so the boot ROM can read it |
| `FoundSector` | what a search turned up: the ID field, whether its CRC checks out, and where the data mark is |
| `Dam` | the data address mark, in the three encodings that are secretly one number |
| `crc16` | CRC-16/CCITT, the one every WD controller uses |
| `Layout` / `format_track` | standard geometries, and how to write a blank track |
| `jv1` | 256-byte sectors and nothing else: one side, single density, ten a track |

## The `Dam` identity

The same two-bit number turns up in three places, so one type serves all of them:

| mark | FD1771 status 6:5 | JV3 `DAM` field |
|---|---|---|
| `FB` normal | `00` | `00` |
| `FA` TRSDOS directory | `20` | `20` |
| `F9` | `40` | `40` |
| `F8` deleted | `60` | `60` |

That is not a coincidence — JV3 was designed to store the status bits directly. Keeping
them one enum is what stops the three encodings drifting apart. The FD1791 is the odd one
out: it has a single record-type bit rather than two, and cannot write `FA` or `F9` at all.

## How it is checked

The gap sizes are **measured, not specified**. The IBM documents describe a family of
layouts; the constants here were read off two real disks, and the tests assert against
what those disks actually contain:

- a TRSDOS 2.3 single-density image — gap 1 is 20 bytes, the sector pitch is 302, the data
  mark sits 24 bytes after the `FE`, and every sector of track 17 carries `FA`;
- a TRSDOS 2.7 double-density image — gap 1 is 43 bytes and the pitch is 338.

Two real ID fields are checked into `track.rs` with their own CRCs, so a wrong polynomial
or seed fails immediately rather than at the point someone tries to boot.

Beyond that: byte-exact round trips through each container, sectors placed by ID rather
than by position so a track's interleave cannot leak into a file, a corrupted data field
that still delivers its bytes while reporting the error, duplicate sector numbers both
findable in the order the head meets them, and a truncation sweep — every prefix of an
image is either a valid shorter image or a named error, never a panic.
