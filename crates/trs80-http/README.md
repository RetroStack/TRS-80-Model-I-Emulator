# trs80-http

The agent's tool calls over HTTP, and a live browser view of a TRS-80 Model I.

The same tool dispatcher as MCP and the CLI, reached over HTTP instead of stdio, plus a
page that shows what the machine is doing right now. It is written against the standard
library rather than a web framework: the surface is four routes and the machine already
has a thread of its own, so a thread per connection is the right shape and costs nothing
in dependencies.

## Using it

```sh
trs80 serve                      # http://127.0.0.1:8080
curl -X POST -d '{"tool":"trs80_state","what":["cpu"]}' http://127.0.0.1:8080/tool
```

```json
{"body":{"text":"PC=03ED SP=7FB5 AF=0020 BC=3820 DE=0500 HL=403B IX=4015 IY=FFFF I=00 R=48 IM=0 IFF1=0 halted=0\n  at 03E3+8  KBDRV — the keyboard driver\n"},"header":"ok t=931ms v=1054 cur=1,3 idle"}
```

In Rust, hand `Server::new` a `Session` and the ROMs and give it a listener you have
already bound — the crate does not choose an address, the caller does:

```rust
let server = trs80_http::Server::new(session, &roms).unwrap();
server.serve(std::net::TcpListener::bind("127.0.0.1:8080").unwrap()).unwrap();
```

## What is in it

| route | |
|---|---|
| `GET /` | a page that polls the screen and renders it, embedded from `src/view.html` |
| `GET /screen.png` | the current screen as a PNG |
| `GET /screen.txt` | the current screen as text |
| `POST /tool` | one tool call, JSON in and JSON out |

A tool reply is `{"header": …, "body": {"text": …} | {"image": …, "mime": …} | {}}`, with
a `data` field added when the call produced a structured value — the one place the tool
surface returns more than prose. A failed call is `{"error": …}` with HTTP 200, because
the call reached the machine and the machine had something to say about it. Every
response carries `Cache-Control: no-store`.

`serve` binds `127.0.0.1:8080` by default, where every route is open. Bind anywhere else
and all four — the page, both screen endpoints, and `POST /tool` — require this run's
token, minted from the operating system's randomness at startup and printed in the URL the
banner shows. The token travels in an `X-TRS80-Token` header or a `token=` query
parameter, and the query form is a necessity rather than a convenience: an `<img>` tag
cannot send a header, so a header-only gate would refuse the page its own frames.

Loopback is established from the `Host` header, not from comparing `Host` against
`Origin`, because that comparison proves nothing — DNS rebinding puts a page from
`attacker.example` on this socket while the browser still sends `Host: attacker.example`
and an `Origin` that matches it. The `Origin` check still runs on top of the token, to
stop another page on the same host from posting here, and no CORS header is sent, so a
cross-site page cannot read a reply either.

A tool call is confined to one directory — the working directory by default, `--file-root`
to move it. See `Root` in `trs80-agent` for what that check does, and for the one escape
it cannot see.

The page itself is dependency-free: an `<img>` re-fetching `/screen.png` five times a
second with `image-rendering: pixelated`, in a box that squeezes the 384x192 raster back
to the display's real 2:1 pixel aspect, over a footer that polls `trs80_state`.

The footer shows the status header rewritten to read — `waiting for a key · 6.0 s
emulated · cursor col 1, row 6 · screen v1093` rather than `ok t=6049ms v=1093 cur=1,6
idle`. The raw header stays in the element's `title`, and any header the pattern does not
match is shown verbatim, because the format is not a contract and a page that blanks its
own status line on an unexpected field is worse than one that shows something cryptic.
Under it a `<details>` block explains the fields, `idle` in particular: it means waiting
for a key, not doing nothing. The status line itself is `aria-hidden` — it changes five
times a second — and beside it sits an undrawn `role="status"` region that speaks only
when the connection state flips.

Connections get a 30-second read timeout. At most 100 header lines are read, each capped
at 8 KiB, so a peer that opens a line and never ends it cannot grow a `String` until the
allocator aborts the process. A `Content-Length` over 1 MiB is refused with 413 before
anything is allocated and before the access check — the length is a claim, not a fact, and
a check that had to drain the claim in order to answer would be the worse of the two
problems. A refusal that *is* preceded by a bounded drain gets one, because closing a
socket with unread data sends RST and an RST discards the explanation being sent.

## How it is checked

```sh
cargo test -p trs80-http --release
```

Three inline tests, each binding port 0. The first checks that `/` really is a page and
carries no unsubstituted token, that `/screen.png` returns PNG bytes with the right
content type — with a query string on it, since that is how the page asks — that an
unknown path is a 404, and that a `POST /tool` boot call comes back with `MEM SIZE` in it.
The second empties a server's token — the state a failed randomness source leaves — and
checks that a foreign `Host` is refused whether it presents no token or a wrong one, while
loopback still passes. The third checks that loopback is recognised as `127.0.0.1`, as
`localhost` in any case, and as a bracketed `[::1]`, with a port and without.

## Where it sits

Depends on `trs80-agent`, `trs80-core` and `trs80-host`, plus `serde_json`. No HTTP
crate, no TLS, no async runtime. Used by `trs80-cli`, which is what `trs80 serve` runs.

Part of [TRS-80 Model I](../../README.md).
