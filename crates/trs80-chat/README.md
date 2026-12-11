# trs80-chat

A conversation with a language model about the program in the assembler, in which the model
works the machine and edits the source.

The crate decides and does no I/O of its own. It builds every request as data, reads every reply,
and says what has to happen next; a front end carries the requests, holds the editor's source,
and passes back what came of each. The key is the front end's too: a request names the header the
key goes in, each platform's own HTTP code adds it, and so a key never enters this crate and
cannot leak out of it.

## Using it

```rust
use trs80_chat::{Chat, Job, Key, Setup};
use trs80_chat::providers::{Provider, OLLAMA_ADDRESS};

let setup = Setup { provider: Provider::Anthropic, model: "claude-opus-5-5".into(),
                    address: OLLAMA_ADDRESS.into() };
let mut chat = Chat::new(setup, factory);   // factory: makes an Agent for the machine
if let Some(kept) = kept_skills { chat.load_skills(&kept).ok(); }   // from an earlier run
chat.ask("Why does my routine hang?");
// Then, often, while chat.busy():
while let Some(job) = chat.next_job() {
    match job {
        Job::Fetch { ticket, request, key } => { /* carry it, with the key `key` names, then: */
                                                 chat.done(ticket, Ok((status, body))) }
        Job::Editor { ticket } => if let Some(text) = chat.editor(ticket, &source) { source = text },
    }
}
```

`chat.rows()` is the transcript and `chat.version()` moves whenever anything in it does. `stop`
ends a turn, `clear` starts again, `undo` hands back the source from before the model's edits, and
`edited` says the person has typed. `skills_check` and `skills_download` are the settings'
two buttons, the only things that ever go to GitHub; `skills_status` is what the settings show of
the skills, and `take_skills` hands over a downloaded copy to keep. `retire` and `set_tools` replace the machine under a
conversation without a call ever finding its machine gone.

## What is in it

| | |
|---|---|
| `Chat` | the conversation: questions, replies, and the rounds of calls between them, until the model is done or 24 rounds have gone by. Every call of a round is answered before the results go back, in order |
| `Job`, `Key` | what only the front end can do: carry a request, with whose key, or hand over the editor's source |
| `wire` | `Request` and `Auth`, a request without its key, and `failure`, which sorts an error into a refused key, too busy, overloaded or anything else from its status and its body |
| `history` | the conversation in a form that belongs to no provider. Each reply is also kept as its provider sent it, and goes back to that provider so: Gemini's thought signatures and OpenRouter's reasoning details survive a tool loop |
| `messages`, `completions`, `ollama` | the three formats: Anthropic's Messages, Chat Completions for OpenAI, Gemini, Meta and OpenRouter, and Ollama's own `/api/chat`, whose context size can be set |
| `providers` | the six providers: where each is, where its key goes, how a key is checked, and which of its models can call tools |
| `tools` | what the model can call: the MCP server's seven tools, through its own dispatcher, and `trs80_editor`, `trs80_guide` and `trs80_skill`, which only the chat has. The system prompt |
| `skills` | the RetroStack plugin's skills, from GitHub, without an account, and only when asked: Check finds the latest commit, Download fetches every Markdown file of one commit, at most six at a time and within set limits, each held to the size and git name its commit lists, all or nothing. Kept as one copy: `take_unsaved` gives it to the front end to write, and `load` takes it back at the next start, checked as closely as a download. An index up front; bodies and the files they name read from the copy, when the model asks |
| `worker` | the thread that makes the machine's calls, in order, on the conversation's own agent |
| `transcript` | what the person sees: their questions, the model's prose and code apart, a line for each call, notes and errors. And how much of the conversation is sent, trimmed by whole questions from the oldest end |

The front ends reach the crate through `Chat` and the names re-exported at its root (`Check`,
`Job`, `Key`, `Listing`, `Setup`, `Row`, `Factory`), and through `wire`, `history` and
`providers`. The other modules are internal to the crate, listed here so the code can be found.

## What is sent, and where

Each request goes to its provider's fixed address, or to the Ollama address the person chose,
which is held to `http(s)://host:port` and given no key. A request carrying a key never follows a
redirect. What goes is the conversation, the source as the model reads it through
`trs80_editor`, and what the tools read from the machine. The skills come from
`RetroStack/TRS-80-Model-I-Claude` on GitHub, only when the person presses Check or Download. This
crate writes nothing to disk; it hands the front end the downloaded copy to keep.

## How it is checked

```sh
cargo test -p trs80-chat --release
cargo test -p trs80-chat --release -- --ignored   # the real skills, from GitHub
```

All of it is inline. The formats are checked against each provider's documented shapes, the
providers' model lists against canned answers, and the conversation against canned replies with
its calls made on a real machine: a result holding `PC=` is checked to reach the next request,
Stop and Clear to void what comes back late, and a machine retired during a slow call to be shut
down only after it.

## When something goes wrong

A failed turn is said in the transcript, in the provider's words where it gave any. "The key
could not be read" is the keyring, not the provider: save the key again. On the desktop,
`TRS80_LOG=1` names every request on stderr, never with a header, a body or a key, so it can go
in a report.

## Where it sits

Depends on `trs80-agent`, `trs80-mcp`, `trs80-host` (the request type it hands the front end to
carry, and the key check), `trs80-core` (its SHA-1, to check downloaded skills) and `serde_json`. Nothing here
reaches the network, the disk or a key. Used by `trs80-gui` and `trs80-mobile`.

Part of [TRS-80 Model I](../../README.md).
