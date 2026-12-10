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
| `GET /` | a page that polls the screen, renders it, and types into it, embedded from `src/view.html` |
| `GET /screen.png` | the current screen as a PNG |
| `GET /screen.txt` | the current screen as text |
| `GET /version` | `{"name": "trs80", "version": …}`, which build is answering |
| `POST /tool` | one tool call, JSON in and JSON out |

A tool reply is `{"header": …, "body": {"text": …} | {"image": …, "mime": …} | {}}`, with
a `data` field added when the call produced a structured value — the one place the tool
surface returns more than prose. A failed call is `{"error": …}` with HTTP 200, because
the call reached the machine and the machine had something to say about it. Every
response carries `Cache-Control: no-store`, and refuses to be framed, sniffed or named in a
referrer: `X-Frame-Options: DENY`, `Content-Security-Policy: frame-ancestors 'none'`,
`X-Content-Type-Options: nosniff` and `Referrer-Policy: no-referrer`.

`serve` binds `127.0.0.1:8080` by default, where every route is open. Bind anywhere else
and all four — the page, both screen endpoints, and `POST /tool` — require this run's
token, minted from the operating system's randomness at startup and printed in the URL the
banner shows. The token travels in an `X-TRS80-Token` header or a `token=` query
parameter, and the query form is a necessity rather than a convenience: an `<img>` tag
cannot send a header, so a header-only gate would refuse the page its own frames.

A request is local only when it arrives from a loopback address *and* its `Host` header
names loopback. The address comes from the kernel, so a peer on the network cannot claim to be
local by sending `Host: 127.0.0.1`, which until the sweep at bc72d53 was all it took. The
`Host` half is the defence against DNS rebinding, and it is why `Host` is not merely compared
with `Origin`: that comparison proves nothing, because rebinding puts a page from
`attacker.example` on this socket while the browser still sends `Host: attacker.example` and an
`Origin` that matches it. A proxy or port-forwarder running on this machine makes every request
it carries arrive from loopback, so whatever it lets in counts as local. The `Origin` check still runs on top of the token, to
stop another page on the same host from posting here, and no CORS header is sent, so a
cross-site page cannot read a reply either.

**Loopback trusts this machine.** On loopback no token is asked for except by an upload, so
any program running on this machine, as any user, can drive the emulator through `POST /tool`
and read and write files under the file root, as you can. The page served on loopback carries
the token, so such a program can upload too. Bind to loopback only on a machine whose other
programs you trust.

**Off loopback the link is plain http.** The token, the screen and every keystroke cross the
network unencrypted, so anyone on the path can read them and use the token. Serve off loopback
only on a network you trust, or leave `serve` on loopback and reach it through an SSH tunnel:
`ssh -L 8080:127.0.0.1:8080 that-machine`, then open `http://127.0.0.1:8080/` here. Where a
client can set it, the `X-TRS80-Token` header keeps the token out of the address bar and out of
any proxy's logs, which the `token=` query cannot.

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

## Typing

Click or tap the screen and the keyboard is connected to the machine; Escape or Tab
releases it. The focus target is a transparent `<textarea>` laid over the picture rather
than the picture itself, which is what makes a tap on a phone open the soft keyboard and
what makes paste land on an element that really accepts it. It holds a fixed run of
spaces with the caret at the end and cancels every edit, so its value never changes —
a phone's keyboard only emits a backspace when there is something behind the caret.

Characters, Enter, Backspace and paste all arrive as `beforeinput`, and `keydown` handles
only the keys that produce no edit: the arrows, Home, and Escape. Nothing is on both
paths, so nothing is sent twice. Three of the four arrows travel as characters inside
`text` — `\t` is RIGHT, `\x08` is LEFT and `[` is UP, because that is the byte the key
really produces — which keeps them in order with the letters around them. Only DOWN,
CLEAR and BREAK have no character and go as `keys`, in a request of their own: `text` and
`keys` are scheduled from the same cycle and would overlap. Ctrl, Cmd and Alt
combinations are left to the browser, and a held key types once, a letter or Backspace as
much as an arrow: the system's repeats are ignored, because the Model I driver reports a held
key exactly once.

Every keystroke is `POST /tool` with `trs80_key`, `settle:"none"` and `echo:"none"`.
Both are mandatory. `settle` defaults to `"idle"`, which waits for the machine to reach
its input loop for up to ten emulated seconds while holding the lock `/screen.png` is
fetched through — press Enter on a `RUN` that never returns and the picture would freeze
with it. The keystroke lands anyway, because `trs80_key` schedules the presses and runs
past them in one mailbox turn before `settle` is even consulted; the 200 ms poll is what
shows the result, and it drops to 80 ms for a second after a key.

The page keeps one request in flight and merges pending characters into a single `text`,
in chunks of 64. That is correctness, not throughput: one call lays a whole string out
with the gap the ROM's debounce needs, where two back-to-back single-character calls
leave about a third of it, and a release the driver never scans swallows the next press
of the same key. BREAK empties the queue before it sends, so it can cut a long paste
short. Characters a Model I has no key for — `\ ] _ { } | ~` and anything non-ASCII —
are filtered against `Key::from_ascii` and counted, rather than being discarded silently
by the server.

Two limitations worth knowing. There are **no held keys**: a game scanning the matrix for
a held direction sees a 33 ms tap. And each key **fast-forwards the machine** about a
tenth of a second per character, because `trs80_key` runs its own typing window at full
speed regardless of the session's pacing. Invisible at a `READY` prompt, visible in a
running program.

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

Five inline tests, each binding port 0. The first checks that `/` really is a page and
carries no unsubstituted token, that `/screen.png` returns PNG bytes with the right
content type — with a query string on it, since that is how the page asks — that an
unknown path is a 404, and that a `POST /tool` boot call comes back with `MEM SIZE` in it.
The second empties a server's token — the state a failed randomness source leaves — and
checks that a foreign `Host` is refused whether it presents no token or a wrong one, while
loopback still passes. The third checks that loopback is recognised as `127.0.0.1`, as
`localhost` in any case, and as a bracketed `[::1]`, with a port and without. The fourth
boots a machine over HTTP and posts the page's own keystroke payload, verbatim, then reads
`/screen.txt` back to prove that `settle:"none"` still types. The fifth is a two-line
guard over the embedded page for the flags that decide it.

## When something goes wrong

A 403 from another computer is the access rule: off the computer it runs on, every request
needs the token in the URL `serve` printed. `TRS80_LOG=1` names every request on stderr, and
who sent it, apart from the screen the page polls; never the query, where the token rides, nor a
body. A report wants that and `trs80 --version`.

## Where it sits

Depends on `trs80-agent`, `trs80-core` and `trs80-host`, plus `serde_json`. No HTTP
crate, no TLS, no async runtime. Used by `trs80-cli`, which is what `trs80 serve` runs.

Part of [TRS-80 Model I](../../README.md).
