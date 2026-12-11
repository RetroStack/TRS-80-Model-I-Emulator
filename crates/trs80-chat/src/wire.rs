//! What goes to the front end to be carried, and what can become of it.

/// How a request is sent.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Method {
    Get,
    Post,
}

/// Where a key goes in a request, without the key.
///
/// The front end puts `prefix` and then the key into the header named `header`. Rust never holds
/// the key, so nothing here can write it down or send it anywhere else.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Auth {
    pub header: &'static str,
    pub prefix: &'static str,
}

/// One request for the front end to carry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub method: Method,
    pub url: String,
    /// Headers that may be shown or kept. The key is never one of them.
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    /// Seconds the whole exchange may take.
    pub timeout: u32,
    /// Where the key goes, for a request that needs one.
    pub auth: Option<Auth>,
    /// Whether a redirect may be followed. See [`Request::follows`].
    pub follow: bool,
    /// Whether plain `http://` may be used, for a server on the user's own machine or network.
    pub cleartext: bool,
    /// The most the answer may be, in bytes. A carrier stops reading past it and fails, so a
    /// hostile or broken server cannot fill the memory of whatever carries it.
    pub max_bytes: u64,
}

/// The most a reply, or anything else not given its own ceiling, may be: a conversation's
/// answer is pages of text, and a reasoning model's can be long.
pub const REPLY_MOST: u64 = 32 << 20;

/// The most a list of models, a model's details or a key check may be. OpenRouter's public
/// list names hundreds of models with their prices, so this is generous.
pub const LIST_MOST: u64 = 16 << 20;

/// The longest a server's own error message is kept, in characters: a sentence or two, not a
/// page.
pub const SAID_MOST: usize = 500;

impl Request {
    /// A GET, with no key, no redirects and no plain http until asked for.
    pub fn get(url: impl Into<String>, timeout: u32) -> Request {
        Request {
            method: Method::Get,
            url: url.into(),
            headers: Vec::new(),
            body: None,
            timeout,
            auth: None,
            follow: false,
            cleartext: false,
            max_bytes: REPLY_MOST,
        }
    }

    /// A POST of `body` as JSON.
    pub fn post_json(url: impl Into<String>, body: &serde_json::Value, timeout: u32) -> Request {
        Request {
            method: Method::Post,
            headers: vec![("content-type".to_string(), "application/json".to_string())],
            body: Some(body.to_string().into_bytes()),
            ..Request::get(url, timeout)
        }
    }

    /// Whether the front end follows a redirect: only when asked, and never with a key, which
    /// would go wherever the redirect pointed.
    pub fn follows(&self) -> bool {
        self.follow && self.auth.is_none()
    }
}

impl From<&Request> for trs80_host::fetch::Http {
    /// What the host carries for a request: every field, with the redirect rule applied. The key
    /// is not in it; the carrier puts it in the header [`Request::auth`] names. Written as a
    /// destructuring, so a field added to either side does not compile until it is carried.
    fn from(r: &Request) -> Self {
        let Request {
            method,
            url,
            headers,
            body,
            timeout,
            auth: _,
            follow: _,
            cleartext,
            max_bytes,
        } = r;
        trs80_host::fetch::Http {
            method: match method {
                Method::Get => trs80_host::fetch::Method::Get,
                Method::Post => trs80_host::fetch::Method::Post,
            },
            url: url.clone(),
            headers: headers.clone(),
            body: body.clone(),
            timeout: *timeout,
            follow: r.follows(),
            cleartext: *cleartext,
            max_bytes: *max_bytes,
        }
    }
}

/// Whether an answer's status is a success, which is any 2xx, and why not when it is not.
pub fn succeeded(status: u16, body: &[u8], keyed: bool) -> Result<(), Failure> {
    if (200..300).contains(&status) {
        Ok(())
    } else {
        Err(failure(status, body, keyed))
    }
}

/// Why a request did not bring back what it was sent for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The key is wrong, revoked, or for another provider.
    KeyRefused(String),
    /// Too many requests just now, or the account's quota is spent.
    Busy(String),
    /// The provider is overloaded or failing.
    Overloaded(String),
    /// No answer came at all: no connection, or no reply in time.
    Unreachable(String),
    /// Anything else, in the provider's own words where it gave any.
    Other(String),
}

impl std::error::Error for Failure {}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::KeyRefused(why) => write!(f, "The key was refused: {why}"),
            Failure::Busy(why) => write!(f, "Too busy just now, or out of quota: {why}"),
            Failure::Overloaded(why) => write!(f, "The service is overloaded or failing: {why}"),
            Failure::Unreachable(why) => write!(f, "No answer came: {why}"),
            Failure::Other(why) => f.write_str(why),
        }
    }
}

/// What an error status and its body amount to, for a request that carried a key when `keyed`.
///
/// Read from the status *and* the body, because a status alone is not enough: Gemini answers a
/// bad key with `400`, where everyone else says `401`. Its native API names the reason,
/// `API_KEY_INVALID`; its OpenAI-compatible one, which the chat uses, says so only in the message.
/// A request that carried no key, to Ollama or GitHub, is refused without one being blamed.
pub fn failure(status: u16, body: &[u8], keyed: bool) -> Failure {
    let server = said(body);
    // The status with the server's words, as a code to search for: a 400 read as the message
    // alone.
    let why = match &server {
        Some(words) => format!("{words} (HTTP {status})"),
        None => format!("status {status}"),
    };
    let text = String::from_utf8_lossy(body);
    let about_the_key = text.contains("API_KEY_INVALID") || text.contains("valid API key");
    match status {
        401 | 403 if !keyed => Failure::Other(match server {
            Some(server) => format!("Refused (status {status}): {server}"),
            None => format!("Refused (status {status})"),
        }),
        401 | 403 => Failure::KeyRefused(why),
        400 if keyed && about_the_key => Failure::KeyRefused(why),
        429 => Failure::Busy(why),
        500..=599 => Failure::Overloaded(why),
        _ => Failure::Other(why),
    }
}

/// The message a server put in its error, in any of the shapes they use.
///
/// `{"error":{"message":…}}` for most, `{"error":"…"}` for Ollama, and Gemini's, which is an
/// array holding the object. A body that is not JSON is used as it is, if it is short and
/// plain enough to be a sentence and not a page.
pub fn said(body: &[u8]) -> Option<String> {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) else {
        let text = String::from_utf8_lossy(body);
        let text = text.trim();
        let plain = !text.is_empty() && text.len() <= 200 && !text.starts_with('<');
        return plain.then(|| text.to_string());
    };
    let v = match v {
        serde_json::Value::Array(mut items) if !items.is_empty() => items.swap_remove(0),
        other => other,
    };
    let message = match &v["error"] {
        serde_json::Value::String(s) => Some(s.clone()),
        error => error["message"]
            .as_str()
            .or_else(|| v["message"].as_str())
            .or_else(|| v["detail"].as_str())
            .map(String::from),
    };
    message
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .map(|m| match m.char_indices().nth(SAID_MOST) {
            Some((cut, _)) => format!("{}…", &m[..cut]),
            None => m,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A request becomes what the host carries with every field it has, and a keyed one never
    /// follows a redirect. The window and two tests each copied the fields by hand.
    #[test]
    fn a_request_is_carried_with_every_field() {
        let r = Request {
            method: Method::Post,
            url: "https://example.org/v1".into(),
            headers: vec![("content-type".into(), "application/json".into())],
            body: Some(b"{}".to_vec()),
            timeout: 7,
            auth: None,
            follow: true,
            cleartext: true,
            max_bytes: 99,
        };
        let http = trs80_host::fetch::Http::from(&r);
        assert_eq!(http.method, trs80_host::fetch::Method::Post);
        assert_eq!(http.url, r.url);
        assert_eq!(http.headers, r.headers);
        assert_eq!(http.body, r.body);
        assert_eq!(http.timeout, 7);
        assert!(http.follow && http.cleartext);
        assert_eq!(http.max_bytes, 99);
        let keyed = Request {
            auth: Some(Auth {
                header: "x-api-key",
                prefix: "",
            }),
            ..r
        };
        assert!(
            !trs80_host::fetch::Http::from(&keyed).follow,
            "a key is never redirected"
        );
    }

    /// Any 2xx is a success, and anything else says why: the reply, the list and the key check
    /// each wrote the test.
    #[test]
    fn a_status_succeeds_only_in_the_two_hundreds() {
        assert_eq!(succeeded(200, b"", true), Ok(()));
        assert_eq!(succeeded(204, b"", true), Ok(()));
        assert_eq!(succeeded(401, b"", true), Err(failure(401, b"", true)));
        assert!(succeeded(500, b"", false).is_err());
    }

    /// A provider's own words keep the status they came with, a code to search for: a 400
    /// read "<message>" alone.
    #[test]
    fn a_failure_keeps_its_status() {
        let body = br#"{"error":{"message":"model not found"}}"#;
        let said = failure(400, body, true).to_string();
        assert!(said.contains("model not found (HTTP 400)"), "{said}");
    }

    /// A server's error message is kept to a sentence's length, however much it sent. A JSON
    /// message of any length was kept whole and shown.
    #[test]
    fn a_long_message_from_a_server_is_cut_to_a_sentence() {
        let long = "x".repeat(10_000);
        let body = format!(r#"{{"error":{{"message":"{long}"}}}}"#);
        let kept = said(body.as_bytes()).expect("a message");
        assert!(kept.chars().count() <= SAID_MOST + 1, "{}", kept.len());
        assert!(kept.ends_with('…'));
        assert_eq!(said(br#"{"error":"short"}"#).as_deref(), Some("short"));
    }

    /// Every request says how much of an answer it will take: a reply's worth by default, a
    /// list's worth for a list.
    #[test]
    fn a_request_says_how_much_answer_it_takes() {
        assert_eq!(
            Request::get("https://example.org/", 20).max_bytes,
            REPLY_MOST
        );
        assert_eq!(
            Request::post_json("https://example.org/", &serde_json::json!({}), 20).max_bytes,
            REPLY_MOST
        );
    }

    #[test]
    fn a_keyed_request_never_follows_a_redirect() {
        let mut r = Request::get("https://example.org/", 20);
        r.follow = true;
        assert!(r.follows());
        r.auth = Some(Auth {
            header: "authorization",
            prefix: "Bearer ",
        });
        assert!(!r.follows());
    }

    /// Each provider's own refusal, as it sends it.
    #[test]
    fn a_refused_key_is_known_by_its_status_and_its_body() {
        let anthropic =
            br#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#;
        assert_eq!(
            failure(401, anthropic, true),
            Failure::KeyRefused("invalid x-api-key (HTTP 401)".into())
        );
        let openai = br#"{"error":{"message":"Incorrect API key provided: sk-bad.","type":"invalid_request_error","param":null,"code":"invalid_api_key"}}"#;
        assert_eq!(
            failure(401, openai, true),
            Failure::KeyRefused("Incorrect API key provided: sk-bad. (HTTP 401)".into())
        );
        // Gemini: a 400, and an array.
        let gemini = br#"[{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT","details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"API_KEY_INVALID","domain":"googleapis.com"}]}}]"#;
        assert_eq!(
            failure(400, gemini, true),
            Failure::KeyRefused(
                "API key not valid. Please pass a valid API key. (HTTP 400)".into()
            )
        );
        // And as its OpenAI-compatible endpoint says it now: no reason, and an object from the
        // list of models where a chat request gets an array.
        for body in [
            &br#"{"error":{"code":400,"message":"Please pass a valid API key","status":"INVALID_ARGUMENT"}}"#[..],
            br#"[{"error":{"code":400,"message":"Please pass a valid API key","status":"INVALID_ARGUMENT"}}]"#,
        ] {
            assert_eq!(
                failure(400, body, true),
                Failure::KeyRefused("Please pass a valid API key (HTTP 400)".into())
            );
        }
        // Any other 400 is not about the key.
        let bad = br#"{"error":{"message":"max_tokens: must be at least 1"}}"#;
        assert_eq!(
            failure(400, bad, true),
            Failure::Other("max_tokens: must be at least 1 (HTTP 400)".into())
        );
    }

    /// A request that carried no key cannot have had one refused: an Ollama behind a proxy that
    /// wants a password, or GitHub, was blamed on a key that does not exist.
    #[test]
    fn a_refusal_of_a_request_without_a_key_does_not_blame_one() {
        let refused = failure(401, br#"{"error":"unauthorized"}"#, false).to_string();
        assert_eq!(refused, "Refused (status 401): unauthorized");
        assert_eq!(failure(403, b"", false).to_string(), "Refused (status 403)");
        // Gemini's 400 about a key is only about one when one went.
        let gemini = br#"{"error":{"code":400,"message":"Please pass a valid API key"}}"#;
        assert!(matches!(failure(400, gemini, false), Failure::Other(_)));
    }

    #[test]
    fn busy_and_overloaded_are_told_apart() {
        let limit = br#"{"type":"error","error":{"type":"rate_limit_error","message":"Number of requests has exceeded your rate limit"}}"#;
        assert!(matches!(failure(429, limit, true), Failure::Busy(_)));
        let overloaded =
            br#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;
        assert_eq!(
            failure(529, overloaded, true),
            Failure::Overloaded("Overloaded (HTTP 529)".into())
        );
        assert!(matches!(failure(503, b"", true), Failure::Overloaded(_)));
    }

    #[test]
    fn an_error_says_what_the_server_said_in_any_of_its_shapes() {
        assert_eq!(
            said(br#"{"error":"model 'qwen9' not found"}"#).as_deref(),
            Some("model 'qwen9' not found")
        );
        assert_eq!(
            said(br#"{"detail":"Not authenticated"}"#).as_deref(),
            Some("Not authenticated")
        );
        assert_eq!(said(b"Bad Gateway").as_deref(), Some("Bad Gateway"));
        assert_eq!(
            said(b"<html><body>502</body></html>"),
            None,
            "a page is not a sentence"
        );
        assert_eq!(said(b""), None);
        assert_eq!(failure(404, b"", true), Failure::Other("status 404".into()));
    }
}
