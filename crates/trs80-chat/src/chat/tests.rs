use super::*;
use crate::providers::{Format, OLLAMA_ADDRESS};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use trs80_agent::Agent;
use trs80_core::{MachineConfig, Roms};
use trs80_host::{Session, Speed};

pub(super) fn machine(speed: Speed) -> Session {
    Session::spawn(MachineConfig::base_16k(), Roms::embedded(), speed).unwrap()
}

/// Agents on `session`, as a front end makes them.
pub(super) fn factory(session: &Session) -> Factory {
    let session = session.clone();
    Box::new(move || Agent::new(session.clone(), &Roms::embedded()).map_err(|e| e.to_string()))
}

pub(super) fn setup(provider: Provider) -> Setup {
    let model = match provider {
        Provider::Anthropic => "claude-opus-5-5",
        Provider::Ollama => "qwen3:4b",
        _ => "gpt-5",
    };
    Setup {
        provider,
        model: model.into(),
        address: OLLAMA_ADDRESS.into(),
    }
}

/// The next job, waiting for one if a machine call is still running.
pub(super) fn job(chat: &mut Chat) -> Job {
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(job) = chat.next_job() {
            return job;
        }
        assert!(Instant::now() < until, "no job came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(super) fn fetch(job: Job) -> (u64, Request, Key) {
    match job {
        Job::Fetch {
            ticket,
            request,
            key,
        } => (ticket, request, key),
        other => panic!("expected a fetch, got {other:?}"),
    }
}

fn body(request: &Request) -> Value {
    serde_json::from_slice(request.body.as_deref().unwrap()).unwrap()
}

/// The next request for the model. Nothing goes to GitHub unless the person asks for it.
fn reply_job(chat: &mut Chat) -> (u64, Request, Key) {
    let (ticket, request, key) = fetch(job(chat));
    assert!(!request.url.contains("github"), "{}", request.url);
    (ticket, request, key)
}

fn ask_offline(chat: &mut Chat, prompt: &str) -> (u64, Request, Key) {
    assert!(chat.ask(prompt));
    reply_job(chat)
}

/// A reply calling `name` with `input`, as `provider` sends one.
fn calling(provider: Provider, calls: &[(&str, Value)]) -> Vec<u8> {
    let reply = match provider.format() {
        Format::Messages => json!({
            "content": calls.iter().enumerate().map(|(n, (name, input))| json!({
                "type": "tool_use", "id": format!("toolu_{n}"), "name": name, "input": input
            })).collect::<Vec<_>>(),
            "stop_reason": "tool_use"
        }),
        Format::Completions => json!({
            "choices": [{"finish_reason": "tool_calls", "message": {"role": "assistant", "content": null,
                "tool_calls": calls.iter().enumerate().map(|(n, (name, input))| json!({
                    "id": format!("call_{n}"), "type": "function",
                    "function": {"name": name, "arguments": input.to_string()}
                })).collect::<Vec<_>>()}}]
        }),
        Format::Ollama => json!({
            "message": {"role": "assistant", "content": "",
                "tool_calls": calls.iter().map(|(name, input)| json!({
                    "function": {"name": name, "arguments": input}
                })).collect::<Vec<_>>()},
            "done": true, "done_reason": "stop"
        }),
    };
    reply.to_string().into_bytes()
}

fn saying(provider: Provider, text: &str) -> Vec<u8> {
    let reply = match provider.format() {
        Format::Messages => {
            json!({"content": [{"type": "text", "text": text}], "stop_reason": "end_turn"})
        }
        Format::Completions => json!({
            "choices": [{"finish_reason": "stop", "message": {"role": "assistant", "content": text}}]
        }),
        Format::Ollama => json!({
            "message": {"role": "assistant", "content": text}, "done": true, "done_reason": "stop"
        }),
    };
    reply.to_string().into_bytes()
}

/// The results the model is sent in a request, as text.
fn results(provider: Provider, request: &Request) -> Vec<String> {
    let b = body(request);
    let messages = b["messages"].as_array().unwrap();
    match provider.format() {
        Format::Messages => messages
            .iter()
            .flat_map(|m| m["content"].as_array().cloned().unwrap_or_default())
            .filter(|c| c["type"] == "tool_result")
            .map(|c| c["content"].as_str().unwrap().to_string())
            .collect(),
        _ => messages
            .iter()
            .filter(|m| m["role"] == "tool")
            .map(|m| m["content"].as_str().unwrap().to_string())
            .collect(),
    }
}

/// In each format: a question, a call to the real machine, its result in the next request, and
/// the answer.
#[test]
fn a_question_runs_a_machine_call_and_sends_back_what_it_saw_in_each_format() {
    for provider in [Provider::Anthropic, Provider::OpenAi, Provider::Ollama] {
        let session = machine(Speed::Unthrottled);
        let mut chat = Chat::new(setup(provider), factory(&session));
        let (ticket, request, key) = ask_offline(&mut chat, "Where is PC?");
        let expected_key = if provider.keyed() {
            Key::Kept(provider)
        } else {
            Key::None
        };
        assert_eq!(key, expected_key, "{provider:?}");
        assert!(chat.busy());
        let names: Vec<String> = body(&request)["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                t["name"]
                    .as_str()
                    .or_else(|| t["function"]["name"].as_str())
                    .unwrap()
                    .to_string()
            })
            .collect();
        assert!(names.contains(&"trs80_state".to_string()), "{names:?}");
        assert!(
            !names.contains(&"trs80_skill".to_string()),
            "no skills, no skill tool"
        );

        chat.done(
            ticket,
            Ok((
                200,
                calling(provider, &[("trs80_state", json!({"what": ["cpu"]}))]),
            )),
        );
        let (ticket, request, _) = reply_job(&mut chat);
        let seen = results(provider, &request);
        assert_eq!(seen.len(), 1, "{provider:?}");
        assert!(seen[0].contains("PC="), "{provider:?}: {}", seen[0]);

        chat.done(ticket, Ok((200, saying(provider, "PC is in the ROM."))));
        assert!(!chat.busy());
        assert_eq!(chat.next_job(), None);
        assert_eq!(
            chat.rows().last(),
            Some(&Row::Prose("PC is in the ROM.".into()))
        );
        assert!(chat
            .rows()
            .contains(&Row::Tool(r#"trs80_state {"what":["cpu"]}"#.into())));
        assert_eq!(
            chat.turns().len(),
            4,
            "{provider:?}: question, call, result, answer"
        );
        session.shutdown();
    }
}

/// A machine call the worker could not make at all says so in the transcript, as well as to the
/// model: an agent that could not be made (the chat's folder, say) showed the person only
/// "> trs80_state {…}" and then whatever the model made of the refusal.
#[test]
fn a_call_the_worker_could_not_make_is_noted_in_the_transcript() {
    let none: Factory = Box::new(|| Err("the chat's folder /x: no such folder".to_string()));
    let provider = Provider::Anthropic;
    let mut chat = Chat::new(setup(provider), none);
    let (ticket, _, _) = ask_offline(&mut chat, "Where is PC?");
    chat.done(
        ticket,
        Ok((
            200,
            calling(provider, &[("trs80_state", json!({"what": ["cpu"]}))]),
        )),
    );
    let (_, request, _) = reply_job(&mut chat);
    assert!(results(provider, &request)[0].contains("no such folder"));
    assert!(
        chat.rows().iter().any(
            |r| matches!(r, Row::Note(n) if n.contains("trs80_state") && n.contains("no such folder"))
        ),
        "{:?}",
        chat.rows()
    );
}

/// A download, from canned answers, of a plugin of one skill with a file it names.
fn skills_ready(chat: &mut Chat) {
    let commit = "0123456789abcdef0123456789abcdef01234567";
    chat.skills_download();
    let (ticket, _, key) = fetch(job(chat));
    assert_eq!(key, Key::None, "the skills go without a key");
    chat.done(ticket, Ok((200, commit.as_bytes().to_vec())));
    let (ticket, _, _) = fetch(job(chat));
    let skill = "---\nname: z80-assembly\ndescription: Writing Z80 assembly.\n---\n# Z80\n";
    let codes = "LD A,n is 3E n";
    // Each at its size and the name git gives its contents, as GitHub lists them.
    let listed = |path: &str, text: &str| {
        let mut blob = format!("blob {}\0", text.len()).into_bytes();
        blob.extend_from_slice(text.as_bytes());
        let sha = trs80_core::sha1::hex(&blob);
        json!({"path": path, "type": "blob", "size": text.len(), "sha": sha})
    };
    let tree = json!({"tree": [
        listed("plugin/skills/z80-assembly/SKILL.md", skill),
        listed("plugin/skills/z80-assembly/references/codes.md", codes),
    ]});
    chat.done(ticket, Ok((200, tree.to_string().into_bytes())));
    while let Some(Job::Fetch {
        ticket, request, ..
    }) = chat.next_job()
    {
        let text = if request.url.ends_with("/SKILL.md") {
            skill.as_bytes().to_vec()
        } else {
            codes.as_bytes().to_vec()
        };
        chat.done(ticket, Ok((200, text)));
    }
    assert!(chat.take_skills().is_some(), "a download is to be kept");
    assert!(
        chat.skills_status()
            .note
            .contains("1 from plugin commit 0123456"),
        "{}",
        chat.skills_status().note
    );
}

/// A round with a call for the machine, one for the editor and one for a skill file, read from
/// the downloaded copy: all three are answered before the next request goes, in the order they
/// were made.
#[test]
fn a_round_of_machine_editor_and_skill_calls_goes_back_whole() {
    let session = machine(Speed::Unthrottled);
    let mut chat = Chat::new(setup(Provider::Anthropic), factory(&session));
    skills_ready(&mut chat);
    assert!(chat.ask("Check my code."));
    let (ticket, request, _) = fetch(job(&mut chat));
    let b = body(&request);
    assert!(b["system"]
        .as_str()
        .unwrap()
        .contains("- z80-assembly: Writing Z80 assembly."));
    assert!(b["tools"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["name"] == "trs80_skill"));

    let calls = [
        ("trs80_state", json!({"what": ["cpu"]})),
        ("trs80_editor", json!({"op": "read"})),
        (
            "trs80_skill",
            json!({"name": "z80-assembly", "file": "references/codes.md"}),
        ),
    ];
    chat.done(ticket, Ok((200, calling(Provider::Anthropic, &calls))));

    // The editor's job, and then the next request once the machine call is in too. The skill
    // file is read with no fetch.
    let mut answered_editor = false;
    let next = loop {
        match job(&mut chat) {
            Job::Editor { ticket } => {
                assert_eq!(
                    chat.editor(ticket, "\tORG\t7D00h\n"),
                    None,
                    "a read changes nothing"
                );
                answered_editor = true;
            }
            Job::Fetch { request, .. } => break request,
        }
    };
    assert!(answered_editor);
    assert!(!next.url.contains("github"), "{}", next.url);
    let seen = results(Provider::Anthropic, &next);
    assert_eq!(seen.len(), 3);
    assert!(seen[0].contains("PC="), "{}", seen[0]);
    assert!(seen[1].starts_with("lines 1-1 of 1"), "{}", seen[1]);
    assert_eq!(seen[2], "LD A,n is 3E n");
    session.shutdown();
}

/// The model calls and calls: after the round limit the chat stops it and says so.
#[test]
fn a_question_stops_after_the_round_limit() {
    let session = machine(Speed::Unthrottled);
    let mut chat = Chat::new(setup(Provider::OpenAi), factory(&session));
    let (mut ticket, _, _) = ask_offline(&mut chat, "Read the guide forever.");
    for _ in 0..ROUNDS {
        chat.done(
            ticket,
            Ok((
                200,
                calling(Provider::OpenAi, &[("trs80_guide", json!({}))]),
            )),
        );
        match chat.next_job() {
            Some(job) => ticket = fetch(job).0,
            None => break,
        }
    }
    assert!(!chat.busy());
    assert_eq!(
        chat.rows().last(),
        Some(&Row::Note(format!(
            "stopped after {ROUNDS} rounds of calls; ask again to go on"
        )))
    );
    // The history ends with the last round's results, so the next question can follow them.
    assert!(matches!(chat.turns().last(), Some(Turn::Results(_))));
    session.shutdown();
}

/// Stopped while the machine is busy with a call: the call is answered as stopped at once, and
/// what the worker brings back later is dropped.
#[test]
fn stop_during_a_machine_call_ends_the_turn_and_drops_the_late_result() {
    let session = machine(Speed::AUTHENTIC);
    let mut chat = Chat::new(setup(Provider::Anthropic), factory(&session));
    let (ticket, _, _) = ask_offline(&mut chat, "Run it for a while.");
    let slow = [("trs80_run", json!({"ms": 1500, "watch": true}))];
    chat.done(ticket, Ok((200, calling(Provider::Anthropic, &slow))));
    assert_eq!(chat.next_job(), None, "the call is on the worker");
    chat.stop();
    assert!(!chat.busy());
    let Some(Turn::Results(stopped)) = chat.turns().last() else {
        panic!("{:?}", chat.turns().last())
    };
    assert!(stopped[0].error && stopped[0].text == "stopped by the person");
    let turns = chat.turns().len();
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(chat.next_job(), None);
    assert_eq!(chat.turns().len(), turns, "the late result changed nothing");

    // And a new question goes as usual, with the stopped call answered in its history.
    assert!(chat.ask("Never mind."));
    let (_, request, _) = reply_job(&mut chat);
    assert_eq!(
        results(Provider::Anthropic, &request),
        ["stopped by the person"]
    );
    session.shutdown();
}

/// Stop ends the machine call under way and skips the ones queued behind it.
///
/// Stop only moved the front end's generation: the worker went on making every call of the
/// round, one after another, each driving the machine after the person had asked it to stop,
/// and the next question's calls waited behind them all.
#[test]
fn stop_cancels_the_call_under_way_and_skips_the_queued_ones() {
    let session = machine(Speed::AUTHENTIC);
    let mut chat = Chat::new(setup(Provider::Anthropic), factory(&session));
    let (ticket, _, _) = ask_offline(&mut chat, "Run it, ten times.");
    let slow: Vec<_> = (0..10)
        .map(|_| ("trs80_run", json!({"ms": 1000, "watch": true})))
        .collect();
    chat.done(ticket, Ok((200, calling(Provider::Anthropic, &slow))));
    std::thread::sleep(Duration::from_millis(200));
    chat.stop();

    let started = Instant::now();
    let (ticket, _, _) = ask_offline(&mut chat, "Where is it now?");
    let look = [("trs80_state", json!({"what": ["cpu"]}))];
    chat.done(ticket, Ok((200, calling(Provider::Anthropic, &look))));
    let (_, request, _) = reply_job(&mut chat);
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "the next call waited {:?} behind the stopped ones",
        started.elapsed()
    );
    // The history carries the stopped round's ten answers, then this call's.
    let seen = results(Provider::Anthropic, &request);
    assert!(seen.last().unwrap().contains("PC="), "{seen:?}");
    session.shutdown();
}

/// One reply's calls are capped; the rest are answered as not run.
///
/// Every call of a round was handed to the worker at once with no limit, so one reply could
/// queue hundreds of calls on the machine.
#[test]
fn a_round_runs_at_most_the_cap_of_calls() {
    let session = machine(Speed::Unthrottled);
    let mut chat = Chat::new(setup(Provider::Anthropic), factory(&session));
    let (ticket, _, _) = ask_offline(&mut chat, "Read the guide, a lot.");
    let many: Vec<_> = (0..MAX_CALLS + 8)
        .map(|_| ("trs80_guide", json!({})))
        .collect();
    chat.done(ticket, Ok((200, calling(Provider::Anthropic, &many))));
    let (_, request, _) = reply_job(&mut chat);
    let seen = results(Provider::Anthropic, &request);
    assert_eq!(seen.len(), MAX_CALLS + 8, "every call is answered");
    let refused = seen.iter().filter(|r| r.contains("not run")).count();
    assert_eq!(refused, 8, "{seen:?}");
    session.shutdown();
}

/// A reply is read by the provider it was asked of, even when the settings change while it is
/// on its way.
///
/// The reply was parsed with whichever provider was chosen when it arrived, so switching from
/// Anthropic to OpenAI mid-turn lost the model's calls ("the reply had no message"), and a switch
/// between two providers of one format labelled the reply with the wrong sender.
#[test]
fn a_reply_is_read_by_the_provider_it_was_asked_of() {
    let session = machine(Speed::Unthrottled);
    let mut chat = Chat::new(setup(Provider::Anthropic), factory(&session));
    let (ticket, _, _) = ask_offline(&mut chat, "Read the guide.");
    chat.set_setup(setup(Provider::OpenAi));
    let reply = calling(Provider::Anthropic, &[("trs80_guide", json!({}))]);
    chat.done(ticket, Ok((200, reply)));
    assert!(
        !chat.rows().iter().any(|r| matches!(r, Row::Error(_))),
        "{:?}",
        chat.rows()
    );
    let Some(Turn::Model { calls, sent, .. }) = chat.turns().get(1) else {
        panic!("{:?}", chat.turns())
    };
    assert_eq!(calls.len(), 1, "the call was read");
    assert_eq!(sent.as_ref().map(|s| s.from.as_str()), Some("anthropic"));
    // The round's results go to the provider chosen now.
    let (_, request, _) = reply_job(&mut chat);
    assert!(request.url.contains("openai"), "{}", request.url);
    session.shutdown();
}

/// A request that never went, because its key could not be had, says so: not "No answer came",
/// which sends people looking at their network.
#[test]
fn a_key_that_could_not_be_had_is_said_as_such() {
    let session = machine(Speed::Unthrottled);
    let mut chat = Chat::new(setup(Provider::Anthropic), factory(&session));
    let (ticket, _, _) = ask_offline(&mut chat, "Hello.");
    chat.not_sent(ticket, KeyTrouble::NotKept);
    let Some(Row::Error(why)) = chat.rows().last() else {
        panic!("{:?}", chat.rows())
    };
    assert_eq!(
        why,
        "Claude (Anthropic): No key is kept; add one in the settings (the gear)"
    );
    assert!(!chat.busy());

    chat.check(Provider::OpenAi, "");
    let (ticket, _, _) = fetch(job(&mut chat));
    chat.not_sent(ticket, KeyTrouble::Unreadable("denied".into()));
    assert_eq!(
        chat.check_state(),
        &Check::Failed(Provider::OpenAi, "The key could not be read: denied".into())
    );

    chat.list(Provider::OpenAi, "");
    let (ticket, _, _) = fetch(job(&mut chat));
    chat.not_sent(ticket, KeyTrouble::NotKept);
    assert!(
        matches!(chat.listing(), Listing::Failed(_, why) if why.starts_with("No key is kept")),
        "{:?}",
        chat.listing()
    );
    session.shutdown();
}

/// A failure ends the turn with the provider's own words, and the next question can go.
#[test]
fn a_refused_key_or_no_answer_is_said_and_ends_the_turn() {
    let session = machine(Speed::Unthrottled);
    let mut chat = Chat::new(setup(Provider::Anthropic), factory(&session));
    let (ticket, _, _) = ask_offline(&mut chat, "Hello?");
    let refusal = br#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#;
    chat.done(ticket, Ok((401, refusal.to_vec())));
    assert!(!chat.busy());
    assert_eq!(
        chat.rows().last(),
        Some(&Row::Error(
            "Claude (Anthropic): The key was refused: invalid x-api-key (HTTP 401)".into()
        ))
    );
    assert!(chat.ask("Again?"));
    let (ticket, _, _) = reply_job(&mut chat);
    chat.done(ticket, Err("Could not resolve host".into()));
    assert_eq!(
        chat.rows().last(),
        Some(&Row::Error(
            "Claude (Anthropic): No answer came: Could not resolve host".into()
        ))
    );
    session.shutdown();
}

/// The key never enters this crate, so no request built here can carry it: the header it goes
/// in is named, and left for the front end to fill.
#[test]
fn no_request_built_here_carries_a_key() {
    let session = machine(Speed::Unthrottled);
    for provider in Provider::ALL {
        let mut chat = Chat::new(setup(provider), factory(&session));
        let (_, request, _) = ask_offline(&mut chat, "hi");
        assert_eq!(request.auth, provider.auth(), "{provider:?}");
        for r in [
            request,
            provider.check(OLLAMA_ADDRESS),
            provider.list(OLLAMA_ADDRESS),
        ] {
            for (name, _) in &r.headers {
                let name = name.to_ascii_lowercase();
                assert!(
                    name != "authorization" && name != "x-api-key",
                    "{provider:?}: {name}"
                );
            }
        }
    }
    session.shutdown();
}

/// A question goes at once, skills or none. Only a Check goes to GitHub, and it carries on
/// through Stop and Clear.
#[test]
fn a_question_goes_at_once_and_github_is_asked_only_by_check() {
    let session = machine(Speed::Unthrottled);
    let mut chat = Chat::new(setup(Provider::OpenAi), factory(&session));
    assert!(chat.ask("hi"));
    let (_, request, _) = fetch(job(&mut chat));
    assert!(request.url.ends_with("/chat/completions"));
    assert_eq!(chat.next_job(), None, "nothing else goes");
    let body = body(&request);
    assert!(
        !body.to_string().contains("trs80_skill"),
        "no skills, no skill tool"
    );

    let before = chat.version();
    chat.skills_check();
    assert!(chat.version() > before);
    assert!(!chat.skills_status().can_check, "one check at a time");
    let (ticket, request, key) = fetch(job(&mut chat));
    assert!(request.url.ends_with("/commits/main"), "{}", request.url);
    assert_eq!(key, Key::None);
    chat.stop();
    chat.clear();
    chat.done(
        ticket,
        Ok((200, b"0123456789abcdef0123456789abcdef01234567".to_vec())),
    );
    let status = chat.skills_status();
    assert!(
        status.note.ends_with("Version 0123456 is on GitHub."),
        "{}",
        status.note
    );
    assert_eq!(status.download.as_deref(), Some("Download 0123456"));
    assert_eq!(chat.next_job(), None, "and nothing is downloaded by itself");
    session.shutdown();
}

#[test]
fn a_question_needs_a_model_and_ollama_a_proper_address() {
    let session = machine(Speed::Unthrottled);
    let mut chat = Chat::new(
        Setup {
            model: String::new(),
            ..setup(Provider::OpenAi)
        },
        factory(&session),
    );
    assert!(chat.ask("hi"));
    assert_eq!(chat.next_job(), None);
    assert!(matches!(chat.rows().last(), Some(Row::Error(e)) if e.contains("choose a model")));

    chat.set_setup(Setup {
        address: "http://localhost:11434/api".into(),
        ..setup(Provider::Ollama)
    });
    assert!(chat.ask("hi"));
    assert!(matches!(chat.rows().last(), Some(Row::Error(e)) if e.contains("Ollama's address")));
    assert!(!chat.busy());
    assert!(!chat.ask("   "), "nothing to ask");
    session.shutdown();
}

/// The model edits the source twice. Undo puts back what was there before the first edit, as the
/// person last left it.
#[test]
fn undo_puts_back_the_source_from_before_the_models_first_edit() {
    let session = machine(Speed::Unthrottled);
    let mut chat = Chat::new(setup(Provider::Anthropic), factory(&session));
    let mine = "\tORG\t7D00h\n\tLD\tA,1\n\tRET\n";
    let (ticket, _, _) = ask_offline(&mut chat, "Change it.");
    let first = [(
        "trs80_editor",
        json!({"op": "replace", "old": "A,1", "new": "A,2"}),
    )];
    chat.done(ticket, Ok((200, calling(Provider::Anthropic, &first))));
    let Job::Editor { ticket } = job(&mut chat) else {
        panic!("an editor job")
    };
    let once = chat.editor(ticket, mine).unwrap();
    assert!(chat.can_undo());

    let (ticket, _, _) = reply_job(&mut chat);
    let second = [(
        "trs80_editor",
        json!({"op": "replace", "old": "A,2", "new": "A,3"}),
    )];
    chat.done(ticket, Ok((200, calling(Provider::Anthropic, &second))));
    let Job::Editor { ticket } = job(&mut chat) else {
        panic!("an editor job")
    };
    let twice = chat.editor(ticket, &once).unwrap();
    assert!(twice.contains("A,3"));

    assert_eq!(chat.undo().as_deref(), Some(mine));
    assert!(!chat.can_undo());
    assert_eq!(chat.undo(), None, "once only");
    session.shutdown();
}

/// What the person types makes the model's changes before it theirs.
#[test]
fn typing_in_the_editor_drops_the_undo() {
    let session = machine(Speed::Unthrottled);
    let mut chat = Chat::new(setup(Provider::OpenAi), factory(&session));
    let (ticket, _, _) = ask_offline(&mut chat, "Write me a stub.");
    let write = [("trs80_editor", json!({"op": "write", "text": "\tEND\n"}))];
    chat.done(ticket, Ok((200, calling(Provider::OpenAi, &write))));
    let Job::Editor { ticket } = job(&mut chat) else {
        panic!("an editor job")
    };
    assert_eq!(chat.editor(ticket, "").as_deref(), Some("\tEND\n"));
    assert!(chat.can_undo());
    let version = chat.version();
    chat.edited();
    assert!(!chat.can_undo());
    assert!(chat.version() > version, "a front end hears of it");
    assert_eq!(chat.undo(), None);
    session.shutdown();
}

/// Clear starts again: nothing of the conversation is sent again, what was still out is void,
/// and the next question goes as a first one.
#[test]
fn clear_starts_the_conversation_again() {
    let session = machine(Speed::AUTHENTIC);
    let mut chat = Chat::new(setup(Provider::Anthropic), factory(&session));
    let (ticket, _, _) = ask_offline(&mut chat, "Run it.");
    let slow = [("trs80_run", json!({"ms": 800, "watch": true}))];
    chat.done(ticket, Ok((200, calling(Provider::Anthropic, &slow))));
    chat.clear();
    assert!(!chat.busy());
    assert!(chat.turns().is_empty() && chat.rows().is_empty());
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(chat.next_job(), None, "the late result is dropped");
    assert!(chat.turns().is_empty());

    let (ticket, request, _) = ask_offline(&mut chat, "Hello again.");
    let sent = body(&request)["messages"].as_array().unwrap().clone();
    assert_eq!(sent, [json!({"role": "user", "content": "Hello again."})]);
    let look = [("trs80_state", json!({"what": ["cpu"]}))];
    chat.done(ticket, Ok((200, calling(Provider::Anthropic, &look))));
    let (_, request, _) = reply_job(&mut chat);
    assert!(results(Provider::Anthropic, &request)[0].contains("PC="));
    session.shutdown();
}

/// The model's words come to the transcript as prose and code.
#[test]
fn the_models_code_comes_to_the_transcript_as_code() {
    let session = machine(Speed::Unthrottled);
    let mut chat = Chat::new(setup(Provider::Ollama), factory(&session));
    let (ticket, _, _) = ask_offline(&mut chat, "A loop?");
    let text = "Like this:\n```\n\tDJNZ\tL\n```";
    chat.done(ticket, Ok((200, saying(Provider::Ollama, text))));
    assert_eq!(
        &chat.rows()[1..],
        [
            Row::Prose("Like this:".into()),
            Row::Code("\tDJNZ\tL".into())
        ]
    );
    session.shutdown();
}

/// When earlier turns are left out to fit the model's context, the person is told, once a
/// question: the model no longer sees them. They went without a word, and the model forgot
/// work the transcript still showed.
#[test]
fn leaving_out_earlier_turns_is_said_once_a_question() {
    let provider = Provider::Ollama;
    let session = machine(Speed::Unthrottled);
    let mut chat = Chat::new(setup(provider), factory(&session));
    let left_out = |chat: &Chat| {
        chat.rows()
            .iter()
            .filter(|r| matches!(r, Row::Note(n) if n.contains("left out")))
            .count()
    };

    // A first question too long to send again beside a second.
    let long = "X".repeat(crate::transcript::budget(provider, 0));
    let (ticket, _, _) = ask_offline(&mut chat, &long);
    chat.done(ticket, Ok((200, saying(provider, "Noted."))));
    assert_eq!(left_out(&chat), 0, "nothing was left out yet");

    // The second leaves the first out, and says so; a call in the same question does not
    // say it again.
    let (ticket, _, _) = ask_offline(&mut chat, "Where is PC?");
    assert_eq!(left_out(&chat), 1, "notes saying so");
    chat.done(
        ticket,
        Ok((
            200,
            calling(provider, &[("trs80_state", json!({"what": ["cpu"]}))]),
        )),
    );
    let (ticket, _, _) = reply_job(&mut chat);
    chat.done(ticket, Ok((200, saying(provider, "In the ROM."))));
    assert_eq!(left_out(&chat), 1, "notes saying so");
    session.shutdown();
}

/// An Ollama that does not answer is asked about where the settings say it is: "No answer
/// came" alone did not say what to check.
#[test]
fn an_ollama_that_does_not_answer_is_asked_after() {
    let session = machine(Speed::Unthrottled);
    let mut chat = Chat::new(setup(Provider::Ollama), factory(&session));
    let (ticket, _, _) = ask_offline(&mut chat, "Hello?");
    chat.done(ticket, Err("Connection refused".into()));
    let Some(Row::Error(said)) = chat.rows().last() else {
        panic!("{:?}", chat.rows().last());
    };
    assert!(
        said.contains(&format!("is Ollama running at {OLLAMA_ADDRESS}?")),
        "{said}"
    );
    session.shutdown();
}

/// Keeping what a download brought, and using what was kept, are the chat's: the window and the
/// phones' bridge each wrote both. A copy that is not there is no copy; one that cannot be read
/// or written says so, by the name it is given, and the skills are still used for the session.
#[test]
fn the_kept_skills_are_written_and_read_by_the_chat() {
    let dir = std::env::temp_dir().join(format!("trs80-kept-skills-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let file = dir.join("deeper").join("skills.json");

    let no_machine: Factory = Box::new(|| Err("no machine".to_string()));
    let mut chat = Chat::new(setup(Provider::Ollama), no_machine);
    chat.load_kept_skills(&file, "the kept copy");
    let said = chat.skills_status().note;
    assert!(
        !said.contains("the kept copy"),
        "nothing kept yet is not a problem: {said}"
    );
    assert!(
        !chat.keep_downloaded_skills(&file, "the kept copy"),
        "nothing came to keep"
    );

    // A file where its folder should be: the copy can be neither written nor read.
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("deeper"), b"in the way").unwrap();
    chat.load_kept_skills(&file, "the kept copy");
    let said = chat.skills_status().note;
    assert!(said.contains("the kept copy:"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}
