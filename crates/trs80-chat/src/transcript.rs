//! What the person sees of the conversation, and how much of it is sent.
//!
//! The transcript is not the history. The history is what a provider is sent, and holds every
//! call's arguments and every result in full; the transcript is what a person reads, and holds a
//! line for each call and the model's words split into prose and code, so a front end can show code
//! as code without parsing Markdown of its own.

use crate::history::{Call, Turn};
use crate::providers::Provider;

/// One part of the transcript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// What the person asked.
    You(String),
    /// What the model said, outside code.
    Prose(String),
    /// Code the model wrote, from a fenced block, without its fences.
    Code(String),
    /// A call the model made, in a line.
    Tool(String),
    /// Something the chat itself says.
    Note(String),
    /// Something that went wrong.
    Error(String),
}

/// What the model said, as rows: its prose, and each fenced block of code apart from it. A block
/// left open runs to the end, as it would in any Markdown reader.
pub fn said(text: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut part = String::new();
    let mut code = false;
    let flush = |part: &mut String, code: bool, rows: &mut Vec<Row>| {
        let text = part.trim_matches('\n');
        let text = if code { text } else { text.trim() };
        if !text.trim().is_empty() {
            rows.push(if code {
                Row::Code(text.to_string())
            } else {
                Row::Prose(text.to_string())
            });
        }
        part.clear();
    };
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            flush(&mut part, code, &mut rows);
            code = !code;
            continue;
        }
        part.push_str(line);
        part.push('\n');
    }
    flush(&mut part, code, &mut rows);
    rows
}

/// A call in a line: its name and its arguments, cut short if they are long.
pub fn summary(call: &Call) -> String {
    let args = match &call.input {
        serde_json::Value::Object(map) if map.is_empty() => String::new(),
        input => input.to_string(),
    };
    let line = format!("{} {args}", call.name);
    let line = line.trim_end();
    if line.chars().count() > 120 {
        format!("{}…", line.chars().take(119).collect::<String>())
    } else {
        line.to_string()
    }
}

/// How many characters of conversation a request to `provider` may carry, beside the system
/// prompt and the tools: about four to a token.
///
/// The cloud providers' models take far more than this, but a long conversation costs on every
/// request, and its oldest turns matter least. Ollama's is what its context leaves once the
/// instructions and the tools are taken out of it, and room for a reply half the longest a reply
/// may be, which few come near.
pub fn budget(provider: Provider, system_and_tools: usize) -> usize {
    match provider {
        Provider::Ollama => {
            let context = crate::ollama::CONTEXT as usize * 4;
            let reply = crate::providers::MAX_TOKENS as usize * 4 / 2;
            context.saturating_sub(reply + system_and_tools)
        }
        _ => 400_000,
    }
}

/// How large a turn is, as sent: near enough, in characters.
fn size(turn: &Turn) -> usize {
    match turn {
        Turn::User(text) => text.len(),
        Turn::Model { text, calls, sent } => {
            let built = text.len()
                + calls
                    .iter()
                    .map(|c| c.name.len() + c.input.to_string().len())
                    .sum::<usize>();
            // A reply that goes back as its provider sent it carries what it thought besides,
            // which its text does not. It may go either way, so it is weighed by the larger.
            sent.as_ref()
                .map_or(built, |s| built.max(s.message.to_string().len()))
        }
        // A picture counts at its encoded length, more than it costs, so a budget that
        // holds it holds the note a format without pictures sends in its place too.
        Turn::Results(outcomes) => outcomes
            .iter()
            .map(|o| o.text.len() + o.picture.as_ref().map_or(0, |p| p.base64.len()) + 16)
            .sum(),
    }
}

/// Where the part of `turns` that is sent begins: the oldest question from which everything fits
/// in `budget`.
///
/// Turns are dropped from the oldest end, whole, and what is kept always begins with a question,
/// so a call is never sent without its result or a result without its call. The latest question
/// is always kept, whatever its size.
pub fn kept_from(turns: &[Turn], budget: usize) -> usize {
    let mut total = 0;
    let mut from = turns.len();
    for (at, turn) in turns.iter().enumerate().rev() {
        total += size(turn);
        if matches!(turn, Turn::User(_)) {
            if total > budget && from < turns.len() {
                break;
            }
            from = at;
        }
    }
    from.min(turns.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Outcome;
    use serde_json::json;

    #[test]
    fn prose_and_code_are_told_apart() {
        let text = "Here is a loop:\n\n```asm\n\tLD\tB,10\nL:\tDJNZ\tL\n```\n\nIt counts down.\n";
        assert_eq!(
            said(text),
            [
                Row::Prose("Here is a loop:".into()),
                Row::Code("\tLD\tB,10\nL:\tDJNZ\tL".into()),
                Row::Prose("It counts down.".into()),
            ]
        );
        assert_eq!(
            said("```\nopen"),
            [Row::Code("open".into())],
            "a block left open runs to the end"
        );
        assert_eq!(said("  \n"), []);
        assert_eq!(said("Just words."), [Row::Prose("Just words.".into())]);
    }

    #[test]
    fn a_call_is_a_line() {
        let call = |input| Call {
            id: "1".into(),
            name: "trs80_mem".into(),
            input,
        };
        assert_eq!(summary(&call(json!({}))), "trs80_mem");
        assert_eq!(
            summary(&call(json!({"addr": "3C00h"}))),
            r#"trs80_mem {"addr":"3C00h"}"#
        );
        let long = summary(&call(json!({"data": "00".repeat(200)})));
        assert_eq!(long.chars().count(), 120);
        assert!(long.ends_with('…'));
    }

    /// A reply that goes back as its provider sent it is weighed as it goes, with the thinking it
    /// carries and its text does not. It was weighed by its text alone, so a history of long
    /// thinking was kept past the context it was trimmed to fit.
    #[test]
    fn a_reply_sent_back_whole_is_weighed_whole() {
        let thinking = "x".repeat(10_000);
        let turn = Turn::Model {
            text: "Done.".into(),
            calls: Vec::new(),
            sent: Some(crate::history::Sent {
                from: "ollama".into(),
                message: json!({"role": "assistant", "content": "Done.", "thinking": thinking}),
            }),
        };
        assert!(size(&turn) > 10_000, "{}", size(&turn));
    }

    fn question(text: &str) -> Turn {
        Turn::User(text.into())
    }

    fn calling(n: usize) -> [Turn; 2] {
        [
            Turn::Model {
                text: String::new(),
                calls: vec![Call {
                    id: n.to_string(),
                    name: "trs80_screen".into(),
                    input: json!({}),
                }],
                sent: None,
            },
            Turn::Results(vec![Outcome {
                id: n.to_string(),
                name: "trs80_screen".into(),
                text: "x".repeat(1000),
                error: false,
                picture: None,
            }]),
        ]
    }

    /// A long conversation keeps its newest questions whole, each with its calls and results,
    /// and drops the oldest.
    #[test]
    fn trimming_drops_whole_questions_from_the_oldest_end() {
        let mut turns = Vec::new();
        for n in 0..10 {
            turns.push(question(&format!("q{n}")));
            turns.extend(calling(n));
        }
        assert_eq!(kept_from(&turns, usize::MAX), 0);
        let from = kept_from(&turns, 3500);
        assert!(
            matches!(&turns[from], Turn::User(q) if q == "q7"),
            "{:?}",
            turns[from]
        );
        assert!(turns[from..].iter().map(size).sum::<usize>() <= 3500);
        // Never a result without its call, or a call without its result.
        for (at, turn) in turns.iter().enumerate().skip(from) {
            if matches!(turn, Turn::Results(_)) {
                assert!(matches!(turns[at - 1], Turn::Model { .. }));
            }
        }
    }

    #[test]
    fn the_latest_question_is_always_sent() {
        let turns = vec![question("old"), question(&"x".repeat(10_000))];
        assert_eq!(kept_from(&turns, 100), 1);
        assert_eq!(kept_from(&[], 100), 0);
    }

    /// Ollama's context has to hold the instructions, the tools, the conversation and the reply.
    #[test]
    fn ollamas_budget_is_what_its_context_leaves() {
        let cloud = budget(Provider::Anthropic, 20_000);
        let ollama = budget(Provider::Ollama, 20_000);
        assert!(ollama < cloud);
        assert_eq!(ollama, 16_384 * 4 - 8192 * 2 - 20_000);
        assert_eq!(budget(Provider::Ollama, 1_000_000), 0);
    }
}
