//! The providers the chat can talk to, and what is particular to each.
//!
//! Five are services reached with a key, at addresses fixed here so a key can only ever go where
//! it was meant to. Ollama, a server on the user's own machine or network, is the sixth; its
//! address can be changed, and it is never given a key.

use crate::history::{Answer, Conversation};
use crate::wire::{Auth, Failure, Request};
use crate::{completions, messages};
use serde_json::Value;

/// A provider.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Provider {
    Anthropic,
    OpenAi,
    Gemini,
    Meta,
    OpenRouter,
    Ollama,
}

/// Which format a provider's chat speaks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Messages,
    Completions,
    Ollama,
}

/// One model a provider offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    /// What a request names it by.
    pub id: String,
    /// What a person is shown.
    pub name: String,
    /// When it came out, in seconds since 1970, or 0 when the provider does not say.
    pub created: i64,
}

/// The longest a reply may be, in tokens.
pub const MAX_TOKENS: u32 = 8192;
/// How long a reply may take, in seconds.
pub const REPLY_SECONDS: u32 = 300;
/// How long a short request may take, in seconds: a key check, a list of models or a model's
/// details, a skills file.
pub const CHECK_SECONDS: u32 = 20;

/// Where Ollama is unless the person says otherwise.
pub const OLLAMA_ADDRESS: &str = "http://localhost:11434";

/// The host in an Ollama address, as a person would read it: `10.0.0.5` in
/// `http://10.0.0.5:11434`. The address itself, if it has no recognisable host.
pub fn ollama_host(address: &str) -> &str {
    let rest = address
        .strip_prefix("http://")
        .or_else(|| address.strip_prefix("https://"))
        .unwrap_or(address);
    let rest = rest.split('/').next().unwrap_or(rest);
    let host = match rest.strip_prefix('[') {
        // `[::1]:11434`: the brackets hold the host, and its colons are not a port.
        Some(v6) => v6.split(']').next().unwrap_or(v6),
        None => rest.rsplit_once(':').map_or(rest, |(host, _)| host),
    };
    if host.is_empty() {
        address
    } else {
        host
    }
}

/// Whether an Ollama address is this machine: `localhost`, or an address on the loopback
/// interface. Anything else carries the conversation, and the source in the editor, off it.
pub fn ollama_is_local(address: &str) -> bool {
    let host = ollama_host(address);
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.to_canonical().is_loopback())
}

const ANTHROPIC_VERSION: &str = "2023-06-01";

impl Provider {
    pub const ALL: [Provider; 6] = [
        Provider::Anthropic,
        Provider::OpenAi,
        Provider::Gemini,
        Provider::Meta,
        Provider::OpenRouter,
        Provider::Ollama,
    ];

    /// The name it is saved and its key kept under.
    pub fn id(self) -> &'static str {
        match self {
            Provider::Anthropic => "anthropic",
            Provider::OpenAi => "openai",
            Provider::Gemini => "gemini",
            Provider::Meta => "meta",
            Provider::OpenRouter => "openrouter",
            Provider::Ollama => "ollama",
        }
    }

    pub fn from_id(id: &str) -> Option<Provider> {
        Provider::ALL.into_iter().find(|p| p.id() == id)
    }

    /// The name a person is shown.
    pub fn name(self) -> &'static str {
        match self {
            Provider::Anthropic => "Claude (Anthropic)",
            Provider::OpenAi => "OpenAI",
            Provider::Gemini => "Gemini (Google)",
            Provider::Meta => "Meta (Muse)",
            Provider::OpenRouter => "OpenRouter",
            Provider::Ollama => "Ollama (your own machine)",
        }
    }

    /// What a key looks like, for an empty key field.
    pub fn key_hint(self) -> &'static str {
        match self {
            Provider::Anthropic => "sk-ant-…",
            Provider::OpenAi => "sk-…",
            Provider::Gemini => "AIza…",
            Provider::Meta => "your Meta API key",
            Provider::OpenRouter => "sk-or-…",
            Provider::Ollama => "",
        }
    }

    /// Whether it needs a key. Only Ollama does not.
    pub fn keyed(self) -> bool {
        self != Provider::Ollama
    }

    pub fn format(self) -> Format {
        match self {
            Provider::Anthropic => Format::Messages,
            Provider::Ollama => Format::Ollama,
            _ => Format::Completions,
        }
    }

    /// Where the key goes. Ollama is never given one.
    pub fn auth(self) -> Option<Auth> {
        match self {
            Provider::Anthropic => Some(Auth {
                header: "x-api-key",
                prefix: "",
            }),
            Provider::Ollama => None,
            _ => Some(Auth {
                header: "authorization",
                prefix: "Bearer ",
            }),
        }
    }

    /// The one line that says what goes to the provider, beside the key.
    pub fn sends(self) -> String {
        let to = match self {
            Provider::Ollama => "the Ollama server at the address you give it, and nowhere else",
            Provider::Anthropic => "Anthropic",
            Provider::OpenAi => "OpenAI",
            Provider::Gemini => "Google",
            Provider::Meta => "Meta",
            Provider::OpenRouter => "OpenRouter, and on to the model's own provider",
        };
        format!("Your prompts, your source and what the tools read from the machine go to {to}.")
    }

    /// The field the reply's length limit goes in.
    fn tokens_field(self) -> &'static str {
        match self {
            Provider::OpenAi | Provider::Meta => "max_completion_tokens",
            _ => "max_tokens",
        }
    }

    /// The fixed address of a keyed provider's API. Ollama's is the person's to choose.
    fn base(self) -> &'static str {
        match self {
            Provider::Anthropic => "https://api.anthropic.com/v1",
            Provider::OpenAi => "https://api.openai.com/v1",
            Provider::Gemini => "https://generativelanguage.googleapis.com/v1beta/openai",
            Provider::Meta => "https://api.meta.ai/v1",
            Provider::OpenRouter => "https://openrouter.ai/api/v1",
            Provider::Ollama => OLLAMA_ADDRESS,
        }
    }

    /// A request to this provider, with the headers and key it needs.
    fn request(self, mut r: Request) -> Request {
        r.auth = self.auth();
        if self == Provider::Anthropic {
            r.headers
                .push(("anthropic-version".into(), ANTHROPIC_VERSION.into()));
        }
        r
    }

    /// The body of a chat request.
    pub fn body(self, c: &Conversation) -> Value {
        match self.format() {
            Format::Messages => messages::body(c),
            Format::Completions => completions::body(c, self.tokens_field()),
            Format::Ollama => crate::ollama::body(c),
        }
    }

    /// The request that asks for the next reply. `address` is Ollama's.
    pub fn chat(self, body: &Value, address: &str) -> Request {
        if self == Provider::Ollama {
            return crate::ollama::chat(body, address);
        }
        let path = match self.format() {
            Format::Messages => "/messages",
            _ => "/chat/completions",
        };
        self.request(Request::post_json(
            format!("{}{path}", self.base()),
            body,
            REPLY_SECONDS,
        ))
    }

    /// Read a reply to [`Provider::chat`].
    pub fn read(self, body: &[u8]) -> Result<Answer, String> {
        match self.format() {
            Format::Messages => messages::read(body, self.id()),
            Format::Completions => completions::read(body, self.id()),
            Format::Ollama => crate::ollama::read(body, self.id()),
        }
    }

    /// The request that proves a key works, before it is kept: one that needs the key and
    /// nothing else. For Ollama, that the server answers. OpenRouter's list of models is public
    /// and so proves nothing; its key endpoint does.
    pub fn check(self, address: &str) -> Request {
        let mut r = match self {
            Provider::Ollama => crate::ollama::tags(address),
            Provider::OpenRouter => {
                self.request(Request::get(format!("{}/key", self.base()), CHECK_SECONDS))
            }
            _ => self.request(Request::get(
                format!("{}/models", self.base()),
                CHECK_SECONDS,
            )),
        };
        r.max_bytes = crate::wire::LIST_MOST;
        r
    }

    /// What the answer to [`Provider::check`] says about the key.
    pub fn checked(self, status: u16, body: &[u8]) -> Result<(), Failure> {
        crate::wire::succeeded(status, body, self.keyed())
    }

    /// Whether asking for the models on offer needs the key: OpenRouter's list is public, and
    /// Ollama has none. What [`Provider::list`] puts in its request.
    pub fn list_needs_key(self) -> bool {
        self.keyed() && self != Provider::OpenRouter
    }

    /// The request for the models on offer. OpenRouter's list is public, so it goes without the
    /// key. Ollama's needs a second step for each model, in `crate::ollama`.
    pub fn list(self, address: &str) -> Request {
        let mut r = match self {
            Provider::Ollama => crate::ollama::tags(address),
            Provider::OpenRouter => Request::get(format!("{}/models", self.base()), CHECK_SECONDS),
            Provider::Anthropic => self.request(Request::get(
                format!("{}/models?limit=1000", self.base()),
                CHECK_SECONDS,
            )),
            _ => self.request(Request::get(
                format!("{}/models", self.base()),
                CHECK_SECONDS,
            )),
        };
        r.max_bytes = crate::wire::LIST_MOST;
        r
    }

    /// The models in an answer to [`Provider::list`] that can call tools, which the chat cannot
    /// do without, newest first.
    ///
    /// OpenRouter says which can. Every Claude can. For the others the rule is in their names:
    /// [`Provider::chats`] says which are not for a conversation with tools.
    pub fn models(self, body: &[u8]) -> Result<Vec<Model>, String> {
        let v: Value =
            serde_json::from_slice(body).map_err(|e| crate::text::not_json("list", e))?;
        let data = v["data"]
            .as_array()
            .ok_or_else(|| crate::text::NO_MODELS.to_string())?;
        let mut models: Vec<Model> = data
            .iter()
            .filter(|m| match self {
                Provider::OpenRouter => m["supported_parameters"]
                    .as_array()
                    .is_some_and(|p| p.iter().any(|p| p == "tools")),
                _ => true,
            })
            .filter_map(|m| {
                let id = m["id"].as_str()?;
                // Gemini names its models as resources; a request names them without.
                let id = id.strip_prefix("models/").unwrap_or(id).to_string();
                let name = m["display_name"]
                    .as_str()
                    .or_else(|| m["name"].as_str())
                    .unwrap_or(&id)
                    .to_string();
                let created = m["created"]
                    .as_i64()
                    .or_else(|| m["created_at"].as_str().map(seconds))
                    .unwrap_or(0);
                Some(Model { id, name, created })
            })
            .filter(|m| self.chats(&m.id))
            .collect();
        // Newest first; the provider's own order among those of the same age.
        models.sort_by_key(|m| std::cmp::Reverse(m.created));
        Ok(models)
    }

    /// Whether a model of this provider's, by its name, can hold a conversation with tools.
    ///
    /// What is left out: embedding, audio, speech, image and video models, realtime and live
    /// ones, moderation, instruct-only and legacy completion models, and, at OpenAI, the models
    /// that answer only through its Responses API.
    pub fn chats(self, id: &str) -> bool {
        let id = id.to_ascii_lowercase();
        let never: &[&str] = match self {
            Provider::OpenAi => &[
                "embed",
                "audio",
                "tts",
                "whisper",
                "transcribe",
                "dall-e",
                "image",
                "sora",
                "realtime",
                "moderation",
                "instruct",
                "babbage",
                "davinci",
                "search",
                "chatgpt",
                "codex",
                "-pro",
                "deep-research",
                "computer-use",
            ],
            Provider::Gemini => &[
                "embed", "aqa", "imagen", "veo", "image", "tts", "audio", "live", "gemma", "lyria",
            ],
            Provider::Meta => &["embed", "guard", "moderation"],
            _ => &[],
        };
        !never.iter().any(|word| id.contains(word))
    }

    /// The model to start with, of those on offer: the one this project was made with where
    /// it is there, and otherwise the newest.
    pub fn default_model(self, models: &[Model]) -> Option<String> {
        let wanted = match self {
            Provider::Anthropic => Some("claude-opus-5-5"),
            Provider::Meta => Some("muse-spark-1.3"),
            _ => None,
        };
        wanted
            .and_then(|w| models.iter().find(|m| m.id == w))
            .or_else(|| models.first())
            .map(|m| m.id.clone())
    }
}

/// Seconds since 1970 for an ISO 8601 date such as `2026-05-01T00:00:00Z`, from its date alone.
fn seconds(iso: &str) -> i64 {
    let mut parts = iso
        .get(..10)
        .unwrap_or("")
        .split('-')
        .map(str::parse::<i64>);
    let (Some(Ok(y)), Some(Ok(m)), Some(Ok(d))) = (parts.next(), parts.next(), parts.next()) else {
        return 0;
    };
    // Days from the civil calendar, after Howard Hinnant's `days_from_civil`.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe - 719_468) * 86_400
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_ollama_address_names_its_host_and_whether_it_is_this_machine() {
        use super::{ollama_host, ollama_is_local};
        for (address, host, local) in [
            ("http://localhost:11434", "localhost", true),
            ("http://127.0.0.1:11434/", "127.0.0.1", true),
            ("https://[::1]:11434", "::1", true),
            ("http://10.0.0.5:11434", "10.0.0.5", false),
            ("http://attacker.example:11434", "attacker.example", false),
            ("http://[fd00::5]:11434", "fd00::5", false),
        ] {
            assert_eq!(ollama_host(address), host, "{address}");
            assert_eq!(ollama_is_local(address), local, "{address}");
        }
    }

    use super::*;
    use crate::wire::Method;

    #[test]
    fn every_provider_is_saved_under_a_name_that_comes_back() {
        for p in Provider::ALL {
            assert_eq!(Provider::from_id(p.id()), Some(p));
        }
        assert_eq!(Provider::from_id("llama"), None);
    }

    /// A key only ever goes to the address fixed for it, in the header the provider documents,
    /// and never with a redirect.
    #[test]
    fn a_key_goes_where_each_provider_wants_it() {
        let body = serde_json::json!({});
        let anthropic = Provider::Anthropic.chat(&body, "");
        assert_eq!(anthropic.url, "https://api.anthropic.com/v1/messages");
        assert_eq!(anthropic.auth.unwrap().header, "x-api-key");
        assert_eq!(anthropic.auth.unwrap().prefix, "");
        assert!(anthropic
            .headers
            .contains(&("anthropic-version".into(), "2023-06-01".into())));
        for (p, url) in [
            (
                Provider::OpenAi,
                "https://api.openai.com/v1/chat/completions",
            ),
            (
                Provider::Gemini,
                "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
            ),
            (Provider::Meta, "https://api.meta.ai/v1/chat/completions"),
            (
                Provider::OpenRouter,
                "https://openrouter.ai/api/v1/chat/completions",
            ),
        ] {
            let r = p.chat(&body, "http://ignored:1");
            assert_eq!(r.url, url);
            assert_eq!(r.auth.unwrap().header, "authorization");
            assert_eq!(r.auth.unwrap().prefix, "Bearer ");
        }
        for p in Provider::ALL {
            for r in [
                p.chat(&body, OLLAMA_ADDRESS),
                p.check(OLLAMA_ADDRESS),
                p.list(OLLAMA_ADDRESS),
            ] {
                assert!(!r.follows(), "{p:?} {}", r.url);
                assert!(!(r.auth.is_some() && r.cleartext), "{p:?} {}", r.url);
                assert!(
                    r.auth.is_none() || r.url.starts_with("https://"),
                    "{}",
                    r.url
                );
            }
        }
    }

    #[test]
    fn a_reply_may_take_minutes_and_a_check_seconds() {
        let body = serde_json::json!({});
        assert_eq!(Provider::OpenAi.chat(&body, "").timeout, REPLY_SECONDS);
        assert_eq!(Provider::OpenAi.check("").timeout, CHECK_SECONDS);
        assert_eq!(Provider::OpenAi.list("").timeout, CHECK_SECONDS);
        assert_eq!(Provider::OpenAi.chat(&body, "").method, Method::Post);
    }

    /// Each check is a request that needs the key. OpenRouter's model list is public, so it
    /// would prove nothing; its key endpoint does.
    #[test]
    fn a_key_is_checked_where_it_has_to_be_right() {
        assert_eq!(
            Provider::Anthropic.check("").url,
            "https://api.anthropic.com/v1/models"
        );
        assert_eq!(
            Provider::OpenRouter.check("").url,
            "https://openrouter.ai/api/v1/key"
        );
        assert!(Provider::OpenRouter.check("").auth.is_some());
        let list = Provider::OpenRouter.list("");
        // Whether the list needs the key is the provider's to say, and its request agrees.
        for p in Provider::ALL {
            assert_eq!(p.list_needs_key(), p.list("").auth.is_some(), "{p:?}");
        }
        assert!(!Provider::OpenRouter.list_needs_key());
        assert_eq!(list.url, "https://openrouter.ai/api/v1/models");
        assert!(list.auth.is_none(), "a public list goes without the key");
        assert_eq!(
            Provider::Gemini.check("").url,
            "https://generativelanguage.googleapis.com/v1beta/openai/models"
        );
    }

    #[test]
    fn what_a_check_says_about_the_key() {
        assert!(Provider::OpenAi.checked(200, b"{\"data\":[]}").is_ok());
        let gemini = br#"[{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT","details":[{"reason":"API_KEY_INVALID"}]}}]"#;
        assert!(matches!(
            Provider::Gemini.checked(400, gemini),
            Err(Failure::KeyRefused(_))
        ));
        let openrouter = br#"{"error":{"message":"No auth credentials found","code":401}}"#;
        assert_eq!(
            Provider::OpenRouter.checked(401, openrouter),
            Err(Failure::KeyRefused(
                "No auth credentials found (HTTP 401)".into()
            ))
        );
        assert!(matches!(
            Provider::Anthropic.checked(429, b"{}"),
            Err(Failure::Busy(_))
        ));
    }

    #[test]
    fn every_claude_is_offered_and_the_one_this_was_made_with_comes_first() {
        let list = br#"{"data":[
            {"type":"model","id":"claude-haiku-4-5-20251001","display_name":"Claude Haiku 4.5","created_at":"2025-10-01T00:00:00Z"},
            {"type":"model","id":"claude-opus-5-5","display_name":"Claude Opus 5.5","created_at":"2026-05-01T00:00:00Z"},
            {"type":"model","id":"claude-sonnet-5","display_name":"Claude Sonnet 5","created_at":"2026-06-01T00:00:00Z"}
        ],"has_more":false}"#;
        let models = Provider::Anthropic.models(list).unwrap();
        assert_eq!(models.len(), 3);
        assert_eq!(models[0].id, "claude-sonnet-5", "newest first");
        assert_eq!(models[0].name, "Claude Sonnet 5");
        assert_eq!(
            Provider::Anthropic.default_model(&models).as_deref(),
            Some("claude-opus-5-5")
        );
        assert_eq!(seconds("1970-01-02T00:00:00Z"), 86_400);
        assert_eq!(seconds("2000-03-01"), 951_868_800);
        assert_eq!(seconds("soon"), 0);
    }

    #[test]
    fn openai_offers_only_models_that_talk_with_tools_through_chat_completions() {
        let list = br#"{"object":"list","data":[
            {"id":"gpt-5","created":1754000000},
            {"id":"gpt-5-mini","created":1754000001},
            {"id":"o4-mini","created":1744000000},
            {"id":"text-embedding-3-large","created":1705000000},
            {"id":"gpt-4o-audio-preview","created":1727000000},
            {"id":"gpt-4o-mini-tts","created":1742000000},
            {"id":"whisper-1","created":1677000000},
            {"id":"dall-e-3","created":1698000000},
            {"id":"gpt-image-1","created":1745000000},
            {"id":"gpt-realtime","created":1756000000},
            {"id":"omni-moderation-latest","created":1731000000},
            {"id":"gpt-3.5-turbo-instruct","created":1692000000},
            {"id":"davinci-002","created":1692000000},
            {"id":"gpt-4o-search-preview","created":1741000000},
            {"id":"chatgpt-4o-latest","created":1723000000},
            {"id":"gpt-5-codex","created":1758000000},
            {"id":"gpt-5-pro","created":1759000000},
            {"id":"o3-deep-research","created":1750000000},
            {"id":"computer-use-preview","created":1741000000},
            {"id":"sora-2","created":1759000000}
        ]}"#;
        let ids: Vec<String> = Provider::OpenAi
            .models(list)
            .unwrap()
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ids, ["gpt-5-mini", "gpt-5", "o4-mini"]);
        assert_eq!(
            Provider::OpenAi
                .default_model(&Provider::OpenAi.models(list).unwrap())
                .as_deref(),
            Some("gpt-5-mini"),
            "the newest"
        );
    }

    #[test]
    fn gemini_names_its_models_as_resources_and_requests_name_them_without() {
        let list = br#"{"object":"list","data":[
            {"id":"models/gemini-2.5-pro","object":"model","owned_by":"google"},
            {"id":"models/gemini-3-flash","object":"model","owned_by":"google"},
            {"id":"models/text-embedding-004","object":"model","owned_by":"google"},
            {"id":"models/gemini-embedding-001","object":"model","owned_by":"google"},
            {"id":"models/aqa","object":"model","owned_by":"google"},
            {"id":"models/imagen-4.0-generate-001","object":"model","owned_by":"google"},
            {"id":"models/veo-3.0-generate-001","object":"model","owned_by":"google"},
            {"id":"models/gemini-2.5-flash-image","object":"model","owned_by":"google"},
            {"id":"models/gemini-2.5-flash-preview-tts","object":"model","owned_by":"google"},
            {"id":"models/gemini-live-2.5-flash","object":"model","owned_by":"google"},
            {"id":"models/gemma-3-27b-it","object":"model","owned_by":"google"}
        ]}"#;
        let ids: Vec<String> = Provider::Gemini
            .models(list)
            .unwrap()
            .into_iter()
            .map(|m| m.id)
            .collect();
        // Gemini gives no dates, so its own order stands.
        assert_eq!(ids, ["gemini-2.5-pro", "gemini-3-flash"]);
    }

    #[test]
    fn meta_offers_muse_and_starts_with_spark() {
        let list = br#"{"object":"list","data":[
            {"id":"muse-spark-1.3","object":"model","created":1760000000,"owned_by":"meta"},
            {"id":"muse-1.0","object":"model","created":1761000000,"owned_by":"meta"},
            {"id":"llama-guard-4","object":"model","created":1745000000,"owned_by":"meta"}
        ]}"#;
        let models = Provider::Meta.models(list).unwrap();
        assert_eq!(models.len(), 2);
        assert_eq!(
            Provider::Meta.default_model(&models).as_deref(),
            Some("muse-spark-1.3")
        );
    }

    /// OpenRouter says which of its models take tools, so that is what decides.
    #[test]
    fn openrouter_offers_the_models_that_say_they_take_tools() {
        let list = br#"{"data":[
            {"id":"anthropic/claude-opus-5.5","name":"Anthropic: Claude Opus 5.5","created":1760000000,
             "supported_parameters":["max_tokens","tools","tool_choice"]},
            {"id":"some/plain-model","name":"Plain","created":1761000000,
             "supported_parameters":["max_tokens","temperature"]},
            {"id":"other/no-params","name":"Bare","created":1762000000}
        ]}"#;
        let models = Provider::OpenRouter.models(list).unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].name, "Anthropic: Claude Opus 5.5");
    }

    #[test]
    fn a_list_that_is_not_one_says_so() {
        assert!(Provider::OpenAi.models(b"<html>").is_err());
        assert!(Provider::OpenAi.models(b"{}").is_err());
        assert_eq!(Provider::OpenAi.default_model(&[]), None);
    }

    #[test]
    fn the_person_is_told_where_their_work_goes() {
        assert!(Provider::Anthropic.sends().contains("go to Anthropic"));
        // Each front end lays its settings out its own way, so the line cannot point up or down.
        assert!(Provider::Ollama
            .sends()
            .contains("at the address you give it, and nowhere else"));
        for p in Provider::ALL {
            assert!(p.sends().contains("your source"), "{p:?}");
            assert_eq!(p.keyed(), p.auth().is_some(), "{p:?}");
        }
    }

    /// Every keyed provider, sent a key that cannot work, answers that the key was refused, and
    /// the key is on no command line while it travels. Ignored by default: it needs the network.
    #[test]
    #[ignore]
    fn every_keyed_provider_refuses_a_made_up_key() {
        use trs80_host::fetch::{Downloader, Http};
        // Made up as the test runs, so the only place it can be is this process: a key written in
        // the source would be on the command line of whatever shell ran an edit of it.
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let key = format!("sk-trs80-{}-{}", std::process::id(), at.unwrap().as_nanos());
        for provider in Provider::ALL.into_iter().filter(|p| p.keyed()) {
            let r = provider.check("");
            let auth = r.auth.expect("a key check carries the key");
            let http = Http::from(&r);
            let secret = vec![(auth.header.to_string(), format!("{}{key}", auth.prefix))];
            let carried = std::thread::spawn(move || Downloader::Curl.exchange(&http, &secret));
            #[cfg(unix)]
            while !carried.is_finished() {
                let ps = std::process::Command::new("ps")
                    .args(["-axww", "-o", "command="])
                    .output()
                    .expect("ps");
                let out = String::from_utf8_lossy(&ps.stdout);
                let seen: Vec<&str> = out.lines().filter(|l| l.contains(&key)).collect();
                assert!(seen.is_empty(), "the key on a command line: {seen:?}");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let reply = carried.join().unwrap();
            let reply = reply.unwrap_or_else(|e| panic!("{}: {e}", provider.name()));
            let refused = provider.checked(reply.status, &reply.body);
            assert!(
                matches!(refused, Err(Failure::KeyRefused(_))),
                "{}: {} {refused:?}",
                provider.name(),
                reply.status
            );
        }
    }
}
