//! The chat: its jobs, its state, its providers, and the model's edits to the editor.

use super::*;

/// What the settings call the skills' kept copy when it cannot be read or written.
pub(super) const KEPT_COPY: &str = "the kept copy";

/// The provider with the id `id`, or why there is none.
pub(super) fn provider_of(id: &str) -> Result<Provider, String> {
    Provider::from_id(id).ok_or_else(|| crate::said::no_provider(id))
}

impl Emu {
    /// What the chat's calls on the machine are made with: an agent on this machine, whose file
    /// tool reaches only a `chat` folder in the app's storage, so nothing the model saves can land
    /// on a disk or a source of the person's.
    pub(super) fn chat_tools(&self) -> trs80_chat::Factory {
        let (session, roms) = (self.session.clone(), self.roms.clone());
        let folder = self.root.join("chat");
        Box::new(move || {
            std::fs::create_dir_all(&folder)
                .and_then(|()| trs80_agent::Root::new(&folder))
                .map_err(|e| format!("the chat's folder: {e}"))
                .and_then(|root| {
                    trs80_agent::Agent::with_root(session.clone(), &roms, root)
                        .map_err(|e| e.to_string())
                })
        })
    }

    /// Talk to `provider` (its id), with `model`, and find Ollama at `address`. The first call
    /// starts the conversation.
    pub fn chat_setup(&mut self, provider: &str, model: &str, address: &str) -> Result<(), String> {
        let provider = provider_of(provider)?;
        let setup = Setup {
            provider,
            model: model.trim().to_string(),
            address: address.trim().to_string(),
        };
        match &mut self.chat {
            Some(chat) => chat.set_setup(setup),
            None => {
                self.chat = Some(Chat::new(setup, self.chat_tools()));
                self.load_skills();
            }
        }
        Ok(())
    }

    /// Keep the chat's downloaded skills in `path`, and use the ones kept there already. Called
    /// once by the app, before or after the chat begins.
    pub fn chat_keep(&mut self, path: PathBuf) {
        self.skills_file = Some(path);
        self.load_skills();
    }

    /// Use the skills kept from an earlier run, if there are any. A copy that is refused says why
    /// in the settings, by [`KEPT_COPY`]: the app's paths are its own, and say nothing to the
    /// person.
    pub(super) fn load_skills(&mut self) {
        let (Some(chat), Some(path)) = (&mut self.chat, &self.skills_file) else {
            return;
        };
        chat.load_kept_skills(path, KEPT_COPY);
    }

    /// Write skills just downloaded where they are kept. A copy that cannot be written is still
    /// used, and the settings say why it was not kept.
    pub(super) fn keep_skills(&mut self) {
        let Some(chat) = &mut self.chat else {
            return;
        };
        if let Some(path) = &self.skills_file {
            chat.keep_downloaded_skills(path, KEPT_COPY);
        }
    }

    /// Every provider, for the settings, as JSON: `[{"id", "name", "keyed", "hint", "sends",
    /// "open_list"}]`. `open_list` says whether its models can be listed without a key, as
    /// OpenRouter's and Ollama's can; the others' wait until one is kept.
    pub fn chat_providers_json() -> String {
        let all: Vec<serde_json::Value> = Provider::ALL
            .iter()
            .map(|p| {
                serde_json::json!({
                    "id": p.id(), "name": p.name(), "keyed": p.keyed(),
                    "hint": p.key_hint(), "sends": p.sends(),
                    "open_list": !p.list_needs_key(),
                    // Where Ollama is looked for on this machine: the chat crate's default.
                    "address": (*p == Provider::Ollama)
                        .then_some(trs80_chat::providers::OLLAMA_ADDRESS),
                })
            })
            .collect();
        serde_json::Value::Array(all).to_string()
    }

    /// Moves on whenever anything the Chat tab shows changes, so the app knows when to read
    /// [`Emu::chat_state`] again. 0 before the chat has begun.
    pub fn chat_version(&self) -> u64 {
        self.chat.as_ref().map_or(0, Chat::version)
    }

    /// What the Chat tab and its settings show, as JSON: `{}` before the chat has begun, and
    /// otherwise
    /// - `version`, which moves whenever anything here changes, as [`Emu::chat_version`] does;
    /// - `busy`, true while a question is being answered;
    /// - `undo`, true while there is a model's edit to undo;
    /// - `rows`, the transcript, each `{"kind": "you" | "prose" | "code" | "tool" | "note" |
    ///   "error", "text"}`;
    /// - `skills`: `note`, what to say about the downloaded skills; `check`, whether Check may be
    ///   pressed; `download`, what the Download button says, or null when there is none;
    /// - `check` and `models`, where the settings' key check and list of models have got:
    ///   `state` is `idle`, `checking` or `listing`, `passed` or `listed`, or `failed` with
    ///   `why`, each with the `provider` it is for. A list carries its `models`, each
    ///   `{"id", "name"}`, the `best` of them to start with, and a `why` to show beside it;
    /// - `setup`: the `provider`, `model` and `address` the chat is set up with.
    pub fn chat_state(&self) -> String {
        use serde_json::json;
        let Some(chat) = &self.chat else {
            return "{}".to_string();
        };
        let rows: Vec<serde_json::Value> = chat
            .rows()
            .iter()
            .map(|row| {
                let (kind, text) = match row {
                    Row::You(t) => ("you", t),
                    Row::Prose(t) => ("prose", t),
                    Row::Code(t) => ("code", t),
                    Row::Tool(t) => ("tool", t),
                    Row::Note(t) => ("note", t),
                    Row::Error(t) => ("error", t),
                };
                json!({ "kind": kind, "text": text })
            })
            .collect();
        let check = match chat.check_state() {
            Check::Idle => json!({ "state": "idle" }),
            Check::Checking(p) => json!({ "state": "checking", "provider": p.id() }),
            Check::Passed(p) => json!({ "state": "passed", "provider": p.id() }),
            Check::Failed(p, why) => json!({ "state": "failed", "provider": p.id(), "why": why }),
        };
        let models = match chat.listing() {
            Listing::Idle => json!({ "state": "idle" }),
            Listing::Listing(p) => json!({ "state": "listing", "provider": p.id() }),
            Listing::Listed(p, models) => json!({
                "state": "listed",
                "provider": p.id(),
                "models": models.iter().map(|m| json!({ "id": m.id, "name": m.name })).collect::<Vec<_>>(),
                "best": p.default_model(models),
                "why": chat.listing_note().unwrap_or(""),
            }),
            Listing::Failed(p, why) => json!({ "state": "failed", "provider": p.id(), "why": why }),
        };
        let setup = chat.setup();
        let skills = chat.skills_status();
        json!({
            "version": chat.version(),
            "busy": chat.busy(),
            "undo": chat.can_undo(),
            "rows": rows,
            "skills": {
                "note": skills.note,
                "check": skills.can_check,
                "download": skills.download,
            },
            "check": check,
            "models": models,
            "setup": { "provider": setup.provider.id(), "model": setup.model, "address": setup.address },
        })
        .to_string()
    }

    /// Ask the model `prompt`. False while a question is being answered, or before the chat has
    /// begun.
    pub fn chat_ask(&mut self, prompt: &str) -> bool {
        self.chat.as_mut().is_some_and(|chat| chat.ask(prompt))
    }

    /// The next thing the app has to do for the chat, as JSON, or `None` while there is nothing.
    ///
    /// A request to carry: `{"ticket": 4, "kind": "fetch", "method": "POST", "url": "https://…",
    /// "headers": [["content-type", "application/json"]], "body": "<base64>" or null,
    /// "timeout": 300, "follow": false, "cleartext": false, "max_bytes": 33554432, "auth":
    /// {"header": "x-api-key", "prefix": ""} or null, "key": "none" | "kept" | "typed",
    /// "provider": "anthropic"}`. `max_bytes` is the most of an answer the app may read: past it
    /// the request fails rather than fill the phone's memory.
    ///
    /// **The key itself never crosses.** `key` says whose the app puts in the `auth` header: the
    /// one kept for `provider`, or the one just typed in the settings, which is being checked.
    /// `follow` is false whenever there is a key, so a redirect cannot carry it elsewhere.
    ///
    /// Or a call on the editor's source: `{"ticket": 5, "kind": "editor"}`, answered with
    /// [`Emu::chat_editor`].
    ///
    /// Called often while the chat is busy: it is also where the chat's calls on the machine come
    /// back from their thread.
    pub fn chat_next(&mut self) -> Option<String> {
        use serde_json::json;
        let job = self.chat.as_mut()?.next_job()?;
        let json = match job {
            Job::Editor { ticket } => json!({ "ticket": ticket, "kind": "editor" }),
            Job::Fetch {
                ticket,
                request,
                key,
            } => {
                let (key, provider) = match key {
                    Key::None => ("none", None),
                    Key::Kept(p) => ("kept", Some(p.id())),
                    Key::Typed(p) => ("typed", Some(p.id())),
                };
                let method = match request.method {
                    trs80_chat::wire::Method::Get => "GET",
                    trs80_chat::wire::Method::Post => "POST",
                };
                json!({
                    "ticket": ticket,
                    "kind": "fetch",
                    "method": method,
                    "url": request.url,
                    "headers": request.headers,
                    "body": request.body.as_deref().map(trs80_agent::encode::base64),
                    "timeout": request.timeout,
                    "follow": request.follows(),
                    "cleartext": request.cleartext,
                    "max_bytes": request.max_bytes,
                    "auth": request.auth.map(|a| json!({ "header": a.header, "prefix": a.prefix })),
                    "key": key,
                    "provider": provider,
                })
            }
        };
        Some(json.to_string())
    }

    /// The chat, which must have begun for what is asked of it.
    pub(super) fn chat_mut(&mut self) -> Result<&mut Chat, String> {
        self.chat
            .as_mut()
            .ok_or_else(|| "the chat has not begun".to_string())
    }

    /// Do `f` to the chat, if it has begun: before it has, there is nothing to do it to.
    pub(super) fn with_chat(&mut self, f: impl FnOnce(&mut Chat)) {
        if let Some(chat) = &mut self.chat {
            f(chat);
        }
    }

    /// A request has been carried: `Ok` with its status and body, whatever the status, or `Err`
    /// with why no answer came.
    pub fn chat_done(&mut self, ticket: u64, answer: Result<(u16, Vec<u8>), String>) {
        self.with_chat(|chat| chat.done(ticket, answer));
        self.keep_skills();
        self.pump_settings();
    }

    /// A request could not be sent, because the key it needed could not be had: said as that,
    /// not as no answer coming.
    pub fn chat_unsent(&mut self, ticket: u64, trouble: KeyTrouble) {
        self.with_chat(|chat| chat.not_sent(ticket, trouble));
        self.pump_settings();
    }

    /// Answer the editor's job with the source as it is now. The new source comes back when the
    /// call changed it, for the app to put in the editor.
    pub fn chat_editor(&mut self, ticket: u64, source: &str) -> Option<String> {
        self.chat.as_mut()?.editor(ticket, source)
    }

    /// The source as it was before the model's edits, for the app to put back.
    pub fn chat_undo(&mut self) -> Option<String> {
        self.chat.as_mut()?.undo()
    }

    /// The person has typed in the editor, so the model's edits before it are theirs now.
    pub fn chat_edited(&mut self) {
        self.with_chat(|chat| chat.edited());
    }

    pub fn chat_stop(&mut self) {
        self.with_chat(|chat| chat.stop());
    }

    /// Start a new conversation. The skills stay.
    pub fn chat_clear(&mut self) {
        self.with_chat(|chat| chat.clear());
    }

    /// Ask GitHub whether there are newer skills than the ones kept. Nothing is downloaded.
    pub fn chat_skills_check(&mut self) {
        self.with_chat(|chat| chat.skills_check());
    }

    /// Download the skills the settings offer, to be used and kept.
    pub fn chat_skills_download(&mut self) {
        self.with_chat(|chat| chat.skills_download());
    }

    /// Check the key just typed for `provider`, before it is kept; for Ollama, that it answers at
    /// `address`.
    pub fn chat_check(&mut self, provider: &str, address: &str) -> Result<(), String> {
        let p = provider_of(provider)?;
        let chat = self.chat_mut()?;
        chat.check(p, address.trim());
        Ok(())
    }

    /// List the models `provider` offers that can call tools.
    pub fn chat_list(&mut self, provider: &str, address: &str) -> Result<(), String> {
        let p = provider_of(provider)?;
        let chat = self.chat_mut()?;
        chat.list(p, address.trim());
        Ok(())
    }
}
