//! The conversation, kept in a form that belongs to no provider.
//!
//! A conversation can move from one provider to another halfway, so what was said is kept as
//! plain turns: what the person said, what the model said and called, and what each call came to.
//! Each model reply is also kept exactly as its provider sent it, because a provider can put more
//! in a reply than text and calls and expect to see it again: Gemini signs its thinking and
//! refuses a tool loop that drops the signature, and OpenRouter wants a reasoning model's details
//! back. That copy goes back to whoever sent it, and anyone else gets the plain turn.

use serde_json::{json, Map, Value};

/// A tool the model may call: its name, what it is for, and a JSON Schema for what it takes.
#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    pub name: String,
    pub description: String,
    pub schema: Value,
}

/// One call the model made.
///
/// `input` is what it passed, which is meant to be a JSON object. Arguments a provider sent as
/// text that would not parse are kept as that text, so the call can be answered with what was
/// wrong rather than dropped.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub id: String,
    pub name: String,
    pub input: Value,
}

/// What a call came to, sent back to the model as the call's result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub id: String,
    pub name: String,
    pub text: String,
    pub error: bool,
    /// A picture the call returned, such as the screen as a PNG, for a format that can send
    /// one in a tool result. The others say in the text that there was one.
    pub picture: Option<Picture>,
}

impl Outcome {
    /// A call answered with `text`.
    pub fn ok(call: &Call, text: String) -> Outcome {
        Outcome {
            id: call.id.clone(),
            name: call.name.clone(),
            text,
            error: false,
            picture: None,
        }
    }

    /// A call refused or failed, saying why.
    pub fn failed(call: &Call, why: &str) -> Outcome {
        Outcome {
            error: true,
            ..Outcome::ok(call, why.to_string())
        }
    }
}

/// An image, as the tool sent it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub mime: String,
    pub base64: String,
}

/// What a format that cannot send a picture says in its place.
pub(crate) const NO_PICTURE: &str =
    "[a picture, which this chat cannot show you: read the screen as text or blocks instead]";

impl Outcome {
    /// The result as a format with no flag for a failed call, and no way to send a picture,
    /// sends it: said to have failed when it did, so the model never takes a refusal for a
    /// result, and with a note where a picture was.
    pub(crate) fn marked(&self) -> String {
        let text = match (&self.picture, self.text.is_empty()) {
            (None, _) => self.text.clone(),
            (Some(_), true) => NO_PICTURE.to_string(),
            (Some(_), false) => format!("{}\n{NO_PICTURE}", self.text),
        };
        if self.error {
            format!("Error: {text}")
        } else {
            text
        }
    }
}

/// A reply exactly as a provider sent it, to send back to that provider.
#[derive(Clone, Debug, PartialEq)]
pub struct Sent {
    /// Which provider sent it.
    pub from: String,
    /// The message, as it goes back.
    pub message: Value,
}

/// One turn of the conversation.
#[derive(Clone, Debug, PartialEq)]
pub enum Turn {
    /// What the person said.
    User(String),
    /// What the model said, the calls it made, and the reply as it was sent.
    Model {
        text: String,
        calls: Vec<Call>,
        sent: Option<Sent>,
    },
    /// What the calls of the turn before came to, one for each.
    Results(Vec<Outcome>),
}

impl Turn {
    /// A model turn with nothing in it, which every format refuses to be sent and nothing is
    /// lost by leaving out.
    pub(crate) fn is_empty_reply(&self) -> bool {
        matches!(self, Turn::Model { text, calls, .. } if text.trim().is_empty() && calls.is_empty())
    }
}

/// Why the model stopped.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stop {
    /// It has said all it is going to say.
    Done,
    /// It is waiting for the results of its calls.
    Calls,
    /// It reached the output limit part of the way through.
    CutOff,
    /// It declined to answer.
    Refused,
}

/// A reply, read.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub text: String,
    pub calls: Vec<Call>,
    pub stop: Stop,
    pub sent: Sent,
}

impl Answer {
    /// The reply as a turn of the conversation.
    pub fn turn(&self) -> Turn {
        Turn::Model {
            text: self.text.clone(),
            calls: self.calls.clone(),
            sent: Some(self.sent.clone()),
        }
    }
}

/// What the calls in a reply that was cut off are answered with. They are answered rather than
/// dropped, because every provider refuses a history with a call that has no result; and their
/// arguments may have been cut off with the rest, so they are not run.
pub const CUT_OFF: &str = "cut off at the output limit; work in smaller pieces";

/// Everything one request is built from.
#[derive(Clone, Copy, Debug)]
pub struct Conversation<'a> {
    pub model: &'a str,
    pub system: &'a str,
    pub tools: &'a [Tool],
    pub turns: &'a [Turn],
    /// The most the reply may hold, in tokens.
    pub max_tokens: u32,
    /// Who the request goes to. A reply that came from there goes back as it was sent.
    pub to: &'a str,
}

/// One turn as a format writes it, from [`Conversation::replay`].
#[derive(Clone, Copy, Debug)]
pub(crate) enum Replay<'a> {
    /// What the person said.
    User(&'a str),
    /// A reply the provider being asked sent, to go back exactly as it came.
    Sent(&'a Value),
    /// A reply from another provider, or one kept from before replies were: its text and calls.
    Model { text: &'a str, calls: &'a [Call] },
    /// What the calls of the turn before came to.
    Results(&'a [Outcome]),
}

impl Conversation<'_> {
    /// The turns to send, in order, as every format sends them: an empty reply left out, and a
    /// reply handed back as it came when it came from the provider being asked. Each format
    /// wrote this rule out for itself.
    pub(crate) fn replay(&self) -> impl Iterator<Item = Replay<'_>> {
        self.turns
            .iter()
            .filter(|turn| !turn.is_empty_reply())
            .map(|turn| match turn {
                Turn::User(text) => Replay::User(text),
                Turn::Model {
                    sent: Some(sent), ..
                } if sent.from == self.to => Replay::Sent(&sent.message),
                Turn::Model { text, calls, .. } => Replay::Model { text, calls },
                Turn::Results(outcomes) => Replay::Results(outcomes),
            })
    }
}

/// The tools as the function list the Chat Completions format and Ollama both take.
pub(crate) fn function_tools(tools: &[Tool]) -> Value {
    tools
        .iter()
        .map(|t| {
            json!({"type": "function", "function": {
                "name": t.name, "description": t.description, "parameters": t.schema,
            }})
        })
        .collect()
}

/// A reply's body as JSON, or why it is not.
pub(crate) fn parse_reply(body: &[u8]) -> Result<Value, String> {
    serde_json::from_slice(body).map_err(|e| crate::text::not_json("reply", e))
}

/// The fields of a reply's message named in `keys`: what goes back to the provider that sent it.
pub(crate) fn kept(message: &Map<String, Value>, keys: &[&str]) -> Map<String, Value> {
    message
        .iter()
        .filter(|(k, _)| keys.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// A call's id as it came, or one made up for the `n`th call when it came empty or without one.
pub(crate) fn given_or_made_id(raw: &Value, n: usize) -> String {
    raw.as_str()
        .filter(|id| !id.is_empty())
        .map(String::from)
        .unwrap_or_else(|| made_up_id(n))
}

/// The arguments of a call as a provider sent them: an object, or text holding one. Text that
/// does not parse is kept as text, for the call to be answered with what was wrong.
pub(crate) fn arguments(raw: &Value) -> Value {
    match raw {
        Value::String(text) if text.trim().is_empty() => Value::Object(Default::default()),
        Value::String(text) => serde_json::from_str(text).unwrap_or_else(|_| raw.clone()),
        Value::Null => Value::Object(Default::default()),
        other => other.clone(),
    }
}

/// A made-up id for a call that came without one, unique within its reply.
pub(crate) fn made_up_id(n: usize) -> String {
    format!("call_{n}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An outcome answers its call by the call's id and name, with no picture: five places built
    /// one by hand.
    #[test]
    fn an_outcome_answers_its_call() {
        let call = Call {
            id: "c1".into(),
            name: "trs80_screen".into(),
            input: json!({}),
        };
        let ok = Outcome::ok(&call, "READY".into());
        assert_eq!((ok.id.as_str(), ok.name.as_str()), ("c1", "trs80_screen"));
        assert_eq!(
            (ok.text.as_str(), ok.error, ok.picture),
            ("READY", false, None)
        );
        let failed = Outcome::failed(&call, "no");
        assert_eq!((failed.text.as_str(), failed.error), ("no", true));
    }
    use serde_json::json;

    #[test]
    fn arguments_come_as_an_object_or_as_text_holding_one() {
        assert_eq!(arguments(&json!({"a": 1})), json!({"a": 1}));
        assert_eq!(arguments(&json!(r#"{"a": 1}"#)), json!({"a": 1}));
        assert_eq!(arguments(&json!("")), json!({}));
        assert_eq!(arguments(&Value::Null), json!({}));
        // Text cut off part way is kept, for the call to be told what was wrong.
        assert_eq!(arguments(&json!(r#"{"a": "#)), json!(r#"{"a": "#));
    }

    #[test]
    fn a_reply_with_nothing_in_it_is_known() {
        let empty = Turn::Model {
            text: " \n".into(),
            calls: vec![],
            sent: None,
        };
        assert!(empty.is_empty_reply());
        let called = Turn::Model {
            text: String::new(),
            calls: vec![Call {
                id: "1".into(),
                name: "trs80_state".into(),
                input: json!({}),
            }],
            sent: None,
        };
        assert!(!called.is_empty_reply());
        assert!(!Turn::User(String::new()).is_empty_reply());
    }
}
