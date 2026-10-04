//! What the settings ask of the chat: whether a key works before it is kept, and which models a
//! provider offers. Both go out as jobs like everything else, so every front end carries them the
//! same way, and Ollama's list, which takes a request for each model, is worked through here.

use super::{Chat, Job, Key, Waiting};
use crate::ollama;
use crate::providers::{Model, Provider};
use crate::wire::{Failure, Request};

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

/// How far a list of Ollama's models has got: the ones asked about, and those that take tools.
#[derive(Debug, Default)]
pub(super) struct Survey {
    address: String,
    asking: usize,
    capable: Vec<String>,
    order: Vec<String>,
}

impl Chat {
    /// Check the key the person has just typed for `provider`, before it is kept: the job
    /// carries [`Key::Typed`]. For Ollama, which has no key, check that its server answers at
    /// `address`. An answer to an earlier check is ignored once this one is asked.
    pub fn check(&mut self, provider: Provider, address: &str) {
        if provider == Provider::Ollama && !ollama::address_ok(address) {
            self.checked =
                Check::Failed(provider, "that is not an address Ollama can be at".into());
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
            self.listing =
                Listing::Failed(provider, "that is not an address Ollama can be at".into());
            return self.touch();
        }
        let request = provider.list(address);
        let key = if request.auth.is_some() {
            Key::Kept(provider)
        } else {
            Key::None
        };
        self.list_job(Waiting::List(provider, self.list_generation), request, key);
        self.survey = Survey {
            address: address.to_string(),
            ..Survey::default()
        };
        self.listing = Listing::Listing(provider);
        self.touch();
    }

    pub fn listing(&self) -> &Listing {
        &self.listing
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

    pub(super) fn answer_check(
        &mut self,
        ticket: u64,
        provider: Provider,
        answer: Result<(u16, Vec<u8>), String>,
    ) {
        if self.check_ticket != Some(ticket) {
            return;
        }
        self.check_ticket = None;
        self.checked = match answer {
            Ok((status, body)) => match provider.checked(status, &body) {
                Ok(()) => Check::Passed(provider),
                Err(why) => Check::Failed(provider, why.to_string()),
            },
            Err(why) => Check::Failed(provider, Failure::Unreachable(why).to_string()),
        };
        self.touch();
    }

    pub(super) fn answer_list(
        &mut self,
        provider: Provider,
        generation: u64,
        answer: Result<(u16, Vec<u8>), String>,
    ) {
        if generation != self.list_generation {
            return;
        }
        let body = match answer {
            Ok((status, body)) if (200..300).contains(&status) => body,
            Ok((status, body)) => {
                let why = crate::wire::failure(status, &body).to_string();
                return self.listed(Listing::Failed(provider, why));
            }
            Err(why) => {
                let why = Failure::Unreachable(why).to_string();
                return self.listed(Listing::Failed(provider, why));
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
        let address = self.survey.address.clone();
        self.survey.asking = names.len();
        self.survey.order = names.clone();
        for name in names {
            let request = ollama::show(&address, &name);
            let waiting = Waiting::Show(name, generation);
            self.list_job(waiting, request, Key::None);
        }
    }

    pub(super) fn answer_show(
        &mut self,
        name: String,
        generation: u64,
        answer: Result<(u16, Vec<u8>), String>,
    ) {
        if generation != self.list_generation {
            return;
        }
        if let Ok((200, body)) = &answer {
            if ollama::takes_tools(body) {
                self.survey.capable.push(name);
            }
        }
        self.survey.asking = self.survey.asking.saturating_sub(1);
        if self.survey.asking == 0 {
            let order = std::mem::take(&mut self.survey.order);
            let capable = std::mem::take(&mut self.survey.capable);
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
                "The key was refused: Incorrect API key provided: sk-x.".into()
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
            matches!(chat.check_state(), Check::Failed(_, why) if why.contains("not an address"))
        );
        session.shutdown();
    }
}
