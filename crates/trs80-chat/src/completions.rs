//! The Chat Completions format: OpenAI's, and the one Gemini, Meta and OpenRouter speak too.
//!
//! The system prompt is the first message. A model's calls go in `tool_calls`, each with its
//! arguments as JSON text, and each result goes back in a message of its own with the role
//! `tool`, naming the call it answers.

use crate::history::{arguments, made_up_id, Answer, Call, Conversation, Sent, Stop, Turn};
use serde_json::{json, Map, Value};

/// The request body for `POST …/chat/completions`. `tokens` names the field the reply's length
/// limit goes in, which providers disagree about: `max_completion_tokens` or `max_tokens`.
pub fn body(c: &Conversation, tokens: &str) -> Value {
    let mut messages = vec![json!({"role": "system", "content": c.system})];
    for turn in c.turns.iter().filter(|turn| !turn.is_empty_reply()) {
        match turn {
            Turn::User(text) => messages.push(json!({"role": "user", "content": text})),
            Turn::Model {
                sent: Some(sent), ..
            } if sent.from == c.to => messages.push(sent.message.clone()),
            Turn::Model { text, calls, .. } => {
                let mut m = json!({"role": "assistant", "content": text});
                if !calls.is_empty() {
                    m["tool_calls"] = calls.iter().map(call).collect();
                }
                messages.push(m);
            }
            Turn::Results(outcomes) => messages.extend(
                outcomes
                    .iter()
                    .map(|o| json!({"role": "tool", "tool_call_id": o.id, "content": o.marked()})),
            ),
        }
    }
    let mut body = json!({"model": c.model, "messages": messages});
    if !c.tools.is_empty() {
        body["tools"] = c
            .tools
            .iter()
            .map(|t| {
                json!({"type": "function", "function": {
                    "name": t.name, "description": t.description, "parameters": t.schema,
                }})
            })
            .collect();
    }
    body[tokens] = json!(c.max_tokens);
    body
}

/// A call as this format writes one: its arguments as JSON text.
fn call(c: &Call) -> Value {
    let arguments = match &c.input {
        Value::String(text) => text.clone(),
        input => input.to_string(),
    };
    json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": arguments}})
}

/// The parts of a reply's message that go back to the provider that sent it.
///
/// Everything a provider needs to see again is kept as it came: the content, the calls with
/// whatever rides on them (Gemini's `extra_content` and its thought signature), and OpenRouter's
/// `reasoning` and `reasoning_details`. What a request may not hold is left out: OpenAI's
/// `refusal` and `annotations` are part of a reply and are refused in a request.
const KEPT: [&str; 6] = [
    "role",
    "content",
    "tool_calls",
    "reasoning",
    "reasoning_details",
    "extra_content",
];

/// Read a reply from `from`.
pub fn read(body: &[u8], from: &str) -> Result<Answer, String> {
    let v: Value =
        serde_json::from_slice(body).map_err(|e| format!("the reply was not JSON: {e}"))?;
    let choice = &v["choices"][0];
    let message = choice["message"]
        .as_object()
        .ok_or_else(|| "the reply had no message".to_string())?;
    let mut kept: Map<String, Value> = message
        .iter()
        .filter(|(k, _)| KEPT.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    kept.insert("role".into(), json!("assistant"));

    let text = match &message.get("content") {
        Some(Value::String(s)) => s.clone(),
        // Some providers send a list of parts in place of the text.
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| p["text"].as_str())
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    };

    let mut calls = Vec::new();
    if let Some(Value::Array(raw)) = kept.get_mut("tool_calls") {
        for (n, c) in raw.iter_mut().enumerate() {
            // A call needs an id for its result to name. One that came without gets one, and
            // it goes back with it, so the two still match.
            let id = match c["id"].as_str() {
                Some(id) if !id.is_empty() => id.to_string(),
                _ => {
                    let id = made_up_id(n);
                    c["id"] = json!(id);
                    id
                }
            };
            if c.get("type").is_none() {
                c["type"] = json!("function");
            }
            calls.push(Call {
                id,
                name: c["function"]["name"].as_str().unwrap_or("").to_string(),
                input: arguments(&c["function"]["arguments"]),
            });
        }
    }
    if kept.get("content").is_none_or(Value::is_null) && calls.is_empty() {
        kept.insert("content".into(), json!(""));
    }

    let stop = match choice["finish_reason"].as_str() {
        Some("length") => Stop::CutOff,
        Some("content_filter") => Stop::Refused,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{Outcome, Tool};

    fn tools() -> Vec<Tool> {
        vec![Tool {
            name: "trs80_mem".into(),
            description: "Read memory".into(),
            schema: json!({"type": "object", "properties": {"addr": {"type": "string"}}}),
        }]
    }

    fn conversation<'a>(turns: &'a [Turn], tools: &'a [Tool], to: &'a str) -> Conversation<'a> {
        Conversation {
            model: "gpt-5",
            system: "You are in the assembler.",
            tools,
            turns,
            max_tokens: 8192,
            to,
        }
    }

    fn a_round() -> Vec<Turn> {
        vec![
            Turn::User("What is at 3C00?".into()),
            Turn::Model {
                text: String::new(),
                calls: vec![Call {
                    id: "call_a".into(),
                    name: "trs80_mem".into(),
                    input: json!({"addr": "3C00h"}),
                }],
                sent: None,
            },
            Turn::Results(vec![Outcome {
                id: "call_a".into(),
                name: "trs80_mem".into(),
                text: "3C00: 20".into(),
                error: false,
            }]),
        ]
    }

    /// Only Anthropic's format has a flag for a failed call, and the others dropped it, so a
    /// refused call reached the model exactly as a result would.
    #[test]
    fn a_failed_call_is_marked_as_one() {
        let mut turns = a_round();
        let tools = tools();
        let b = body(&conversation(&turns, &tools, "openai"), "max_tokens");
        assert_eq!(b["messages"][3]["content"], "3C00: 20");
        if let Some(Turn::Results(outcomes)) = turns.last_mut() {
            outcomes[0].error = true;
            outcomes[0].text = "addr needs a hex address".into();
        }
        let b = body(&conversation(&turns, &tools, "openai"), "max_tokens");
        assert_eq!(
            b["messages"][3]["content"],
            "Error: addr needs a hex address"
        );
    }

    #[test]
    fn a_request_has_the_documented_shape() {
        let turns = a_round();
        let tools = tools();
        let b = body(
            &conversation(&turns, &tools, "openai"),
            "max_completion_tokens",
        );
        assert_eq!(
            b,
            json!({
                "model": "gpt-5",
                "messages": [
                    {"role": "system", "content": "You are in the assembler."},
                    {"role": "user", "content": "What is at 3C00?"},
                    {"role": "assistant", "content": "", "tool_calls": [
                        {"id": "call_a", "type": "function",
                         "function": {"name": "trs80_mem", "arguments": "{\"addr\":\"3C00h\"}"}}
                    ]},
                    {"role": "tool", "tool_call_id": "call_a", "content": "3C00: 20"}
                ],
                "tools": [{"type": "function", "function": {
                    "name": "trs80_mem", "description": "Read memory",
                    "parameters": {"type": "object", "properties": {"addr": {"type": "string"}}}
                }}],
                "max_completion_tokens": 8192
            })
        );
        let b = body(&conversation(&turns, &tools, "gemini"), "max_tokens");
        assert_eq!(b["max_tokens"], 8192);
        assert!(b.get("max_completion_tokens").is_none());
    }

    #[test]
    fn a_reply_with_calls_is_read() {
        let reply = br#"{"id":"chatcmpl-1","object":"chat.completion","choices":[{"index":0,
            "message":{"role":"assistant","content":null,"refusal":null,"annotations":[],
                "tool_calls":[{"id":"call_x","type":"function",
                    "function":{"name":"trs80_mem","arguments":"{\"addr\":\"0x3C00\",\"len\":16}"}}]},
            "finish_reason":"tool_calls"}],"usage":{"prompt_tokens":5}}"#;
        let a = read(reply, "openai").unwrap();
        assert_eq!(a.stop, Stop::Calls);
        assert_eq!(a.text, "");
        assert_eq!(a.calls[0].id, "call_x");
        assert_eq!(a.calls[0].input, json!({"addr": "0x3C00", "len": 16}));
        // What a request may not hold is left out of what goes back.
        assert!(a.sent.message.get("refusal").is_none());
        assert!(a.sent.message.get("annotations").is_none());
    }

    /// Gemini 3 refuses a tool loop that drops the signature on its calls. Back to Gemini, the
    /// reply goes as it came; anyone else gets the plain calls.
    #[test]
    fn a_thought_signature_goes_back_to_gemini_and_nowhere_else() {
        let reply = br#"{"choices":[{"index":0,"finish_reason":"tool_calls","message":{
            "role":"assistant",
            "tool_calls":[{"id":"function-call-1","type":"function",
                "function":{"name":"trs80_mem","arguments":"{\"addr\":\"3C00h\"}"},
                "extra_content":{"google":{"thought_signature":"CiQBVKhc7w=="}}}]}}]}"#;
        let a = read(reply, "gemini").unwrap();
        let mut turns = vec![Turn::User("look".into()), a.turn()];
        turns.push(Turn::Results(vec![Outcome {
            id: a.calls[0].id.clone(),
            name: "trs80_mem".into(),
            text: "20".into(),
            error: false,
        }]));
        let to_gemini = body(&conversation(&turns, &[], "gemini"), "max_tokens");
        let sent = &to_gemini["messages"][2]["tool_calls"][0];
        assert_eq!(
            sent["extra_content"]["google"]["thought_signature"],
            "CiQBVKhc7w=="
        );
        assert_eq!(to_gemini["messages"][3]["tool_call_id"], "function-call-1");

        let to_openai = body(
            &conversation(&turns, &[], "openai"),
            "max_completion_tokens",
        );
        let plain = &to_openai["messages"][2]["tool_calls"][0];
        assert!(plain.get("extra_content").is_none(), "{plain}");
        assert_eq!(plain["id"], "function-call-1");
    }

    /// OpenRouter wants a reasoning model's details back.
    #[test]
    fn reasoning_details_go_back_to_openrouter() {
        let reply = br#"{"choices":[{"finish_reason":"stop","message":{"role":"assistant",
            "content":"It is a space.","reasoning":"The byte is 20h.",
            "reasoning_details":[{"type":"reasoning.encrypted","data":"gAAAA"}]}}]}"#;
        let a = read(reply, "openrouter").unwrap();
        assert_eq!(a.text, "It is a space.");
        assert_eq!(a.stop, Stop::Done);
        let turns = vec![Turn::User("?".into()), a.turn()];
        let b = body(&conversation(&turns, &[], "openrouter"), "max_tokens");
        assert_eq!(b["messages"][2]["reasoning_details"][0]["data"], "gAAAA");
        assert_eq!(b["messages"][2]["reasoning"], "The byte is 20h.");
    }

    /// A call that came without an id gets one, and the copy that goes back gets the same one,
    /// so its result still names it.
    #[test]
    fn a_call_without_an_id_is_given_one_that_goes_back_with_it() {
        let reply = br#"{"choices":[{"finish_reason":"tool_calls","message":{"role":"assistant",
            "content":"","tool_calls":[{"function":{"name":"trs80_state","arguments":{}}}]}}]}"#;
        let a = read(reply, "meta").unwrap();
        assert_eq!(a.calls[0].id, "call_0");
        assert_eq!(a.calls[0].input, json!({}));
        assert_eq!(a.sent.message["tool_calls"][0]["id"], "call_0");
        assert_eq!(a.sent.message["tool_calls"][0]["type"], "function");
    }

    #[test]
    fn why_it_stopped_is_read() {
        let cut = br#"{"choices":[{"finish_reason":"length","message":{"role":"assistant","content":"Here is"}}]}"#;
        assert_eq!(read(cut, "openai").unwrap().stop, Stop::CutOff);
        let filtered = br#"{"choices":[{"finish_reason":"content_filter","message":{"role":"assistant","content":null}}]}"#;
        let a = read(filtered, "openai").unwrap();
        assert_eq!(a.stop, Stop::Refused);
        assert_eq!(
            a.sent.message["content"], "",
            "never sent back as null with no calls"
        );
        // Some providers say `stop` with calls in hand.
        let calls = br#"{"choices":[{"finish_reason":"stop","message":{"role":"assistant",
            "tool_calls":[{"id":"1","type":"function","function":{"name":"trs80_state","arguments":"{}"}}]}}]}"#;
        assert_eq!(read(calls, "gemini").unwrap().stop, Stop::Calls);
        assert!(read(br#"{"choices":[]}"#, "openai").is_err());
    }

    #[test]
    fn text_sent_as_parts_is_joined() {
        let reply = br#"{"choices":[{"finish_reason":"stop","message":{"role":"assistant",
            "content":[{"type":"text","text":"Two "},{"type":"text","text":"parts."}]}}]}"#;
        assert_eq!(read(reply, "openrouter").unwrap().text, "Two parts.");
    }
}
