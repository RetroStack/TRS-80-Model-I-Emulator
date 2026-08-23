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

There is no authentication: the endpoint trusts whoever can reach the socket, and a tool
call can read and write any path the process can, so `serve` binds `127.0.0.1:8080` by
default and `--bind` to another address exposes the machine to that network. A browser
page from another origin is refused — `POST /tool` rejects a request whose `Origin` is not
this server's own host — and no CORS header is sent, so a cross-site page cannot read a
reply either. The bundled page is same-origin and needs neither.

The page itself is 45 dependency-free lines: an `<img>` re-fetching `/screen.png` five
times a second with `image-rendering: pixelated`, in a box that squeezes the 384x192
raster back to the display's real 2:1 pixel aspect, over a footer that polls
`trs80_state` and shows the status header.

Connections get a 30-second read timeout, and a `Content-Length` over 1 MiB is refused
with 413 before anything is allocated — the length is a claim, not a fact.

## How it is checked

```sh
cargo test -p trs80-http --release
```

One inline test binds port 0, then checks that `/` really is a page, that `/screen.png`
really returns PNG bytes with the right content type, that an unknown path is a 404, and
that a `POST /tool` boot call comes back with `MEM SIZE` in it.

## Where it sits

Depends on `trs80-agent`, `trs80-core` and `trs80-host`, plus `serde_json`. No HTTP
crate, no TLS, no async runtime. Used by `trs80-cli`, which is what `trs80 serve` runs.

Part of [TRS-80 Model I](../../README.md).
