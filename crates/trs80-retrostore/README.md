# trs80-retrostore

The RetroStore's catalogue of TRS-80 software, as this emulator uses it: what the store holds
for the Model I, and what it takes to load a title.

The store (<https://retrostore.org>) keeps games and applications for several TRS-80 models,
with screenshots and the files each comes as. Its API answers anyone, with no key: each call
is a POST of a protobuf message to `https://retrostore.org/api/<call>`, and each reply is
another. This crate writes the calls and reads the replies, and moves no bytes itself. A front
end fetches however it can and hands the reply back, so every front end lists the same titles
and decides the same things about them.

## Using it

```rust
use trs80_retrostore::{catalogue, Request};

let request = Request::catalogue();      // POST request.body to request.url
let reply: Vec<u8> = fetch(&request);    // however the front end moves bytes
let titles = catalogue(&reply).unwrap(); // the Model I titles, by name
for title in &titles {
    let picture = title.thumbnail();     // a URL to GET, when it can be trusted
}
```

## What is in it

| | |
|---|---|
| `Request` | a call to make: `catalogue()`, `refs(id)` or `files(id, kind)`. A URL and, for a POST, a body |
| `catalogue` | the titles in a `listApps` reply: Model I only, in the store's order, which is by name |
| `refs` / `files` | what a title comes as and how big each file is, and the files themselves |
| `Title` | id, name, version, description, author, year and screenshots, with `thumbnail()` |
| `Kind` | disk, cassette, `/CMD` program or BASIC: the store's `MediaType` |
| `StoreError` | the store said no, with its reason, or the reply could not be read |
| `choose` | which file loads a title: its `/CMD` program if it has one, otherwise its first disk |
| `needs` | what that file needs, read off its bytes: the RAM a program loads into, or what a disk's system wants |
| `judge` | `Ready` with the `Action` to take (`Run` or `Boot`), `Blocked` with the reason and a `Switch`, or `Never` |
| `Switch` | the change to the machine that would let it load, with `label()` and `apply(&config)` |
| `file_name` | what the file is called in the library: the title, safe as a file name on every system |

The protobuf reading is the crate's own, about a hundred lines: a varint and four wire types are
all the store's schema uses. Every read is checked against the end of the buffer, so a reply cut
short, or the HTML page the store sends when it fails before it can answer, is an error rather
than a panic. Fields the schema gains later are skipped. A failure reply leaves `success` out
altogether, because false is protobuf's default, so a missing `success` is read as a failure.

A `/CMD` is read with the assembler's own reader, and every byte it loads is placed with the
core's memory map, so "needs 32K" is the smallest machine that holds the program's last byte
and "never" means it loads into ROM or the keyboard. A disk is recognised by its bytes through
the core's DOS catalogue, which is how the store's LDOS gets the lowercase modification its
banner is written in. A `Switch` changes only what is needed: the RAM, the Expansion Interface
when the RAM or a drive needs it, drive 0 with its controller, and lowercase. Everything else
about the machine stays as it was. All of the wording is here, so every front end says the same
thing about the same title.

`Title::thumbnail` is careful about where it points. The URL comes from the store and may be
handed to another program to fetch, so only the store's picture server is trusted, and only
picture names made of letters, digits, `_` and `-`. It asks for 160 pixels on the longer side,
as a PNG whatever the screenshot was uploaded as, so one decoder reads every thumbnail.

## How it is checked

```sh
cargo test -p trs80-retrostore
cargo test -p trs80-retrostore -- --ignored   # the real store, through curl
```

The unit tests build the store's messages byte by byte from its schema. The requests must match
exactly. The replies include fields from a later schema, empty slots, a failure that leaves
`success` out, an HTML error page, and every way of cutting one short. The ignored test asks the
real store for every Model I title and fetches each of its files, checking that each comes back
the size it was listed at and that the one chosen can be loaded; the suite itself never reaches
the network. The loading rules are checked as a table: a program at 5200 needs 16K and one
reaching C000 needs 48K and the Expansion Interface, one at 0100 never loads, LDOS on a plain
machine needs a drive and lowercase, and from every preset every switch makes a machine that
validates and loads what it was made for.

## Where it sits

Depends on `trs80-core`, for the memory map, the machine configuration and the DOS catalogue,
and `trs80-asm`, for the `/CMD` reader.

Part of [TRS-80 Model I](../../README.md).
