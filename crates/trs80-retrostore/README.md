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

A front end keeps one `Store`, and drives it like this:

```rust
use trs80_retrostore::{Loading, Store};

let mut store = Store::new();
store.open();                                   // when the tab is first shown
while let Some(request) = store.next_request() { // a POST when it has a body, else a GET
    let answer = fetch(&request.url, request.body.as_deref()); // however it moves bytes
    store.done(request.ticket, answer);         // Ok(bytes) or Err(why)
}
for title in store.titles() {
    let picture = store.picture(&title.id);     // PNG bytes, once they have come
    match store.loading(&title.id, &machine) {
        Loading::Judged(verdict) => { /* Ready, Blocked { why, switch } or Never */ }
        Loading::Waiting | Loading::Failed(_) => { /* still coming, or retry() */ }
    }
}
```

The catalogue comes first and alone. After it come each title's list of files, then the file
chosen to load it, since the verdict needs its bytes, then the thumbnails. At most four requests
are out at once. Nothing is fetched before `open`, and `retry` asks again for whatever failed
and nothing that worked.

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
| `judge` | `Ready` with the `Action` to take (`Run` or `Boot`, each with the `label()` its button shows), `Blocked` with the reason and a `Switch`, or `Never` |
| `Switch` | the change to the machine that would let it load, with `label()` and `apply(&config)` |
| `file_name` | what the file is called in the library: the title, safe as a file name on every system |
| `Store` | all of it put together: `open`, then `next_request` for each request to make and `done` with its answer; `titles`, `picture`, `size`, `loading` and `file` say what is known |
| `Status` / `Loading` / `StoreRequest` | how far the catalogue has got, what is known about loading a title, and a request for a front end to make with the ticket to hand its answer back |
| `TIMEOUT`, `ASKING`, `titles_line` | how long a request may take, and the words every front end shows while asking and once answered |
| `File` / `FileRef` / `Needs` / `Verdict` | what `files`, `refs`, `needs` and `judge` answer with |

The types these name are public too; `cargo doc -p trs80-retrostore --open` lists every one.

The protobuf reading is the crate's own, about a hundred lines: a varint and four wire types are
all the store's schema uses. Every read is checked against the end of the buffer, so a reply cut
short, or the HTML page the store sends when it fails before it can answer, is an error rather
than a panic. Fields the schema gains later are skipped. A failure reply leaves `success` out
altogether, because false is protobuf's default, so a missing `success` is read as a failure.

A `/CMD` is read with the assembler's own reader, and every byte it loads is placed with the
core's memory map, so "it needs 32K" is the smallest machine that holds the program's last byte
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
`success` out, an HTML error page, and every way of cutting one short.

The store's own tests drive it with canned answers: the catalogue first and alone, at most four
out, the order after that, only the chosen file fetched, a title judged once its file is in, a
failed catalogue retried, a failed title leaving the others alone, and an answer to no question
ignored.

The loading rules are checked as a table: a program at 5200 needs 16K and one reaching C000
needs 48K and the Expansion Interface, one at 0100 never loads, LDOS on a plain machine needs a
drive and lowercase, and from every preset every switch makes a machine that validates and
loads what it was made for.

The ignored tests ask the real store for every Model I title and fetch each of its files,
checking that each comes back the size it was listed at and that the one chosen can be loaded.
They also drive a `Store` against it until every title is judged and pictured. The suite itself
never reaches the network.

## Where it sits

Depends on `trs80-core`, for the memory map, the machine configuration and the DOS catalogue,
`trs80-asm`, for the `/CMD` reader, and `trs80-tape`, for its tapes. Used by `trs80-gui`, for
the media window's RetroStore tab, and by `trs80-mobile`, for both phones' store.

Part of [TRS-80 Model I](../../README.md).
