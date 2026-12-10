//! Anthropic's Messages format.
//!
//! The system prompt and the tools go beside the messages rather than among them. A model's
//! turn is a list of blocks, text and `tool_use`, and the results go back in a user turn as
//! `tool_result` blocks, each naming the call it answers.

use crate::history::{
    arguments, made_up_id, parse_reply, Answer, Call, Conversation, Replay, Sent, Stop,
};
use serde_json::{json, Value};

/// The request body for `POST /v1/messages`.
pub fn body(c: &Conversation) -> Value {
    let tools: Vec<Value> = c
        .tools
        .iter()
        .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.schema}))
        .collect();
    let mut body = json!({
        "model": c.model,
        "max_tokens": c.max_tokens,
        "system": c.system,
        "messages": messages(c),
    });
    if !tools.is_empty() {
        body["tools"] = Value::Array(tools);
    }
    body
}

fn messages(c: &Conversation) -> Vec<Value> {
    c.replay()
        .map(|turn| match turn {
            Replay::User(text) => json!({"role": "user", "content": text}),
            Replay::Sent(message) => message.clone(),
            Replay::Model { text, calls } => {
                let mut blocks = Vec::new();
                if !text.trim().is_empty() {
                    blocks.push(json!({"type": "text", "text": text}));
                }
                for call in calls {
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": call.id,
                        "name": call.name,
                        // The API takes only an object here, and a call whose arguments did not
                        // parse has text instead. Its result says what was wrong.
                        "input": if call.input.is_object() { call.input.clone() } else { json!({}) },
                    }));
                }
                json!({"role": "assistant", "content": blocks})
            }
            // Consecutive user turns are allowed, and joined: results and then a new question
            // after a Stop go as they are.
            Replay::Results(outcomes) => {
                let blocks: Vec<Value> = outcomes
                    .iter()
                    .map(|o| {
                        // A picture goes as an image block beside the text, which this format
                        // takes in a tool result. The others say in its place that there was one.
                        let content = match &o.picture {
                            None => json!(o.text),
                            Some(p) => {
                                let image = json!({"type": "image", "source": {
                                    "type": "base64",
                                    "media_type": p.mime,
                                    "data": p.base64,
                                }});
                                if o.text.is_empty() {
                                    json!([image])
                                } else {
                                    json!([{"type": "text", "text": o.text}, image])
                                }
                            }
                        };
                        json!({
                            "type": "tool_result",
                            "tool_use_id": o.id,
                            "content": content,
                            "is_error": o.error,
                        })
                    })
                    .collect();
                json!({"role": "user", "content": blocks})
            }
        })
        .collect()
}

/// Read a reply from `from`.
pub fn read(body: &[u8], from: &str) -> Result<Answer, String> {
    let v = parse_reply(body)?;
    let content = v["content"]
        .as_array()
        .ok_or_else(|| "the reply had no content".to_string())?;
    let mut text = String::new();
    let mut calls = Vec::new();
    for block in content {
        match block["type"].as_str() {
            Some("text") => text.push_str(block["text"].as_str().unwrap_or("")),
            Some("tool_use") => calls.push(Call {
                id: block["id"]
                    .as_str()
                    .map(String::from)
                    .unwrap_or_else(|| made_up_id(calls.len())),
                name: block["name"].as_str().unwrap_or("").to_string(),
                input: arguments(&block["input"]),
            }),
            // Thinking, and anything newer, is not shown; it goes back with the rest.
            _ => {}
        }
    }
    let stop = match v["stop_reason"].as_str() {
        Some("max_tokens") => Stop::CutOff,
        Some("refusal") => Stop::Refused,
        _ if !calls.is_empty() => Stop::Calls,
        _ => Stop::Done,
    };
    Ok(Answer {
        text,
        calls,
        stop,
        sent: Sent {
            from: from.to_string(),
            message: json!({"role": "assistant", "content": content}),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{Outcome, Tool, Turn};

    fn tools() -> Vec<Tool> {
        vec![Tool {
            name: "trs80_state".into(),
            description: "CPU registers".into(),
            schema: json!({"type": "object", "properties": {}}),
        }]
    }

    fn conversation<'a>(turns: &'a [Turn], tools: &'a [Tool], to: &'a str) -> Conversation<'a> {
        Conversation {
            model: "claude-opus-5-5",
            system: "You are in the assembler.",
            tools,
            turns,
            max_tokens: 8192,
            to,
        }
    }

    /// The documented shape, end to end: a question, a call, its result.
    #[test]
    fn a_request_has_the_documented_shape() {
        let turns = vec![
            Turn::User("Where is PC?".into()),
            Turn::Model {
                text: "Let me look.".into(),
                calls: vec![Call {
                    id: "toolu_01".into(),
                    name: "trs80_state".into(),
                    input: json!({"what": ["cpu"]}),
                }],
                sent: None,
            },
            Turn::Results(vec![Outcome {
                id: "toolu_01".into(),
                name: "trs80_state".into(),
                text: "PC=0049".into(),
                error: false,
                picture: None,
            }]),
        ];
        let tools = tools();
        let b = body(&conversation(&turns, &tools, "anthropic"));
        assert_eq!(
            b,
            json!({
                "model": "claude-opus-5-5",
                "max_tokens": 8192,
                "system": "You are in the assembler.",
                "tools": [{"name": "trs80_state", "description": "CPU registers",
                           "input_schema": {"type": "object", "properties": {}}}],
                "messages": [
                    {"role": "user", "content": "Where is PC?"},
                    {"role": "assistant", "content": [
                        {"type": "text", "text": "Let me look."},
                        {"type": "tool_use", "id": "toolu_01", "name": "trs80_state",
                         "input": {"what": ["cpu"]}}
                    ]},
                    {"role": "user", "content": [
                        {"type": "tool_result", "tool_use_id": "toolu_01",
                         "content": "PC=0049", "is_error": false}
                    ]}
                ]
            })
        );
    }

    /// A picture a tool returned goes back as an image block beside its text, which this
    /// format takes in a tool result. Every format had it replaced by a note.
    #[test]
    fn a_picture_goes_back_as_an_image_block() {
        let turns = vec![
            Turn::User("What is on the screen?".into()),
            Turn::Model {
                text: String::new(),
                calls: vec![Call {
                    id: "toolu_02".into(),
                    name: "trs80_screen".into(),
                    input: json!({"style": "png"}),
                }],
                sent: None,
            },
            Turn::Results(vec![Outcome {
                id: "toolu_02".into(),
                name: "trs80_screen".into(),
                text: "64x16".into(),
                error: false,
                picture: Some(crate::history::Picture {
                    mime: "image/png".into(),
                    base64: "iVBORw0KGgo=".into(),
                }),
            }]),
        ];
        let tools = tools();
        let b = body(&conversation(&turns, &tools, "anthropic"));
        let last = &b["messages"][2]["content"][0];
        assert_eq!(last["type"], "tool_result");
        assert_eq!(
            last["content"],
            json!([
                {"type": "text", "text": "64x16"},
                {"type": "image", "source": {"type": "base64", "media_type": "image/png",
                                             "data": "iVBORw0KGgo="}}
            ])
        );
    }

    #[test]
    fn a_reply_with_a_call_is_read_and_kept_as_it_was_sent() {
        let reply = br#"{"id":"msg_01","type":"message","role":"assistant","model":"claude-opus-5-5",
            "content":[{"type":"thinking","thinking":"hm","signature":"sig=="},
                       {"type":"text","text":"Checking."},
                       {"type":"tool_use","id":"toolu_9","name":"trs80_state","input":{"what":["cpu"]}}],
            "stop_reason":"tool_use","usage":{"input_tokens":10,"output_tokens":5}}"#;
        let a = read(reply, "anthropic").unwrap();
        assert_eq!(a.text, "Checking.");
        assert_eq!(a.stop, Stop::Calls);
        assert_eq!(
            a.calls,
            vec![Call {
                id: "toolu_9".into(),
                name: "trs80_state".into(),
                input: json!({"what": ["cpu"]})
            }]
        );
        // Back to Anthropic as it came, thinking signature and all.
        let turns = vec![Turn::User("hi".into()), a.turn()];
        let to_anthropic = body(&conversation(&turns, &[], "anthropic"));
        let content = &to_anthropic["messages"][1]["content"];
        assert_eq!(content[0]["signature"], "sig==");
        assert_eq!(content.as_array().unwrap().len(), 3);
        // The same turn, built for someone else, is only its text and calls.
        let elsewhere = Turn::Model {
            text: a.text.clone(),
            calls: a.calls.clone(),
            sent: Some(Sent {
                from: "openrouter".into(),
                message: json!({"role": "assistant", "content": "other"}),
            }),
        };
        let turns = vec![Turn::User("hi".into()), elsewhere];
        let rebuilt = body(&conversation(&turns, &[], "anthropic"));
        let content = rebuilt["messages"][1]["content"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(content.len(), 2);
        assert_eq!(content[1]["id"], "toolu_9");
    }

    #[test]
    fn why_it_stopped_is_read() {
        let cut = br#"{"content":[{"type":"text","text":"Here is the whole"}],"stop_reason":"max_tokens"}"#;
        assert_eq!(read(cut, "anthropic").unwrap().stop, Stop::CutOff);
        let done = br#"{"content":[{"type":"text","text":"Done."}],"stop_reason":"end_turn"}"#;
        assert_eq!(read(done, "anthropic").unwrap().stop, Stop::Done);
        let no = br#"{"content":[],"stop_reason":"refusal"}"#;
        assert_eq!(read(no, "anthropic").unwrap().stop, Stop::Refused);
        assert!(read(b"{}", "anthropic").is_err());
        assert!(read(b"<html>", "anthropic").is_err());
    }

    /// The API refuses an assistant turn with nothing in it, and nothing is lost by leaving one
    /// out: the user turns either side of it are joined.
    #[test]
    fn an_empty_reply_is_left_out() {
        let turns = vec![
            Turn::User("a".into()),
            Turn::Model {
                text: String::new(),
                calls: vec![],
                sent: Some(Sent {
                    from: "anthropic".into(),
                    message: json!({"role": "assistant", "content": []}),
                }),
            },
            Turn::User("b".into()),
        ];
        let b = body(&conversation(&turns, &[], "anthropic"));
        assert_eq!(b["messages"].as_array().unwrap().len(), 2);
        assert!(b.get("tools").is_none(), "no tools, no tools field");
    }

    /// A call whose arguments did not parse still goes back with an object, which is all the
    /// API takes there; its result says what was wrong.
    #[test]
    fn a_call_with_broken_arguments_still_goes_back_as_an_object() {
        let turns = vec![Turn::Model {
            text: String::new(),
            calls: vec![Call {
                id: "c".into(),
                name: "trs80_mem".into(),
                input: json!("{\"addr\": "),
            }],
            sent: None,
        }];
        let b = body(&conversation(&turns, &[], "anthropic"));
        assert_eq!(b["messages"][0]["content"][0]["input"], json!({}));
    }
}
