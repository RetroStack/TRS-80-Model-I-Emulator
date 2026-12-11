# trs80-mcp

A Model Context Protocol server exposing a TRS-80 Model I to an LLM.

The protocol surface an emulator needs is small — `initialize`, `tools/list`,
`tools/call`, `resources/list`, `resources/read`, and `ping` — so it is implemented
directly rather than through an SDK. That keeps the dependency footprint at `serde_json`
and makes the wire format visible at the point where it matters. Everything below the
JSON is a thin shell over `trs80_agent::Agent`; the CLI and the HTTP server call the same
dispatcher with the same arguments.

## Using it

Line-delimited JSON-RPC over stdio:

```sh
trs80 mcp --preset ei-48k        # what .mcp.json runs
trs80 mcp --gui                  # an agent and a person on the same machine
```

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"trs80_run","arguments":{"until_text":"MEM SIZE"}}}
```

```text
{"id":1,"jsonrpc":"2.0","result":{"capabilities":{"resources":{},"tools":{}},"instructions":"You are driving a TRS-80 Model I: …","protocolVersion":"2025-06-18","serverInfo":{"name":"trs80","version":"0.1.0+0123456789ab"}}}
{"id":2,"jsonrpc":"2.0","result":{"content":[{"text":"ok t=141ms v=1034 cur=10,0 idle matched","type":"text"},{"text":"MEM SIZE? _","type":"text"}]}}
```

The `+0123456789ab` in the version is the commit the binary was built from, as semver build
metadata, when the build named one (`TRS80_BUILD_COMMIT`, set by CI and the release builds).

## What is in it

| | |
|---|---|
| `serve` | the loop: line-delimited JSON in, one reply per request out. A notification — a message with no `id` — correctly gets no reply; a line that is not JSON or not UTF-8 is answered with a null-id parse error (-32700) and serving goes on; a request with no method is refused (-32600), and so is a call to a tool that does not exist (-32602); a JSON-RPC batch is refused with a null-id error rather than dropped |
| `serve_logged` | the same loop, telling a log what a client's server log needs: one line at `initialize` with the version, the protocol agreed and the file root, one when the client asked for a revision this build does not speak, and one when serving stops, with why. `trs80 mcp` passes stderr. Never stdout, and never a tool's arguments |
| `handle` | one method, for a caller that owns its own transport |
| `tool_schemas` | the seven tool schemas, hand-written and deliberately terse. `trs80_file` also carries an `outputSchema`, and is the only tool that answers with `structuredContent` |
| `PROTOCOL_VERSION` | `2025-06-18`, the revision preferred |
| `SUPPORTED_VERSIONS` | `2025-06-18` and `2024-11-05`. `initialize` answers with whichever the client asked for if it is one of these, and with `PROTOCOL_VERSION` otherwise |

One resource, `trs80://guide` — the reference material an agent needs occasionally
(character set, memory map, block-graphics layout, keyboard, and how to check code it
wrote), served from `trs80_agent::GUIDE`. It lives in a resource rather than in tool
descriptions because descriptions are re-sent on every request and a resource is fetched
once.

`initialize` also returns `instructions` — `trs80_agent::INSTRUCTIONS`, a couple of dozen
lines with the rules of engagement, the boot recipe and the two injection calls. A client
shows those to the model at the start of the session, where a resource is only read when
something asks for it — so this is the part that must not depend on being asked, and it
names the guide for the rest.

A *tool* failure comes back as a tool result with `isError` set, not as a JSON-RPC error:
the model should see what went wrong and try something else, not be told the protocol
broke.

## How it is checked

```sh
cargo test -p trs80-mcp --release
```

The schemas and the dispatcher are held together from both directions, because they are
the classic place for documentation to drift from behaviour: one test feeds every enum
value in every schema through the real dispatcher, another checks every kind the dispatcher
takes is in the schema, and another walks `trs80_agent::maximal_requests()` and fails if a
request field is missing from its schema. `the_tool_schemas_stay_within_budget` holds the
whole schema block to the character budget that made seven tools the right number.

`tests/stress.rs` replays whole sessions across more threads than the machine has cores.
Repeating a test never catches a scheduling-dependent bug; oversubscribing does. CI turns
the counts down (`WORKERS`, `ROUNDS`) because a runner has far fewer cores than a
workstation.

## When something goes wrong

The server writes nothing to stdout but protocol, so its own words are on stderr, which an MCP
client keeps in its server log: the version, the protocol, the file root, and why it stopped.
Set `TRS80_LOG=1` for a line per request. A report wants that log and `trs80 --version`.

## Where it sits

Depends on `trs80-agent` and `trs80-host`, and on `trs80-core` for the machine its tests
build. Used by `trs80-cli`, which is what `trs80 mcp` runs, and by `trs80-chat`, whose model
calls the same tools.

Part of [TRS-80 Model I](../../README.md).
