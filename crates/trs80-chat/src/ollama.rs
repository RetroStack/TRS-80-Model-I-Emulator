//! Ollama, on the person's own machine or network, through its own API.
//!
//! Ollama also speaks Chat Completions, but there it ignores the context size it is asked for, and
//! its default of 4,096 tokens is less than the chat's own instructions and tools take up: the
//! model would never see the question. Its own `/api/chat` takes the size.
//!
//! It is reached over plain http on a home network, so it is never given a key. Its address is
//! the person's to choose, and so it is held to `http(s)://host:port` and nothing more.

use crate::history::{
    arguments, function_tools, given_or_made_id, kept, parse_reply, Answer, Call, Conversation,
    Replay, Sent, Stop,
};
use crate::providers::CHECK_SECONDS;
use crate::wire::Request;
use serde_json::{json, Value};

/// The context the model is given, in tokens: room for the instructions, the tools, the
/// conversation and the reply. Ollama's own default would not fit the first two.
pub const CONTEXT: u32 = 16_384;

/// How long a reply may take, in seconds: a model running on a CPU can be slow, so longer than
/// the hosted providers' [`REPLY_SECONDS`](crate::providers::REPLY_SECONDS).
const OLLAMA_REPLY_SECONDS: u32 = 600;

/// Whether `address` is one Ollama can be at: `http://` or `https://`, a host and a port, with
/// nothing after them but an optional `/`. Anything more is a mistake, or an attempt to send the
/// conversation somewhere it was not meant to go.
pub fn address_ok(address: &str) -> bool {
    let Some(rest) = address
        .strip_prefix("http://")
        .or_else(|| address.strip_prefix("https://"))
    else {
        return false;
    };
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let Some((host, port)) = rest.rsplit_once(':') else {
        return false;
    };
    let port_ok = !port.is_empty()
        && port.len() <= 5
        && port.bytes().all(|b| b.is_ascii_digit())
        && port.parse::<u32>().is_ok_and(|p| (1..=65_535).contains(&p));
    let host_ok = match host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        // An IPv6 address, bracketed.
        Some(v6) => !v6.is_empty() && v6.bytes().all(|b| b.is_ascii_hexdigit() || b == b':'),
        None => {
            !host.is_empty()
                && host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        }
    };
    port_ok && host_ok
}

fn url(address: &str, path: &str) -> String {
    format!("{}{path}", address.trim_end_matches('/'))
}

/// The body of a request to `/api/chat`: the whole reply at once, with the context set.
pub fn body(c: &Conversation) -> Value {
    let mut messages = vec![json!({"role": "system", "content": c.system})];
    for turn in c.replay() {
        match turn {
            Replay::User(text) => messages.push(json!({"role": "user", "content": text})),
            Replay::Sent(message) => messages.push(message.clone()),
            Replay::Model { text, calls } => {
                let mut m = json!({"role": "assistant", "content": text});
                if !calls.is_empty() {
                    m["tool_calls"] = calls
                        .iter()
                        .map(|c| {
                            // An object, which is all Ollama takes: a call whose arguments did
                            // not parse has text instead, and its result says what was wrong.
                            let arguments = if c.input.is_object() {
                                c.input.clone()
                            } else {
                                json!({})
                            };
                            json!({"function": {"name": c.name, "arguments": arguments}})
                        })
                        .collect();
                }
                messages.push(m);
            }
            // Ollama matches a result to its call by the tool's name, not an id.
            Replay::Results(outcomes) => messages.extend(
                outcomes
                    .iter()
                    .map(|o| json!({"role": "tool", "tool_name": o.name, "content": o.marked()})),
            ),
        }
    }
    let mut body = json!({
        "model": c.model,
        "messages": messages,
        "stream": false,
        "options": {"num_ctx": CONTEXT, "num_predict": c.max_tokens},
    });
    if !c.tools.is_empty() {
        body["tools"] = function_tools(c.tools);
    }
    body
}

/// The request for the next reply.
pub fn chat(body: &Value, address: &str) -> Request {
    let mut r = Request::post_json(url(address, "/api/chat"), body, OLLAMA_REPLY_SECONDS);
    r.cleartext = true;
    r
}

/// Read a reply from `from`.
///
/// Calls come with their arguments as an object and, from older servers, with no id: one is made
/// up for the result to name, though Ollama itself goes by the tool's name.
pub fn read(body: &[u8], from: &str) -> Result<Answer, String> {
    let v = parse_reply(body)?;
    // Ollama can answer 200 with an error and no message: what it said is what went wrong.
    let message = v["message"].as_object().ok_or_else(|| {
        crate::wire::said(body).unwrap_or_else(|| crate::text::NO_MESSAGE.to_string())
    })?;
    let text = message
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let calls: Vec<Call> = message
        .get("tool_calls")
        .and_then(Value::as_array)
        .map(|raw| {
            raw.iter()
                .enumerate()
                .map(|(n, c)| Call {
                    id: given_or_made_id(&c["id"], n),
                    name: c["function"]["name"].as_str().unwrap_or("").to_string(),
                    input: arguments(&c["function"]["arguments"]),
                })
                .collect()
        })
        .unwrap_or_default();
    let kept = kept(message, &["role", "content", "thinking", "tool_calls"]);
    let stop = match v["done_reason"].as_str() {
        Some("length") => Stop::CutOff,
        _ if !calls.is_empty() => Stop::Calls,
        _ => Stop::Done,
    };
    Ok(Answer {
        text,
        calls,
        stop,
        sent: Sent {
            from: from.to_string(),
            message: Value::Object(kept),
        },
    })
}

/// The request for the models the server has.
pub fn tags(address: &str) -> Request {
    let mut r = Request::get(url(address, "/api/tags"), CHECK_SECONDS);
    r.max_bytes = crate::wire::LIST_MOST;
    r.cleartext = true;
    r
}

/// The names of the models in an answer to [`tags`].
pub fn names(body: &[u8]) -> Result<Vec<String>, String> {
    let v: Value = serde_json::from_slice(body).map_err(|e| crate::text::not_json("list", e))?;
    let models = v["models"]
        .as_array()
        .ok_or_else(|| crate::text::NO_MODELS.to_string())?;
    Ok(models
        .iter()
        .filter_map(|m| m["name"].as_str().or_else(|| m["model"].as_str()))
        .map(String::from)
        .collect())
}

/// The request for one model's details, which say what it can do.
pub fn show(address: &str, model: &str) -> Request {
    let mut r = Request::post_json(
        url(address, "/api/show"),
        &json!({"model": model}),
        CHECK_SECONDS,
    );
    r.cleartext = true;
    r.max_bytes = crate::wire::LIST_MOST;
    r
}

/// Whether an answer to [`show`] says the model can call tools, which the chat cannot do
/// without.
pub fn takes_tools(body: &[u8]) -> bool {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| v["capabilities"].as_array().cloned())
        .is_some_and(|c| c.iter().any(|c| c == "tools"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{Outcome, Tool, Turn};
    use crate::wire::Method;

    #[test]
    fn an_address_is_a_scheme_a_host_and_a_port_and_nothing_more() {
        for good in [
            "http://localhost:11434",
            "http://localhost:11434/",
            "http://192.168.1.20:11434",
            "https://ollama.example.org:443",
            "http://[::1]:11434",
            "http://my-mac.local:8080",
        ] {
            assert!(address_ok(good), "{good}");
        }
        for bad in [
            "",
            "localhost:11434",
            "ftp://localhost:11434",
            "file:///etc/passwd",
            "http://localhost",
            "http://localhost:",
            "http://localhost:0",
            "http://localhost:99999",
            "http://localhost:11434/api",
            "http://localhost:11434?x=1",
            "http://user:pw@localhost:11434",
            "http://local host:11434",
            "http://localhost:11434#frag",
            "http://[]:11434",
            "http://[::1:11434",
        ] {
            assert!(!address_ok(bad), "{bad}");
        }
    }

    /// A call whose arguments did not parse is kept with them as text, which Ollama refuses where
    /// it wants an object, so every request after one such call failed until Clear. It goes with
    /// none, as it does to Anthropic; its result says what was wrong.
    #[test]
    fn a_call_whose_arguments_did_not_parse_goes_with_none() {
        let turns = vec![
            Turn::User("Read the screen.".into()),
            Turn::Model {
                text: String::new(),
                calls: vec![Call {
                    id: "call_0".into(),
                    name: "trs80_screen".into(),
                    input: json!("{\"region\": "),
                }],
                sent: None,
            },
            Turn::Results(vec![Outcome {
                id: "call_0".into(),
                name: "trs80_screen".into(),
                text: "the arguments were not JSON".into(),
                error: true,
                picture: None,
            }]),
        ];
        let c = Conversation {
            model: "qwen3:4b",
            system: "rules",
            tools: &[],
            turns: &turns,
            max_tokens: 8192,
            to: "ollama",
        };
        assert_eq!(
            body(&c)["messages"][2]["tool_calls"][0]["function"]["arguments"],
            json!({})
        );
    }

    /// Ollama can answer 200 with an error and no message. It read as "the reply had no message";
    /// what Ollama said is what is reported.
    #[test]
    fn an_error_in_a_reply_is_reported_as_said() {
        let said = read(br#"{"error":"model 'qwen9' not found"}"#, "ollama").err();
        assert_eq!(said.as_deref(), Some("model 'qwen9' not found"));
        let none = read(br#"{"done":true}"#, "ollama").err();
        assert_eq!(none.as_deref(), Some(crate::text::NO_MESSAGE));
    }

    /// The request goes over plain http with no key, takes as long as a CPU needs, and asks for
    /// the whole reply at once with a context the instructions fit in.
    #[test]
    fn a_request_has_ollamas_shape() {
        let turns = vec![
            Turn::User("Read the screen.".into()),
            Turn::Model {
                text: String::new(),
                calls: vec![Call {
                    id: "call_0".into(),
                    name: "trs80_screen".into(),
                    input: json!({"region": "top"}),
                }],
                sent: None,
            },
            Turn::Results(vec![Outcome {
                id: "call_0".into(),
                name: "trs80_screen".into(),
                text: "READY".into(),
                error: false,
                picture: None,
            }]),
        ];
        let tools = vec![Tool {
            name: "trs80_screen".into(),
            description: "Read the screen".into(),
            schema: json!({"type": "object"}),
        }];
        let c = Conversation {
            model: "qwen3:4b",
            system: "rules",
            tools: &tools,
            turns: &turns,
            max_tokens: 8192,
            to: "ollama",
        };
        let b = body(&c);
        assert_eq!(b["stream"], false);
        assert_eq!(b["options"]["num_ctx"], CONTEXT);
        assert_eq!(b["options"]["num_predict"], 8192);
        assert_eq!(
            b["messages"][0],
            json!({"role": "system", "content": "rules"})
        );
        assert_eq!(
            b["messages"][2]["tool_calls"][0],
            json!({"function": {"name": "trs80_screen", "arguments": {"region": "top"}}})
        );
        assert_eq!(
            b["messages"][3],
            json!({"role": "tool", "tool_name": "trs80_screen", "content": "READY"})
        );
        assert_eq!(b["tools"][0]["function"]["name"], "trs80_screen");

        let r = chat(&b, "http://localhost:11434/");
        assert_eq!(r.url, "http://localhost:11434/api/chat");
        assert_eq!(r.method, Method::Post);
        assert!(r.cleartext);
        assert!(r.auth.is_none());
        assert_eq!(r.timeout, 600);
    }

    /// Ollama has no flag for a failed call either, so the result says it failed.
    #[test]
    fn a_failed_call_is_marked_as_one() {
        let outcome = |error| Outcome {
            id: "call_0".into(),
            name: "trs80_screen".into(),
            text: "no such region".into(),
            error,
            picture: None,
        };
        for (error, said) in [(false, "no such region"), (true, "Error: no such region")] {
            let turns = vec![
                Turn::User("Read the screen.".into()),
                Turn::Results(vec![outcome(error)]),
            ];
            let c = Conversation {
                model: "qwen3:4b",
                system: "rules",
                tools: &[],
                turns: &turns,
                max_tokens: 8192,
                to: "ollama",
            };
            assert_eq!(body(&c)["messages"][2]["content"], said);
        }
    }

    #[test]
    fn a_reply_with_calls_and_no_ids_is_read() {
        let reply = br#"{"model":"qwen3:4b","created_at":"2026-10-04T10:00:00Z",
            "message":{"role":"assistant","content":"","thinking":"I should look.",
                "tool_calls":[{"function":{"name":"trs80_state","arguments":{"what":["cpu"]}}},
                              {"function":{"name":"trs80_screen","arguments":{}}}]},
            "done":true,"done_reason":"stop"}"#;
        let a = read(reply, "ollama").unwrap();
        assert_eq!(a.stop, Stop::Calls);
        assert_eq!(a.calls.len(), 2);
        assert_eq!(a.calls[0].id, "call_0");
        assert_eq!(a.calls[1].id, "call_1");
        assert_eq!(a.calls[0].input, json!({"what": ["cpu"]}));
        assert_eq!(a.sent.message["thinking"], "I should look.");

        let cut = br#"{"message":{"role":"assistant","content":"Here"},"done":true,"done_reason":"length"}"#;
        assert_eq!(read(cut, "ollama").unwrap().stop, Stop::CutOff);
        let done = br#"{"message":{"role":"assistant","content":"READY is showing."},"done_reason":"stop"}"#;
        let a = read(done, "ollama").unwrap();
        assert_eq!((a.stop, a.text.as_str()), (Stop::Done, "READY is showing."));
        assert!(read(br#"{"error":"model 'x' not found"}"#, "ollama").is_err());
    }

    #[test]
    fn the_models_and_which_take_tools() {
        let list = br#"{"models":[
            {"name":"qwen3:4b","model":"qwen3:4b","size":2600000000},
            {"name":"nomic-embed-text:latest","model":"nomic-embed-text:latest"}
        ]}"#;
        assert_eq!(
            names(list).unwrap(),
            ["qwen3:4b", "nomic-embed-text:latest"]
        );
        assert!(names(b"{}").is_err());

        let qwen = br#"{"modelfile":"...","capabilities":["completion","tools","thinking"]}"#;
        let embed = br#"{"modelfile":"...","capabilities":["embedding"]}"#;
        assert!(takes_tools(qwen));
        assert!(!takes_tools(embed));
        assert!(!takes_tools(b"{}"), "an older server that does not say");

        let r = show("http://localhost:11434", "qwen3:4b");
        assert_eq!(r.url, "http://localhost:11434/api/show");
        assert_eq!(
            r.body.as_deref(),
            Some(br#"{"model":"qwen3:4b"}"#.as_slice())
        );
        let r = tags("http://localhost:11434");
        assert_eq!(r.url, "http://localhost:11434/api/tags");
        assert!(r.cleartext && r.auth.is_none());
    }
}
