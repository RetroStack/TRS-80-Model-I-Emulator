//! What the settings ask of the chat: whether a key works before it is kept, and which models a
//! provider offers. Both go out as jobs like everything else, so every front end carries them the
//! same way, and Ollama's list, which takes a request for each model, is worked through here.

use super::{Answer, Chat, Job, Key, Waiting};
use crate::ollama;
use crate::providers::{Model, Provider};
use crate::wire::Request;
use std::collections::VecDeque;

/// Where checking a key has got.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    Idle,
    Checking(Provider),
    /// The key works, and can be kept.
    Passed(Provider),
    /// It does not, and this is why.
    Failed(Provider, String),
}

/// Where listing a provider's models has got.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Listing {
    Idle,
    Listing(Provider),
    /// The models that can call tools, newest first.
    Listed(Provider, Vec<Model>),
    Failed(Provider, String),
}

/// The most of Ollama's models asked what they can do. A server listing more has the rest left
/// out, and the listing says so.
pub(super) const SURVEY_CAP: usize = 200;

/// The most of those questions out at once; the next goes as each is answered.
pub(super) const SURVEY_IN_FLIGHT: usize = 6;

/// How far a list of Ollama's models has got: the ones still to ask about, how many questions
/// are out, and those that take tools.
#[derive(Debug, Default)]
pub(super) struct Survey {
    address: String,
    left: VecDeque<String>,
    out: usize,
    capable: Vec<String>,
    order: Vec<String>,
    /// Why the list is shorter than the server's, when it is.
    note: Option<String>,
    /// Whether the list's request carried a key, which a refusal can then be blamed on.
    keyed: bool,
    /// How many models could not be asked, and why the first could not.
    failed: usize,
    first_why: Option<String>,
}

impl Chat {
    /// Check the key the person has just typed for `provider`, before it is kept: the job
    /// carries [`Key::Typed`]. For Ollama, which has no key, check that its server answers at
    /// `address`. An answer to an earlier check is ignored once this one is asked.
    pub fn check(&mut self, provider: Provider, address: &str) {
        if provider == Provider::Ollama && !ollama::address_ok(address) {
            // The check before is stale now as well: its answer, coming late, overwrote this.
            self.check_ticket = None;
            self.checked = Check::Failed(provider, crate::text::BAD_OLLAMA_ADDRESS.into());
            return self.touch();
        }
        let key = if provider.keyed() {
            Key::Typed(provider)
        } else {
            Key::None
        };
        let ticket = self.ticket();
        self.waiting.insert(ticket, Waiting::Check(provider));
        self.check_ticket = Some(ticket);
        let request = provider.check(address);
        self.jobs.push_back(Job::Fetch {
            ticket,
            request,
            key,
        });
        self.checked = Check::Checking(provider);
        self.touch();
    }

    pub fn check_state(&self) -> &Check {
        &self.checked
    }

    /// List the models `provider` offers that can call tools, with the key kept for it. An
    /// answer to an earlier list is ignored once this one is asked.
    pub fn list(&mut self, provider: Provider, address: &str) {
        self.list_generation += 1;
        if provider == Provider::Ollama && !ollama::address_ok(address) {
            self.listing = Listing::Failed(provider, crate::text::BAD_OLLAMA_ADDRESS.into());
            return self.touch();
        }
        let request = provider.list(address);
        let keyed = request.auth.is_some();
        let key = if keyed {
            Key::Kept(provider)
        } else {
            Key::None
        };
        self.list_job(Waiting::List(provider, self.list_generation), request, key);
        self.survey = Survey {
            address: address.to_string(),
            keyed,
            ..Survey::default()
        };
        self.listing = Listing::Listing(provider);
        self.touch();
    }

    pub fn listing(&self) -> &Listing {
        &self.listing
    }

    /// Why the models listed are not all the provider has, when that is so: Ollama is asked
    /// about the first 200 of its models only.
    pub fn listing_note(&self) -> Option<&str> {
        match self.listing {
            Listing::Listed(Provider::Ollama, _) => self.survey.note.as_deref(),
            _ => None,
        }
    }

    fn list_job(&mut self, waiting: Waiting, request: Request, key: Key) {
        let ticket = self.ticket();
        self.waiting.insert(ticket, waiting);
        self.jobs.push_back(Job::Fetch {
            ticket,
            request,
            key,
        });
    }

    pub(super) fn answer_check(&mut self, ticket: u64, provider: Provider, answer: Answer) {
        if self.check_ticket != Some(ticket) {
            return;
        }
        self.check_ticket = None;
        self.checked = match answer {
            Ok((status, body)) => match provider.checked(status, &body) {
                Ok(()) => Check::Passed(provider),
                Err(why) => Check::Failed(provider, why.to_string()),
            },
            Err(missed) => Check::Failed(provider, self.missed_said(provider, &missed)),
        };
        self.touch();
    }

    pub(super) fn answer_list(&mut self, provider: Provider, generation: u64, answer: Answer) {
        if generation != self.list_generation {
            return;
        }
        let body = match answer {
            Ok((status, body)) if (200..300).contains(&status) => body,
            Ok((status, body)) => {
                let why = crate::wire::failure(status, &body, self.survey.keyed).to_string();
                return self.listed(Listing::Failed(provider, why));
            }
            Err(missed) => {
                let said = self.missed_said(provider, &missed);
                return self.listed(Listing::Failed(provider, said));
            }
        };
        if provider != Provider::Ollama {
            let listing = match provider.models(&body) {
                Ok(models) => Listing::Listed(provider, models),
                Err(why) => Listing::Failed(provider, why),
            };
            return self.listed(listing);
        }
        // Ollama says which models it has, and then each one, asked in turn, what it can do.
        let names = match ollama::names(&body) {
            Ok(names) => names,
            Err(why) => return self.listed(Listing::Failed(provider, why)),
        };
        if names.is_empty() {
            return self.listed(Listing::Listed(provider, Vec::new()));
        }
        let mut names = names;
        if names.len() > SURVEY_CAP {
            self.survey.note = Some(format!(
                "only the first {SURVEY_CAP} of its {} models were asked",
                names.len()
            ));
            names.truncate(SURVEY_CAP);
        }
        self.survey.order = names.clone();
        self.survey.left = names.into();
        for _ in 0..SURVEY_IN_FLIGHT {
            self.ask_next(generation);
        }
    }

    /// Ask the next of Ollama's models what it can do, if any is left.
    fn ask_next(&mut self, generation: u64) {
        let Some(name) = self.survey.left.pop_front() else {
            return;
        };
        let request = ollama::show(&self.survey.address, &name);
        self.survey.out += 1;
        self.list_job(Waiting::Show(name, generation), request, Key::None);
    }

    pub(super) fn answer_show(&mut self, name: String, generation: u64, answer: Answer) {
        if generation != self.list_generation {
            return;
        }
        // A failed question was dropped, so a survey that could ask nothing read as a server
        // whose models cannot call tools, with nothing to try again.
        let why = match &answer {
            Ok((200, body)) => {
                if ollama::takes_tools(body) {
                    self.survey.capable.push(name);
                }
                None
            }
            Ok((status, body)) => Some(crate::wire::failure(*status, body, false).to_string()),
            Err(missed) => Some(missed.said()),
        };
        if let Some(why) = why {
            self.survey.failed += 1;
            self.survey.first_why.get_or_insert(why);
        }
        self.survey.out = self.survey.out.saturating_sub(1);
        self.ask_next(generation);
        if self.survey.out == 0 {
            let order = std::mem::take(&mut self.survey.order);
            let capable = std::mem::take(&mut self.survey.capable);
            if capable.is_empty() && self.survey.failed > 0 {
                let why = self.survey.first_why.take().unwrap_or_default();
                return self.listed(Listing::Failed(
                    Provider::Ollama,
                    format!(
                        "could not ask {} of {} models what they can do: {why}",
                        self.survey.failed,
                        order.len()
                    ),
                ));
            }
            let models = order
                .into_iter()
                .filter(|name| capable.contains(name))
                .map(|name| Model {
                    id: name.clone(),
                    name,
                    created: 0,
                })
                .collect();
            self.listed(Listing::Listed(Provider::Ollama, models));
        }
    }

    fn listed(&mut self, listing: Listing) {
        self.listing = listing;
        self.touch();
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{factory, fetch, job, machine, setup};
    use super::*;
    use trs80_host::Speed;

    /// A check refused at once still makes the check before it stale. An Ollama address that is
    /// not one failed without asking anything and left the earlier check's ticket standing, so
    /// that check's late answer overwrote the failure.
    #[test]
    fn a_check_refused_at_once_is_not_overwritten_by_the_one_before() {
        let session = machine(Speed::Unthrottled);
        let mut chat = Chat::new(setup(Provider::OpenAi), factory(&session));
        chat.check(Provider::OpenAi, "");
        let (ticket, _, _) = fetch(job(&mut chat));
        chat.check(Provider::Ollama, "not an address");
        let refused = Check::Failed(Provider::Ollama, crate::text::BAD_OLLAMA_ADDRESS.into());
        assert_eq!(chat.check_state(), &refused);
        chat.done(ticket, Ok((200, b"{\"data\":[]}".to_vec())));
        assert_eq!(chat.check_state(), &refused);
        session.shutdown();
    }

    #[test]
    fn a_typed_key_is_checked_before_it_is_kept() {
        let session = machine(Speed::Unthrottled);
        let mut chat = Chat::new(setup(Provider::OpenAi), factory(&session));
        chat.check(Provider::OpenAi, "");
        assert_eq!(chat.check_state(), &Check::Checking(Provider::OpenAi));
        let (ticket, request, key) = fetch(job(&mut chat));
        assert_eq!(key, Key::Typed(Provider::OpenAi));
        assert_eq!(request.url, "https://api.openai.com/v1/models");
        chat.done(ticket, Ok((200, b"{\"data\":[]}".to_vec())));
        assert_eq!(chat.check_state(), &Check::Passed(Provider::OpenAi));

        chat.check(Provider::OpenAi, "");
        let (ticket, _, _) = fetch(job(&mut chat));
        let refused = br#"{"error":{"message":"Incorrect API key provided: sk-x."}}"#;
        chat.done(ticket, Ok((401, refused.to_vec())));
        assert_eq!(
            chat.check_state(),
            &Check::Failed(
                Provider::OpenAi,
                "The key was refused: Incorrect API key provided: sk-x. (HTTP 401)".into()
            )
        );
        session.shutdown();
    }

    /// The person checks again before the first answer is in: only the latest one counts.
    #[test]
    fn an_answer_to_an_earlier_check_is_ignored() {
        let session = machine(Speed::Unthrottled);
        let mut chat = Chat::new(setup(Provider::Gemini), factory(&session));
        chat.check(Provider::Gemini, "");
        let (first, _, _) = fetch(job(&mut chat));
        chat.check(Provider::Gemini, "");
        let (second, _, _) = fetch(job(&mut chat));
        chat.done(first, Ok((200, Vec::new())));
        assert_eq!(chat.check_state(), &Check::Checking(Provider::Gemini));
        chat.done(second, Err("timed out".into()));
        assert_eq!(
            chat.check_state(),
            &Check::Failed(Provider::Gemini, "No answer came: timed out".into())
        );
        session.shutdown();
    }

    #[test]
    fn a_cloud_providers_models_come_with_its_kept_key() {
        let session = machine(Speed::Unthrottled);
        let mut chat = Chat::new(setup(Provider::OpenAi), factory(&session));
        chat.list(Provider::OpenAi, "");
        let (ticket, _, key) = fetch(job(&mut chat));
        assert_eq!(key, Key::Kept(Provider::OpenAi));
        let list = br#"{"data":[{"id":"gpt-5","created":2},{"id":"whisper-1","created":3}]}"#;
        chat.done(ticket, Ok((200, list.to_vec())));
        let Listing::Listed(Provider::OpenAi, models) = chat.listing() else {
            panic!("{:?}", chat.listing())
        };
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "gpt-5");

        // OpenRouter's list is public, and goes without the key.
        chat.list(Provider::OpenRouter, "");
        let (_, _, key) = fetch(job(&mut chat));
        assert_eq!(key, Key::None);
        session.shutdown();
    }

    /// Ollama's list takes a request for each model, to ask whether it can call tools.
    #[test]
    fn ollamas_models_are_asked_one_by_one_what_they_can_do() {
        let session = machine(Speed::Unthrottled);
        let mut chat = Chat::new(setup(Provider::Ollama), factory(&session));
        let address = crate::providers::OLLAMA_ADDRESS;
        chat.list(Provider::Ollama, address);
        let (ticket, request, key) = fetch(job(&mut chat));
        assert_eq!(
            (key, request.url.as_str()),
            (Key::None, "http://localhost:11434/api/tags")
        );
        let tags = br#"{"models":[{"name":"qwen3:4b"},{"name":"nomic-embed-text:latest"}]}"#;
        chat.done(ticket, Ok((200, tags.to_vec())));
        let mut shows = Vec::new();
        while let Some(job) = chat.next_job() {
            shows.push(fetch(job));
        }
        assert_eq!(shows.len(), 2);
        assert_eq!(chat.listing(), &Listing::Listing(Provider::Ollama));
        for (ticket, request, _) in shows {
            let body = String::from_utf8(request.body.unwrap()).unwrap();
            let capabilities = if body.contains("qwen3") {
                "\"tools\""
            } else {
                "\"embedding\""
            };
            let answer = format!("{{\"capabilities\":[{capabilities}]}}");
            chat.done(ticket, Ok((200, answer.into_bytes())));
        }
        let Listing::Listed(Provider::Ollama, models) = chat.listing() else {
            panic!("{:?}", chat.listing())
        };
        assert_eq!(
            models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["qwen3:4b"]
        );

        chat.check(Provider::Ollama, "http://localhost:11434/api");
        assert!(
            matches!(chat.check_state(), Check::Failed(_, why) if why.contains("must be http://"))
        );
        session.shutdown();
    }

    /// A survey whose every question failed says so, with why, rather than that none of the
    /// models can call tools: the window then offers to try again, where it offered nothing.
    #[test]
    fn a_survey_that_could_ask_nothing_says_why() {
        let session = machine(Speed::Unthrottled);
        let mut chat = Chat::new(setup(Provider::Ollama), factory(&session));
        chat.list(Provider::Ollama, crate::providers::OLLAMA_ADDRESS);
        let (ticket, _, _) = fetch(job(&mut chat));
        let tags = br#"{"models":[{"name":"qwen3:4b"},{"name":"llama3:8b"}]}"#;
        chat.done(ticket, Ok((200, tags.to_vec())));
        let mut shows = Vec::new();
        while let Some(job) = chat.next_job() {
            shows.push(fetch(job));
        }
        for (ticket, _, _) in shows {
            chat.done(ticket, Err("timed out".into()));
        }
        let Listing::Failed(Provider::Ollama, why) = chat.listing() else {
            panic!("{:?}", chat.listing())
        };
        assert!(why.contains("2 of 2") && why.contains("timed out"), "{why}");
        session.shutdown();
    }

    /// A server listing a great many models is asked about a few at a time, and only about the
    /// first [`SURVEY_CAP`] of them, and the listing says it was cut.
    ///
    /// Every name /api/tags returned was asked about at once, so a server listing ten thousand
    /// models started ten thousand requests, each a curl process on the desktop.
    #[test]
    fn a_long_ollama_list_is_asked_a_few_at_a_time_and_cut() {
        let session = machine(Speed::Unthrottled);
        let mut chat = Chat::new(setup(Provider::Ollama), factory(&session));
        chat.list(Provider::Ollama, crate::providers::OLLAMA_ADDRESS);
        let (ticket, _, _) = fetch(job(&mut chat));
        let names: Vec<_> = (0..1000)
            .map(|n| serde_json::json!({ "name": format!("m{n}") }))
            .collect();
        let tags = serde_json::json!({ "models": names }).to_string();
        chat.done(ticket, Ok((200, tags.into_bytes())));

        let mut out = Vec::new();
        let mut asked = 0;
        loop {
            while let Some(job) = chat.next_job() {
                out.push(fetch(job));
                asked += 1;
            }
            assert!(out.len() <= SURVEY_IN_FLIGHT, "{} in flight", out.len());
            let Some((ticket, request, _)) = out.pop() else {
                break;
            };
            let body: serde_json::Value = serde_json::from_slice(&request.body.unwrap()).unwrap();
            let n: usize = body["model"].as_str().unwrap()[1..].parse().unwrap();
            let capabilities = if n % 10 == 0 { "tools" } else { "completion" };
            let answer = format!("{{\"capabilities\":[\"{capabilities}\"]}}");
            chat.done(ticket, Ok((200, answer.into_bytes())));
        }
        assert_eq!(asked, SURVEY_CAP);
        let Listing::Listed(Provider::Ollama, models) = chat.listing() else {
            panic!("{:?}", chat.listing())
        };
        let ids: Vec<_> = models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids.len(), SURVEY_CAP / 10);
        assert_eq!(&ids[..3], ["m0", "m10", "m20"], "in the server's order");
        let note = chat.listing_note().expect("the cut is said");
        assert!(note.contains("200") && note.contains("1000"), "{note}");
        session.shutdown();
    }
}
