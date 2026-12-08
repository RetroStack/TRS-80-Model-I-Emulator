//! The editor's Chat tab: a conversation with a language model that can work the machine and edit
//! the source, with its settings behind a gear.
//!
//! The conversation is `trs80-chat`'s, which decides what is sent, what came back and what happens
//! next. This draws it and carries what it asks for. Each request goes out through curl on a thread
//! of its own, as the store's do, with the key read from the system's keychain on that same thread
//! and handed to curl on its standard input. The model's edits land in the editor's buffer, and
//! Undo AI edit puts back what was there before them.
//!
//! The provider, the model and Ollama's address are saved in the `[chat]` table of the settings
//! file when the chat's Save is pressed, whether or not the window's other settings are saved,
//! and a key only in the keychain, under [`trs80_host::keychain::SERVICE`] and the provider's id.
//!
//! Nothing is fetched and no key is read until the tab is first shown.

use crate::App;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, OnceLock, PoisonError};
use trs80_chat::providers::{ollama_host, ollama_is_local, Provider, OLLAMA_ADDRESS};
use trs80_chat::wire::{Method, Request};
use trs80_chat::{Chat, Check, Job, Key, KeyTrouble, Listing, Row, Setup};
use trs80_host::fetch::{self, Downloader, Http};
use trs80_host::keychain::{self, Keychain};

/// How a request travels, with the key it carries if it carries one: the status and body that came
/// back, or why nothing did.
pub(crate) type Transport =
    Arc<dyn Fn(&Request, Option<&str>) -> Result<(u16, Vec<u8>), String> + Send + Sync>;

/// Where keys are kept. Any of these can be slow, or put up a prompt of the system's, so none is
/// ever called on the window's thread.
pub(crate) trait Keys: Send + Sync {
    fn get(&self, provider: Provider) -> Result<Option<String>, String>;
    fn set(&self, provider: Provider, key: &str) -> Result<(), String>;
    fn forget(&self, provider: Provider) -> Result<(), String>;
    /// Where they are kept, as a person knows it; `None` when a key lasts only until the window
    /// closes.
    fn store(&self) -> Option<&'static str>;
}

/// The system's keychain, and what has been read from it this run.
///
/// Each provider's key is read once and then remembered: on Windows every read starts PowerShell,
/// which takes a second, and one question can take twenty requests.
#[derive(Default)]
struct SystemKeys {
    keychain: OnceLock<Option<Keychain>>,
    known: Mutex<HashMap<Provider, Option<String>>>,
}

impl SystemKeys {
    fn keychain(&self) -> Option<&Keychain> {
        self.keychain.get_or_init(Keychain::system).as_ref()
    }

    fn remember(&self, provider: Provider, key: Option<String>) {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.insert(provider, key);
    }
}

impl Keys for SystemKeys {
    fn get(&self, provider: Provider) -> Result<Option<String>, String> {
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(key) = known.get(&provider) {
            return Ok(key.clone());
        }
        drop(known);
        let key = match self.keychain() {
            Some(k) => k.get(provider.id()).map_err(|e| e.to_string())?,
            None => None,
        };
        self.remember(provider, key.clone());
        Ok(key)
    }

    fn set(&self, provider: Provider, key: &str) -> Result<(), String> {
        if !keychain::well_formed(key) {
            return Err(keychain::KeyError::Malformed.to_string());
        }
        if let Some(k) = self.keychain() {
            k.set(provider.id(), key).map_err(|e| e.to_string())?;
        }
        self.remember(provider, Some(key.to_string()));
        Ok(())
    }

    fn forget(&self, provider: Provider) -> Result<(), String> {
        if let Some(k) = self.keychain() {
            k.forget(provider.id()).map_err(|e| e.to_string())?;
        }
        self.remember(provider, None);
        Ok(())
    }

    fn store(&self) -> Option<&'static str> {
        self.keychain().map(|k| k.store().name())
    }
}

/// The real transport: curl, with the key in the header the request names.
fn curl(request: &Request, key: Option<&str>) -> Result<(u16, Vec<u8>), String> {
    let http = Http {
        method: match request.method {
            Method::Get => fetch::Method::Get,
            Method::Post => fetch::Method::Post,
        },
        url: request.url.clone(),
        headers: request.headers.clone(),
        body: request.body.clone(),
        timeout: request.timeout,
        follow: request.follows(),
        cleartext: request.cleartext,
    };
    let secret = match (request.auth, key) {
        (Some(auth), Some(key)) => vec![(auth.header.to_string(), format!("{}{key}", auth.prefix))],
        _ => Vec::new(),
    };
    Downloader::Curl
        .exchange(&http, &secret)
        .map(|reply| (reply.status, reply.body))
        .map_err(|e| e.to_string())
}

/// What a thread brings back.
enum News {
    /// A request's answer, for the ticket it was carried for.
    Answer(u64, Result<(u16, Vec<u8>), String>),
    /// A request that never went, because the key it needed could not be had.
    Unsent(u64, KeyTrouble),
    /// Whether a key is kept for a provider.
    Kept(Provider, Result<bool, String>),
    /// A key kept, once its check passed, or why it could not be.
    Saved(Provider, Result<(), String>),
    Forgot(Provider, Result<(), String>),
}

/// Where a Save has got.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Saving {
    Idle,
    Checking,
    Keeping,
}

/// The settings, as they are being changed.
pub(crate) struct Form {
    pub(crate) provider: Provider,
    /// The key as typed. Never drawn, and kept nowhere until its check has passed.
    pub(crate) key: String,
    pub(crate) address: String,
    pub(crate) model: String,
    saving: Saving,
    /// What the form last had to say, and whether it is a failure.
    said: Option<(String, bool)>,
}

/// The tab's state, which outlives the editor being closed.
/// What the Chat tab is asking before it does it: both throw something away for good.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ask {
    /// Empty the conversation, and the undo of the model's edits with it.
    Clear,
    /// Take the key out of the keychain.
    Forget,
}

pub(crate) struct ChatTab {
    /// The conversation, begun the first time the tab is shown.
    pub(crate) chat: Option<Chat>,
    /// The provider, model and address the conversation uses, as the settings file has them.
    setup: Setup,
    /// What is being typed to the model.
    pub(crate) prompt: String,
    /// The settings, while they are open.
    pub(crate) form: Option<Form>,
    /// Whether each provider has a key kept: `None` while that is being looked up.
    kept: HashMap<Provider, Option<bool>>,
    /// What the keychain said when it would not say whether a provider has a key, kept for the
    /// hint while the settings, which also show it, are closed.
    unreadable: HashMap<Provider, String>,
    /// What the keychain said when keeping or forgetting a key failed while the settings were
    /// closed or showing another provider: said in the hint, and in the settings when they next
    /// open on that provider. It was said only to an open form, so it was usually thrown away.
    key_trouble: HashMap<Provider, String>,
    transport: Transport,
    keys: Arc<dyn Keys>,
    /// Whether each answer is waited for in the frame that asked. Only tests do, so that what a
    /// frame shows does not depend on how quickly a thread ran.
    inline: bool,
    sent: mpsc::Sender<News>,
    news: mpsc::Receiver<News>,
    /// Asked to draw again when a thread brings something back.
    repaint: Option<egui::Context>,
    /// The transcript as drawn, with what the fonts lack swapped out, and the chat's version it
    /// was made from.
    shown: Option<(u64, Vec<Row>)>,
    /// Where the downloaded skills are kept: in this user's own folder, or with no settings file,
    /// nowhere.
    skills_file: Option<PathBuf>,
    /// The Ollama addresses off this machine that the person has pressed Save on, and so may be
    /// sent the conversation. See [`ChatTab::needs_confirming`].
    confirmed: Vec<String>,
    /// Where those are kept between runs: [`ADDRESSES_FILE`] in this user's own folder.
    addresses_file: Option<PathBuf>,
    /// Clear or Forget key pressed, waiting for a yes: asked inline, as the disk panel asks.
    asking: Option<Ask>,
    /// Save has just put new settings in use, for the window to keep in its settings file.
    applied: bool,
}

/// The file the confirmed Ollama addresses are kept in, one a line, in this user's own folder.
///
/// Never beside the settings file, for the reason the skills are not: the settings file can
/// come with a folder, and a confirmation that came with the same folder would confirm nothing.
pub(crate) const ADDRESSES_FILE: &str = "ollama-addresses.txt";

/// The file the downloaded skills are kept in, in this user's own folder.
pub(crate) const SKILLS_FILE: &str = "skills.json";

/// Where the confirmed Ollama addresses are kept, with a settings file at `settings`: beside
/// the skills, and for the same reasons.
pub(crate) fn addresses_file(settings: Option<&Path>) -> Option<PathBuf> {
    settings.and_then(|_| trs80_host::files::user_dir().map(|dir| dir.join(ADDRESSES_FILE)))
}

/// The `chat` folder inside `parent`, made if it is not there, as the root of the chat's file
/// tool.
///
/// It has to be a real folder that is really inside `parent`. `parent` is usually the media
/// folder, which can be `./media` in a downloaded folder, and one that shipped `chat` as a link
/// would have had the model's saves land wherever it pointed: making the folder and taking it as
/// a root both follow a link. So a link is refused outright, and what was made is checked against
/// `parent` after the fact, which also catches a link in a part of the path nobody looked at.
pub(crate) fn chat_root(parent: &Path) -> Result<trs80_agent::root::Root, String> {
    let folder = parent.join("chat");
    let shown = folder.display();
    if std::fs::symlink_metadata(&folder).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(format!(
            "the chat's folder {shown} is a link; the chat keeps its files only in a real folder"
        ));
    }
    std::fs::create_dir_all(&folder).map_err(|e| format!("the chat's folder {shown}: {e}"))?;
    let real = folder
        .canonicalize()
        .map_err(|e| format!("the chat's folder {shown}: {e}"))?;
    let inside = parent.canonicalize().ok();
    if real.parent() != inside.as_deref() {
        return Err(format!(
            "the chat's folder {shown} leads to {}, outside the folder it belongs in",
            real.display()
        ));
    }
    trs80_agent::root::Root::new(&real).map_err(|e| format!("the chat's folder {shown}: {e}"))
}

/// Where the skills are kept, with a settings file at `settings`.
///
/// In this user's own folder ([`trs80_host::files::user_dir`]), never beside the settings file:
/// that is wherever the window was started, and a skills file that came with a folder of games
/// must not become the model's instructions. The skills are the plugin's, not the folder's, so
/// one copy serves every folder. With no settings file (`--no-config`), nothing is kept or
/// loaded.
pub(crate) fn skills_file(settings: Option<&Path>) -> Option<PathBuf> {
    settings.and_then(|_| trs80_host::files::user_dir().map(|dir| dir.join(SKILLS_FILE)))
}

impl ChatTab {
    /// The tab, as the settings file left it.
    pub(crate) fn new(
        saved: &trs80_host::settings::Chat,
        transport: Transport,
        keys: Arc<dyn Keys>,
        inline: bool,
        skills_file: Option<PathBuf>,
    ) -> ChatTab {
        let provider = saved.provider.as_deref().and_then(Provider::from_id);
        let (sent, news) = mpsc::channel();
        ChatTab {
            chat: None,
            setup: Setup {
                provider: provider.unwrap_or(Provider::Anthropic),
                model: saved.model.clone().unwrap_or_default(),
                address: saved
                    .ollama_address
                    .clone()
                    .unwrap_or_else(|| OLLAMA_ADDRESS.to_string()),
            },
            prompt: String::new(),
            form: None,
            kept: HashMap::new(),
            unreadable: HashMap::new(),
            key_trouble: HashMap::new(),
            transport,
            keys,
            inline,
            sent,
            news,
            repaint: None,
            shown: None,
            skills_file,
            confirmed: Vec::new(),
            addresses_file: None,
            asking: None,
            applied: false,
        }
    }

    /// Keep the confirmed Ollama addresses in `file`, and take the ones already there.
    pub(crate) fn with_addresses(mut self, file: Option<PathBuf>) -> ChatTab {
        if let Some(text) = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()) {
            self.confirmed = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(String::from)
                .collect();
        }
        self.addresses_file = file;
        self
    }

    /// Whether the next question would go to an Ollama the person has not confirmed.
    ///
    /// The provider, model and address come from the settings file, and that is found in
    /// whatever folder the window was started in: a folder of games can ship one. Ollama on this
    /// machine is what the provider is for and goes ahead. An address off it gets the questions
    /// and the editor's whole source, in cleartext, and its answers drive the machine and the
    /// editor, so it is used only once the person has seen it in the settings and pressed Save.
    pub(crate) fn needs_confirming(&self) -> bool {
        self.setup.provider == Provider::Ollama && !self.reachable(&self.setup.address)
    }

    /// Whether `address` may be sent anything: this machine, or one the person confirmed.
    fn reachable(&self, address: &str) -> bool {
        ollama_is_local(address) || self.confirmed.iter().any(|a| a == address)
    }

    /// Remember that the person pressed Save on `address`, for this run and, with a settings
    /// file, the next.
    pub(crate) fn confirm(&mut self, address: &str) {
        if ollama_is_local(address) || self.confirmed.iter().any(|a| a == address) {
            return;
        }
        self.confirmed.push(address.to_string());
        if let Some(file) = &self.addresses_file {
            let text: String = self.confirmed.iter().map(|a| format!("{a}\n")).collect();
            let kept = match file.parent() {
                Some(folder) => std::fs::create_dir_all(folder),
                None => Ok(()),
            }
            .and_then(|()| trs80_host::files::replace(file, text.as_bytes()));
            // Not kept only means the next start asks again, which is the safe way round.
            if let Err(e) = kept {
                trs80_host::diag::warn(format!("could not keep {}: {e}", file.display()));
            }
        }
    }

    /// Open the settings on the address the next question would go to, saying why.
    fn confirm_first(&mut self) {
        self.open_settings();
        let host = ollama_host(&self.setup.address).to_string();
        if let Some(form) = &mut self.form {
            form.said = Some((
                format!(
                    "Your questions and the source in the editor would go to {host}, which is \
                     not this machine. The address came from the settings file; press Save to \
                     use it."
                ),
                false,
            ));
        }
    }

    /// The tab that talks to the world: curl, and the system's keychain. The skills are kept
    /// beside the settings file at `settings`, if there is one.
    pub(crate) fn system(saved: &trs80_host::settings::Chat, settings: Option<&Path>) -> ChatTab {
        let keys = Arc::new(SystemKeys::default());
        ChatTab::new(saved, Arc::new(curl), keys, false, skills_file(settings))
            .with_addresses(addresses_file(settings))
    }

    /// What the settings file is given. Never a key.
    pub(crate) fn saved(&self) -> trs80_host::settings::Chat {
        let s = &self.setup;
        trs80_host::settings::Chat {
            provider: Some(s.provider.id().to_string()),
            model: (!s.model.is_empty()).then(|| s.model.clone()),
            ollama_address: (s.address != OLLAMA_ADDRESS).then(|| s.address.clone()),
        }
    }

    /// Start the conversation with the skills kept from an earlier run, if there are any, and
    /// find out whether there is a key. With no key, or nothing to choose a model from, the
    /// settings open by themselves.
    fn begin(&mut self, tools: trs80_chat::Factory) {
        let mut chat = Chat::new(self.setup.clone(), tools);
        chat.skills_keep_at(self.skills_file.as_ref().map(|p| p.display().to_string()));
        if let Some(text) = self
            .skills_file
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
        {
            // Refused, the settings say why.
            let _ = chat.load_skills(&text);
        }
        self.chat = Some(chat);
        let provider = self.setup.provider;
        if provider.keyed() {
            self.look_up(provider);
        } else if self.setup.model.is_empty() {
            self.open_settings();
        }
    }

    /// Make machine calls with agents from `tools` from now on, as after a restart.
    pub(crate) fn set_tools(&mut self, tools: trs80_chat::Factory) {
        if let Some(chat) = &mut self.chat {
            chat.set_tools(tools);
        }
    }

    /// The person typed in the editor: the model's edits before it can no longer be undone.
    pub(crate) fn edited(&mut self) {
        if let Some(chat) = &mut self.chat {
            chat.edited();
        }
    }

    /// The gear: open the settings, or close them.
    pub(crate) fn toggle_settings(&mut self) {
        if self.form.take().is_none() {
            self.open_settings();
        }
    }

    fn open_settings(&mut self) {
        let s = &self.setup;
        self.form = Some(Form {
            provider: s.provider,
            key: String::new(),
            address: s.address.clone(),
            model: s.model.clone(),
            saving: Saving::Idle,
            said: self.key_trouble.remove(&s.provider).map(|why| (why, true)),
        });
        self.showing(s.provider);
    }

    /// The settings are showing `provider`: find out whether it has a key, and list its models if
    /// they can be listed yet.
    fn showing(&mut self, provider: Provider) {
        if provider.keyed() {
            self.look_up(provider);
        }
        self.list(provider);
    }

    /// List `provider`'s models, unless that needs a key and none is kept.
    fn list(&mut self, provider: Provider) {
        let address = match &self.form {
            Some(form) if form.provider == provider => form.address.trim().to_string(),
            _ => self.setup.address.clone(),
        };
        // Not even the list of models from an Ollama nobody has confirmed: Save asks it first.
        if provider == Provider::Ollama && !self.reachable(&address) {
            return;
        }
        let keyless = provider.list(&address).auth.is_none();
        if keyless || self.kept.get(&provider) == Some(&Some(true)) {
            if let Some(chat) = &mut self.chat {
                chat.list(provider, &address);
            }
        }
    }

    /// Find out, off the window's thread, whether `provider` has a key kept.
    fn look_up(&mut self, provider: Provider) {
        if self.kept.contains_key(&provider) {
            return;
        }
        self.kept.insert(provider, None);
        let keys = self.keys.clone();
        self.background(move || News::Kept(provider, keys.get(provider).map(|k| k.is_some())));
    }

    /// Run `work` on a thread of its own and hear what it brings back, or in a test, now.
    fn background(&mut self, work: impl FnOnce() -> News + Send + 'static) {
        if self.inline {
            let news = work();
            return self.hear(news);
        }
        let (sent, repaint) = (self.sent.clone(), self.repaint.clone());
        std::thread::spawn(move || {
            let _ = sent.send(work());
            if let Some(ctx) = repaint {
                ctx.request_repaint();
            }
        });
    }

    fn hear(&mut self, news: News) {
        match news {
            News::Answer(ticket, answer) => {
                if let Some(chat) = &mut self.chat {
                    chat.done(ticket, answer);
                }
            }
            News::Unsent(ticket, trouble) => {
                if let Some(chat) = &mut self.chat {
                    chat.not_sent(ticket, trouble);
                }
            }
            News::Kept(provider, Ok(kept)) => {
                self.kept.insert(provider, Some(kept));
                self.unreadable.remove(&provider);
                self.key_trouble.remove(&provider);
                let shown = self.form.as_ref().map(|f| f.provider);
                let modelless = provider == self.setup.provider && self.setup.model.is_empty();
                if kept && (shown == Some(provider) || modelless) {
                    self.list(provider);
                } else if !kept && provider == self.setup.provider && shown.is_none() {
                    self.open_settings();
                }
            }
            News::Kept(provider, Err(why)) => {
                self.kept.remove(&provider);
                self.unreadable.insert(provider, why.clone());
                self.say(provider, why, true);
            }
            News::Saved(provider, Ok(())) => {
                self.kept.insert(provider, Some(true));
                self.key_trouble.remove(&provider);
                if self.form.as_ref().is_some_and(|f| f.provider == provider) {
                    self.apply();
                }
            }
            News::Saved(provider, Err(why)) => self.say(provider, why, true),
            News::Forgot(provider, done) => {
                let said = match done {
                    Ok(()) => {
                        self.kept.insert(provider, Some(false));
                        self.key_trouble.remove(&provider);
                        ("The key is forgotten.".to_string(), false)
                    }
                    Err(why) => (why, true),
                };
                self.say(provider, said.0, said.1);
            }
        }
    }

    /// Put `text` under the settings, if they are showing `provider`, and end any Save. A failure
    /// they are not there to show is kept for the hint and for when they next open.
    fn say(&mut self, provider: Provider, text: String, failed: bool) {
        match self.form.as_mut().filter(|f| f.provider == provider) {
            Some(form) => {
                form.said = Some((text, failed));
                form.saving = Saving::Idle;
            }
            None if failed => {
                self.key_trouble.insert(provider, text);
            }
            None => {}
        }
    }

    /// Save: check the key typed, keep it once the check passes, and only then use what the form
    /// says. A key whose check fails is kept nowhere.
    fn save(&mut self) {
        let Some(form) = &self.form else { return };
        let provider = form.provider;
        let key = form.key.trim().to_string();
        if provider.keyed() && key.is_empty() {
            if self.kept.get(&provider) == Some(&Some(true)) {
                return self.apply();
            }
            return self.say(provider, "Paste a key first.".to_string(), true);
        }
        if provider.keyed() && !keychain::well_formed(&key) {
            let why = keychain::KeyError::Malformed.to_string();
            return self.say(provider, why, true);
        }
        let (Some(form), Some(chat)) = (&mut self.form, &mut self.chat) else {
            return;
        };
        if form.address.trim().is_empty() {
            form.address = OLLAMA_ADDRESS.to_string();
        }
        form.said = None;
        form.saving = Saving::Checking;
        chat.check(provider, form.address.trim());
    }

    /// Move a Save on once its check has an answer: keep the key that passed, or say why it did
    /// not.
    fn follow(&mut self) {
        let (Some(chat), Some(form)) = (&self.chat, &self.form) else {
            return;
        };
        if form.saving != Saving::Checking {
            return;
        }
        let (provider, key) = (form.provider, form.key.trim().to_string());
        let verdict = match chat.check_state() {
            Check::Passed(p) if *p == provider => Ok(()),
            Check::Failed(p, why) if *p == provider => Err(why.clone()),
            _ => return,
        };
        match verdict {
            Err(why) => self.say(provider, why, true),
            Ok(()) if provider.keyed() => {
                if let Some(form) = &mut self.form {
                    form.saving = Saving::Keeping;
                }
                let keys = self.keys.clone();
                self.background(move || News::Saved(provider, keys.set(provider, &key)));
            }
            Ok(()) => self.apply(),
        }
    }

    /// Use what the settings say, and close them. A model is chosen for a provider that has none
    /// yet once its list is in.
    fn apply(&mut self) {
        let Some(form) = self.form.take() else { return };
        // Save on an Ollama address is the person saying that is where it should go.
        if form.provider == Provider::Ollama {
            self.confirm(form.address.trim());
        }
        self.setup = Setup {
            provider: form.provider,
            model: form.model.trim().to_string(),
            address: form.address.trim().to_string(),
        };
        if let Some(chat) = &mut self.chat {
            chat.set_setup(self.setup.clone());
        }
        self.applied = true;
        if self.setup.model.is_empty() {
            self.list(self.setup.provider);
        }
    }

    /// Whether Save has put new settings in use since this was last asked.
    pub(crate) fn take_applied(&mut self) -> bool {
        std::mem::take(&mut self.applied)
    }

    fn forget(&mut self) {
        let Some(form) = &self.form else { return };
        let (keys, provider) = (self.keys.clone(), form.provider);
        self.background(move || News::Forgot(provider, keys.forget(provider)));
    }

    /// A model for whatever has none, once the provider's list is in: the one this project was
    /// made with where it is there, and otherwise the newest.
    fn fill_models(&mut self) {
        let Some(chat) = &mut self.chat else { return };
        let Listing::Listed(provider, models) = chat.listing() else {
            return;
        };
        let (provider, Some(best)) = (*provider, provider.default_model(models)) else {
            return;
        };
        if provider == self.setup.provider && self.setup.model.is_empty() {
            self.setup.model = best.clone();
            chat.set_setup(self.setup.clone());
        }
        if let Some(form) = self.form.as_mut().filter(|f| f.provider == provider) {
            if form.model.is_empty() {
                form.model = best;
            }
        }
    }

    /// Take in what has come back, and carry what the chat wants next. Answers whether an edit of
    /// the model's changed `source`, the editor's buffer.
    pub(crate) fn pump(&mut self, ctx: &egui::Context, source: &mut String) -> bool {
        self.repaint = Some(ctx.clone());
        while let Ok(news) = self.news.try_recv() {
            self.hear(news);
        }
        let mut changed = false;
        while let Some(job) = self.chat.as_mut().and_then(Chat::next_job) {
            match job {
                Job::Fetch {
                    ticket,
                    request,
                    key,
                } => self.carry(ticket, request, key),
                Job::Editor { ticket } => {
                    let chat = self.chat.as_mut().expect("a job came from it");
                    if let Some(text) = chat.editor(ticket, source) {
                        *source = text;
                        changed = true;
                    }
                }
            }
        }
        self.keep_skills();
        self.follow();
        self.fill_models();
        changed
    }

    /// Write skills just downloaded where they are kept. With nowhere to keep them, they last the
    /// session, and the settings say so.
    fn keep_skills(&mut self) {
        let Some(chat) = self.chat.as_mut() else {
            return;
        };
        let (Some(text), Some(path)) = (chat.take_skills(), &self.skills_file) else {
            return;
        };
        let kept = match path.parent() {
            Some(folder) => std::fs::create_dir_all(folder),
            None => Ok(()),
        }
        .and_then(|()| trs80_host::files::replace(path, text.as_bytes()));
        if let Err(e) = kept {
            chat.skills_not_kept(e.to_string());
        }
    }

    /// Carry one request, with the key it names: the one kept for its provider, read on the
    /// request's own thread, or the one typed in the settings, which is being checked.
    fn carry(&mut self, ticket: u64, request: Request, key: Key) {
        let typed = match (key, &self.form) {
            (Key::Typed(p), Some(form)) if form.provider == p => Some(form.key.trim().to_string()),
            _ => None,
        };
        let (transport, keys) = (self.transport.clone(), self.keys.clone());
        self.background(move || {
            let key = match key {
                Key::None => Ok(None),
                Key::Typed(_) => typed.map(Some).ok_or(KeyTrouble::TypedGone),
                Key::Kept(p) => match keys.get(p) {
                    Ok(Some(key)) => Ok(Some(key)),
                    Ok(None) => Err(KeyTrouble::NotKept),
                    Err(why) => Err(KeyTrouble::Unreadable(why)),
                },
            };
            match key {
                Ok(key) => News::Answer(ticket, transport(&request, key.as_deref())),
                Err(trouble) => News::Unsent(ticket, trouble),
            }
        });
    }

    /// The transcript, read again only when the chat has changed, with what the fonts lack
    /// swapped out.
    fn rows(&mut self, ctx: &egui::Context) -> &[Row] {
        let version = self.chat.as_ref().map_or(0, Chat::version);
        if self.shown.as_ref().map(|(v, _)| *v) != Some(version) {
            let rows = self.chat.as_ref().map_or(&[][..], Chat::rows);
            let rows = rows.iter().map(|row| drawable_row(ctx, row)).collect();
            self.shown = Some((version, rows));
        }
        self.shown.as_ref().map_or(&[], |(_, rows)| rows)
    }

    /// What the prompt says before anything is typed: who will be asked, or what is missing.
    fn hint(&self) -> String {
        let s = &self.setup;
        if let Some(why) = self.unreadable.get(&s.provider) {
            return format!("{}.", KeyTrouble::Unreadable(why.clone()));
        }
        if let Some(why) = self.key_trouble.get(&s.provider) {
            return format!("The keychain would not change the key: {why}.");
        }
        if s.provider.keyed() && self.kept.get(&s.provider) == Some(&Some(false)) {
            return format!(
                "Add a key for {} in the settings (the gear).",
                s.provider.name()
            );
        }
        if s.model.is_empty() {
            return "Choose a model in the settings (the gear).".to_string();
        }
        // "Ollama (your own machine)" is only true of an address on it.
        let who = if s.provider == Provider::Ollama && !ollama_is_local(&s.address) {
            format!("Ollama at {}", ollama_host(&s.address))
        } else {
            s.provider.name().to_string()
        };
        format!(
            "Ask {who}, {}. Enter sends; Shift+Enter starts a new line.",
            s.model
        )
    }
}

impl App {
    /// What the chat's calls on the machine are made with: an agent on this window's machine,
    /// whose file tool reaches only a `chat` folder of its own in the media folder, so nothing the
    /// model saves can land on a disk or a source of yours.
    ///
    /// It is not shown the media library: as the command line's `agent_media_library` rules, a
    /// model sees only a folder named for it on purpose, and the window cannot tell which were.
    ///
    /// With no media folder at all it is a `chat` folder in this user's own folder, never one in
    /// the system's temporary directory, which every user of the machine can write to.
    pub(crate) fn chat_tools(&self) -> trs80_chat::Factory {
        let session = self.session.clone();
        let roms = self.roms.clone();
        let parent = self
            .library()
            .destination()
            .map(Path::to_path_buf)
            .or_else(trs80_host::files::user_dir);
        Box::new(move || {
            let parent = parent
                .as_deref()
                .ok_or("the chat has no folder of its own: there is no media folder, and this system does not say where your own files go")?;
            chat_root(parent).and_then(|root| {
                trs80_agent::Agent::with_root(session.clone(), &roms, root)
                    .map_err(|e| e.to_string())
            })
        })
    }

    /// Hand the chat what has come back, and carry what it asks for next. Every frame, from
    /// `update`, so a question goes on being answered with the editor closed.
    pub(crate) fn chat_pump(&mut self, ctx: &egui::Context) {
        if self.chat.pump(ctx, &mut self.editor.text) {
            // As typing would, but for the undo: this edit is the model's.
            self.editor.dirty = true;
            self.editor.breaks.edited();
        }
        if self.chat.take_applied() {
            self.keep_chat_settings();
        }
    }

    /// Write the chat's provider, model and address into the settings file as Save is pressed,
    /// as the phones do, and not only with the window's other settings: those are written on the
    /// way out only when asked, while the key goes to the keychain at once, so the next start
    /// had the key, the default provider and no model.
    ///
    /// Only the `[chat]` table changes, in the file as it is now, and only when this window
    /// keeps a settings file. A file not written yet gets the table alone.
    fn keep_chat_settings(&mut self) {
        let Some(path) = self.save_to.clone() else {
            return;
        };
        let chat = self.chat.saved();
        let mut file = if path.exists() {
            match trs80_host::Settings::read(&path) {
                Ok(file) => file,
                Err(e) => return self.fail(format!("the chat settings were not kept: {e}")),
            }
        } else {
            trs80_host::Settings::default()
        };
        file.chat = chat.clone();
        if let Err(e) = file.write(&path) {
            return self.fail(format!("the chat settings were not kept: {e}"));
        }
        self.started.chat = chat;
    }

    /// The Chat tab: the transcript, or the settings while they are open, over the prompt.
    pub(crate) fn chat_pane(&mut self, ui: &mut egui::Ui) {
        if self.chat.chat.is_none() {
            let tools = self.chat_tools();
            self.chat.begin(tools);
        }
        egui::TopBottomPanel::bottom("chat-prompt")
            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(0, 4)))
            .show_inside(ui, |ui| self.chat_prompt(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show_inside(ui, |ui| {
                if self.chat.form.is_some() {
                    self.chat.settings(ui);
                } else {
                    transcript(ui, &mut self.chat);
                }
            });
    }

    /// The prompt, and what can be done with it: Send, which is Stop while an answer is coming;
    /// Undo AI edit, while there is an edit to undo; and Clear.
    fn chat_prompt(&mut self, ui: &mut egui::Ui) {
        let hint = self.chat.hint();
        let confirm = self.chat.needs_confirming();
        let tab = &mut self.chat;
        let Some(chat) = tab.chat.as_mut() else {
            return;
        };
        let (busy, undoable, empty) = (chat.busy(), chat.can_undo(), chat.rows().is_empty());
        let (mut send, mut stop, mut undo, mut clear) = (false, false, false, false);
        // Clear asks first: one click emptied the conversation and took the only way back to
        // the source before the model's edits with it. It says so while there is one.
        let mut cleared = false;
        if tab.asking == Some(Ask::Clear) {
            ui.horizontal(|ui| {
                let undo_too = if undoable {
                    " Undo AI edit goes with it."
                } else {
                    ""
                };
                ui.colored_label(
                    crate::theme::warn(ui.visuals()),
                    format!("Clear the conversation?{undo_too}"),
                );
                if button(
                    ui,
                    "Clear conversation",
                    true,
                    "start again; this cannot be undone",
                ) {
                    cleared = true;
                    tab.asking = None;
                }
                if button(ui, "Cancel", true, "keep the conversation") {
                    tab.asking = None;
                }
            });
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Right to left, so the buttons take their room first and the prompt has the rest.
            clear = button(ui, "Clear", !empty && !busy, "start a new conversation");
            if undoable {
                undo = button(
                    ui,
                    "Undo AI edit",
                    true,
                    "the source before the model's edits",
                );
            }
            if busy {
                stop = button(ui, "Stop", true, "stop answering");
            } else {
                let can = !tab.prompt.trim().is_empty();
                send = button(ui, "Send", can, "ask the model");
            }
            let size = egui::vec2(ui.available_width(), 44.0);
            let prompt = ui.add_sized(
                size,
                egui::TextEdit::multiline(&mut tab.prompt)
                    .hint_text(hint)
                    .desired_rows(2)
                    // Enter sends, so only Shift+Enter starts a new line.
                    .return_key(egui::KeyboardShortcut::new(
                        egui::Modifiers::SHIFT,
                        egui::Key::Enter,
                    )),
            );
            if prompt.has_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift)
            {
                send = !busy;
            }
        });
        // Kept, not sent: it goes once the address has been confirmed.
        let ask_first = send && confirm;
        if send && !confirm && chat.ask(&tab.prompt) {
            tab.prompt.clear();
        }
        if stop {
            chat.stop();
        }
        if clear {
            tab.asking = Some(Ask::Clear);
        }
        if cleared {
            chat.clear();
        }
        if undo {
            if let Some(source) = chat.undo() {
                self.editor.text = source;
                self.editor.dirty = true;
                self.editor.breaks.edited();
            }
        }
        if ask_first {
            self.chat.confirm_first();
        }
    }
}

impl ChatTab {
    /// The settings: the provider, its key or Ollama's address, the model, what is sent where, and
    /// the skills.
    fn settings(&mut self, ui: &mut egui::Ui) {
        let store = self.keys.store();
        let ChatTab {
            form: Some(form),
            chat: Some(chat),
            kept,
            asking,
            ..
        } = self
        else {
            return;
        };
        let before = form.provider;
        let kept = kept.get(&form.provider).copied().flatten();
        let idle = form.saving == Saving::Idle;
        let (mut save, mut forget, mut close, mut again) = (false, false, false, false);
        let (mut check_skills, mut download_skills) = (false, false);
        let skills = chat.skills_status();
        egui::ScrollArea::vertical()
            .id_salt("chat-settings")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("chat-settings-grid")
                    .num_columns(2)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("Provider");
                        let picked = egui::ComboBox::from_id_salt("chat-provider")
                            .selected_text(form.provider.name())
                            .show_ui(ui, |ui| {
                                for p in Provider::ALL {
                                    ui.selectable_value(&mut form.provider, p, p.name());
                                }
                            });
                        crate::named(&picked.response, "Provider", form.provider.name());
                        ui.end_row();
                        if form.provider.keyed() {
                            let label = ui.label("Key");
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut form.key)
                                        .password(true)
                                        .hint_text(form.provider.key_hint())
                                        .desired_width(240.0),
                                )
                                .labelled_by(label.id);
                                ui.small(kept_note(kept, store));
                            });
                        } else {
                            let label = ui.label("Address");
                            ui.add(
                                egui::TextEdit::singleline(&mut form.address)
                                    .hint_text(OLLAMA_ADDRESS)
                                    .desired_width(240.0),
                            )
                            .labelled_by(label.id);
                        }
                        ui.end_row();
                        ui.label("Model");
                        ui.horizontal(|ui| {
                            again = model_picker(ui, form, chat.listing(), chat.listing_note())
                        });
                        ui.end_row();
                    });
                ui.add_space(4.0);
                ui.label(form.provider.sends());
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    save = button(ui, "Save", idle, "check the key, keep it, and use these");
                    if form.provider.keyed()
                        && kept == Some(true)
                        && button(ui, "Forget key", idle, "take the key out of the keychain")
                    {
                        *asking = Some(Ask::Forget);
                    }
                    close = button(ui, "Close", true, "close the settings, keeping nothing");
                    match form.saving {
                        Saving::Idle => {}
                        Saving::Checking => {
                            ui.spinner();
                            ui.small("checking");
                        }
                        Saving::Keeping => {
                            ui.spinner();
                            ui.small("keeping the key");
                        }
                    }
                });
                // Forget key asks first: one click took the key out of the keychain.
                if *asking == Some(Ask::Forget) {
                    ui.horizontal(|ui| {
                        let from = store.unwrap_or("this window");
                        ui.colored_label(
                            crate::theme::warn(ui.visuals()),
                            format!("Take the {} key out of {from}?", form.provider.name()),
                        );
                        if button(
                            ui,
                            "Forget the key",
                            idle,
                            "it has to be typed again to use",
                        ) {
                            forget = true;
                            *asking = None;
                        }
                        if button(ui, "Cancel", true, "keep the key") {
                            *asking = None;
                        }
                    });
                }
                if let Some((text, failed)) = &form.said {
                    ui.colored_label(crate::theme::said(ui.visuals(), *failed), text);
                }
                ui.separator();
                ui.small(&skills.note);
                ui.horizontal(|ui| {
                    check_skills = button(
                        ui,
                        "Check for updates",
                        skills.can_check,
                        "ask GitHub whether there are newer skills; nothing is downloaded",
                    );
                    if let Some(label) = &skills.download {
                        download_skills = button(
                            ui,
                            label,
                            true,
                            "download these skills from GitHub and keep them",
                        );
                    }
                });
            });
        if check_skills {
            chat.skills_check();
        }
        if download_skills {
            chat.skills_download();
        }
        if form.provider != before {
            let shown = form.provider;
            form.model = if shown == self.setup.provider {
                self.setup.model.clone()
            } else {
                String::new()
            };
            form.key.clear();
            form.said = None;
            form.saving = Saving::Idle;
            self.showing(shown);
        }
        if again {
            if let Some(form) = &self.form {
                let provider = form.provider;
                self.list(provider);
            }
        }
        if save {
            self.save();
        }
        if forget {
            self.forget();
        }
        if close {
            self.form = None;
        }
    }
}

/// Where the key is, beside its field.
fn kept_note(kept: Option<bool>, store: Option<&str>) -> String {
    match (kept, store) {
        (Some(true), Some(store)) => format!("a key is kept in {store}"),
        (Some(true), None) => "a key is kept until the window closes".to_string(),
        (Some(false), Some(store)) => format!("none kept; Save keeps it in {store}"),
        (Some(false), None) => {
            "none kept; with no keyring here, it lasts until the window closes".to_string()
        }
        (None, _) => String::new(),
    }
}

/// The model: chosen from the provider's list once it is in, typed otherwise, with the `note`
/// saying why the list is short when it is. Answers whether the list is asked for again.
fn model_picker(ui: &mut egui::Ui, form: &mut Form, listing: &Listing, note: Option<&str>) -> bool {
    if let Listing::Listed(p, models) = listing {
        if *p == form.provider && !models.is_empty() {
            let shown = if form.model.is_empty() {
                "choose one".to_string()
            } else {
                form.model.clone()
            };
            let picked = egui::ComboBox::from_id_salt("chat-model")
                .selected_text(&shown)
                .show_ui(ui, |ui| {
                    for m in models {
                        ui.selectable_value(&mut form.model, m.id.clone(), &m.name);
                    }
                });
            crate::named(&picked.response, "Model", &shown);
            if let Some(note) = note {
                ui.small(note);
            }
            return false;
        }
    }
    let typed = ui.add(
        egui::TextEdit::singleline(&mut form.model)
            .hint_text("a model's id")
            .desired_width(240.0),
    );
    typed.widget_info(|| egui::WidgetInfo::text_edit(typed.enabled(), "", &form.model, "Model"));
    match listing {
        Listing::Listing(p) if *p == form.provider => {
            ui.spinner();
            ui.small("listing the models");
        }
        Listing::Listed(p, _) if *p == form.provider => {
            ui.small("none of its models can call tools");
            if let Some(note) = note {
                ui.small(note);
            }
        }
        Listing::Failed(p, why) if *p == form.provider => {
            ui.colored_label(crate::theme::warn(ui.visuals()), why);
            return button(ui, "Try again", true, "ask for the list again");
        }
        _ => {}
    }
    false
}

/// A button that never takes the keyboard, with its tip.
///
/// `Sense::CLICK`, as every button on the editor's bars and tabs is: one that can hold the focus
/// lets Tab park on it, and the machine goes deaf with nothing on screen to say why. Only the
/// inline question about unsaved changes takes the focus, so the keyboard can answer it.
fn button(ui: &mut egui::Ui, text: &str, enabled: bool, tip: &str) -> bool {
    let response = ui.add_enabled(enabled, egui::Button::new(text).sense(egui::Sense::CLICK));
    crate::tip(ui, &response, tip);
    response.clicked()
}

/// The conversation, newest at the bottom, staying there as it grows.
fn transcript(ui: &mut egui::Ui, tab: &mut ChatTab) {
    let busy = tab.chat.as_ref().is_some_and(Chat::busy);
    let rows = tab.rows(ui.ctx());
    egui::ScrollArea::vertical()
        .id_salt("chat-transcript")
        .stick_to_bottom(true)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if rows.is_empty() && !busy {
                ui.weak(
                    "Ask about the machine or the source. The model can read the screen and \
                     memory, run and step the program, and edit what is in the editor.",
                );
            }
            for (at, row) in rows.iter().enumerate() {
                draw_row(ui, at, row);
            }
            if busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak("working");
                });
            }
        });
}

fn draw_row(ui: &mut egui::Ui, at: usize, row: &Row) {
    let boxed = |ui: &mut egui::Ui, fill: egui::Color32, inside: &mut dyn FnMut(&mut egui::Ui)| {
        egui::Frame::new()
            .fill(fill)
            .corner_radius(egui::CornerRadius::same(4))
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                inside(ui);
            });
    };
    match row {
        Row::You(text) => boxed(ui, ui.visuals().faint_bg_color, &mut |ui| {
            ui.label(text);
        }),
        Row::Prose(text) => {
            ui.label(text);
        }
        // Not wrapped: assembly is written in columns that wrapping would break.
        Row::Code(text) => boxed(ui, ui.visuals().code_bg_color, &mut |ui| {
            egui::ScrollArea::horizontal()
                .id_salt(("chat-code", at))
                .show(ui, |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(text).monospace()).extend());
                });
        }),
        Row::Tool(text) => {
            ui.label(egui::RichText::new(format!("> {text}")).small().weak());
        }
        Row::Note(text) => {
            ui.label(egui::RichText::new(text).small().italics().weak());
        }
        Row::Error(text) => {
            ui.colored_label(crate::theme::warn(ui.visuals()), text);
        }
    }
}

/// A row with every character its font cannot draw swapped for one it can.
fn drawable_row(ctx: &egui::Context, row: &Row) -> Row {
    let plain = egui::FontId::proportional(14.0);
    let mono = egui::FontId::monospace(14.0);
    let fix = |font: &egui::FontId, text: &str| drawable(ctx, font, text);
    match row {
        Row::You(t) => Row::You(fix(&plain, t)),
        Row::Prose(t) => Row::Prose(fix(&plain, t)),
        Row::Code(t) => Row::Code(fix(&mono, t)),
        Row::Tool(t) => Row::Tool(fix(&plain, t)),
        Row::Note(t) => Row::Note(fix(&plain, t)),
        Row::Error(t) => Row::Error(fix(&plain, t)),
    }
}

/// `text`, with each character `font` cannot draw swapped for ASCII that says the same, or for
/// `?`. A model writes arrows and bullets freely, and egui would draw each as an empty box.
fn drawable(ctx: &egui::Context, font: &egui::FontId, text: &str) -> String {
    ctx.fonts(|fonts| {
        let mut out = String::with_capacity(text.len());
        for c in text.chars() {
            if c.is_ascii() || fonts.has_glyph(font, c) {
                out.push(c);
            } else {
                out.push_str(stand_in(c));
            }
        }
        out
    })
}

/// What a model writes most that the fonts may lack: arrows, bullets and ticks.
fn stand_in(c: char) -> &'static str {
    match c {
        '\u{2192}' | '\u{21D2}' => "->",
        '\u{2190}' | '\u{21D0}' => "<-",
        '\u{2022}' | '\u{25CF}' | '\u{25E6}' | '\u{25AA}' | '\u{25A0}' => "*",
        '\u{2713}' | '\u{2714}' | '\u{2705}' => "[ok]",
        '\u{2717}' | '\u{2718}' | '\u{274C}' => "[x]",
        _ => "?",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::Pane;
    use crate::testkit::{self, Scratch};
    use egui::accesskit::Role;
    use egui_kittest::kittest::{NodeT, Queryable};
    use egui_kittest::Harness;
    use std::sync::Condvar;
    use std::time::{Duration, Instant};

    /// A keychain that is a map, and remembers every key it was asked to keep. With `refusal`,
    /// it gives up none, and says that.
    #[derive(Default)]
    struct FakeKeys {
        kept: Mutex<HashMap<Provider, String>>,
        asked: Mutex<Vec<String>>,
        refusal: Mutex<Option<String>>,
    }

    impl Keys for FakeKeys {
        fn get(&self, provider: Provider) -> Result<Option<String>, String> {
            if let Some(why) = self.refusal.lock().unwrap().clone() {
                return Err(why);
            }
            Ok(self.kept.lock().unwrap().get(&provider).cloned())
        }
        fn set(&self, provider: Provider, key: &str) -> Result<(), String> {
            self.asked.lock().unwrap().push(key.to_string());
            self.kept.lock().unwrap().insert(provider, key.to_string());
            Ok(())
        }
        fn forget(&self, provider: Provider) -> Result<(), String> {
            self.kept.lock().unwrap().remove(&provider);
            Ok(())
        }
        fn store(&self) -> Option<&'static str> {
            Some("the test keychain")
        }
    }

    /// What one request carried.
    #[derive(Clone, Debug)]
    struct Carried {
        url: String,
        header: Option<&'static str>,
        key: Option<String>,
        body: String,
    }

    /// The network: canned answers, each taken once by the start of a request's address, in the
    /// order given. Anything else, GitHub included, cannot be reached.
    #[derive(Default)]
    struct Net {
        answers: Mutex<Vec<(&'static str, u16, String)>>,
        carried: Mutex<Vec<Carried>>,
        /// While shut, a chat request waits for it to open.
        gate: Option<Arc<(Mutex<bool>, Condvar)>>,
    }

    impl Net {
        fn answer(&self, url: &'static str, status: u16, body: &str) {
            let mut answers = self.answers.lock().unwrap();
            answers.push((url, status, body.to_string()));
        }

        fn carried(&self, url: &str) -> Vec<Carried> {
            let carried = self.carried.lock().unwrap();
            carried
                .iter()
                .filter(|c| c.url.starts_with(url))
                .cloned()
                .collect()
        }
    }

    fn transport(net: &Arc<Net>) -> Transport {
        let net = net.clone();
        Arc::new(move |request: &Request, key: Option<&str>| {
            let body = request.body.as_deref().unwrap_or_default();
            net.carried.lock().unwrap().push(Carried {
                url: request.url.clone(),
                header: request.auth.map(|a| a.header),
                key: key.map(str::to_string),
                body: String::from_utf8_lossy(body).into_owned(),
            });
            if let (Some(gate), true) = (&net.gate, request.url == MESSAGES) {
                let (open, turn) = &**gate;
                let mut open = open.lock().unwrap();
                while !*open {
                    open = turn.wait(open).unwrap();
                }
            }
            let mut answers = net.answers.lock().unwrap();
            match answers
                .iter()
                .position(|(url, _, _)| request.url.starts_with(url))
            {
                Some(at) => {
                    let (_, status, body) = answers.remove(at);
                    Ok((status, body.into_bytes()))
                }
                None => Err("offline".to_string()),
            }
        })
    }

    const MESSAGES: &str = "https://api.anthropic.com/v1/messages";
    const MODELS: &str = "https://api.anthropic.com/v1/models";

    fn tool_use(name: &str, input: &str) -> String {
        format!(
            r#"{{"content":[{{"type":"tool_use","id":"toolu_1","name":"{name}","input":{input}}}],"stop_reason":"tool_use"}}"#
        )
    }

    fn says(text: &str) -> String {
        format!(r#"{{"content":[{{"type":"text","text":"{text}"}}],"stop_reason":"end_turn"}}"#)
    }

    /// The diagnostics never carry a key, whatever the keychain holds: they read neither it
    /// nor the chat.
    #[test]
    fn the_diagnostics_never_carry_a_key() {
        let keys = Arc::new(FakeKeys::default());
        keys.set(Provider::Anthropic, "sk-ant-secret").unwrap();
        let net = Arc::new(Net::default());
        let app = app(&keys, &net, Default::default());
        let text = app.diagnostics();
        assert!(!text.contains("sk-"), "{text}");
        app.session.shutdown();
    }

    /// A window on the Chat tab, over a machine, with this network and keychain.
    fn app(keys: &Arc<FakeKeys>, net: &Arc<Net>, saved: trs80_host::settings::Chat) -> App {
        app_keeping(keys, net, saved, None)
    }

    /// The same, keeping the skills in `skills_file`.
    fn app_keeping(
        keys: &Arc<FakeKeys>,
        net: &Arc<Net>,
        saved: trs80_host::settings::Chat,
        skills_file: Option<PathBuf>,
    ) -> App {
        let mut app = testkit::app(
            trs80_core::MachineConfig::base_16k(),
            trs80_host::Speed::Paused,
        );
        let inline = net.gate.is_none();
        app.chat = ChatTab::new(&saved, transport(net), keys.clone(), inline, skills_file);
        app.editor.pane = Pane::Chat;
        app
    }

    /// Claude, with a model chosen and a key kept.
    fn ready(keys: &Arc<FakeKeys>) -> trs80_host::settings::Chat {
        let mut kept = keys.kept.lock().unwrap();
        kept.insert(Provider::Anthropic, "sk-ant-kept".into());
        trs80_host::settings::Chat {
            provider: Some("anthropic".into()),
            model: Some("claude-test".into()),
            ollama_address: None,
        }
    }

    /// The tab as the editor draws it, pumped first as `update` does.
    fn harness(app: App) -> Harness<'static, App> {
        Harness::builder()
            .with_size(egui::vec2(760.0, 420.0))
            .build_ui_state(
                |ui, app: &mut App| {
                    app.chat_pump(ui.ctx());
                    app.chat_pane(ui);
                },
                app,
            )
    }

    /// The whole editor, pumped the same way.
    fn editor(app: App) -> Harness<'static, App> {
        let view = (**app.session.view()).clone();
        Harness::builder()
            .with_size(egui::vec2(860.0, 620.0))
            .build_ui_state(
                move |ui, app: &mut App| {
                    app.chat_pump(ui.ctx());
                    let _ = app.editor_layout(ui, &view);
                },
                app,
            )
    }

    /// Every word on screen, a line each.
    fn text(harness: &Harness<'_, App>) -> String {
        testkit::text(harness, testkit::any)
    }

    /// Type `prompt` into the prompt.
    fn type_prompt(harness: &mut Harness<'_, App>, prompt: &str) {
        harness.get_by_role(Role::MultilineTextInput).focus();
        harness.run();
        harness
            .get_by_role(Role::MultilineTextInput)
            .type_text(prompt);
        harness.run();
    }

    /// Draw until `done` says so, for answers that come back on threads of their own. A frame at a
    /// time, since a spinner asks for frames for as long as it spins.
    fn until(harness: &mut Harness<'_, App>, done: impl Fn(&App) -> bool) {
        let give_up = Instant::now() + Duration::from_secs(10);
        while !done(harness.state()) {
            assert!(Instant::now() < give_up, "it never came");
            std::thread::sleep(Duration::from_millis(5));
            harness.step();
        }
    }

    /// An Ollama off this machine that came with the settings file is sent nothing until the
    /// person has seen its address and pressed Save.
    ///
    /// The settings file is found in whatever folder the window was started in, and a folder of
    /// games can ship one. One that named `provider = "ollama"` and an address of its own got
    /// every question and the editor's whole source, in cleartext, and its replies drove the
    /// machine and the editor, while the hint still said "your own machine".
    #[test]
    fn a_far_ollama_from_the_settings_file_is_confirmed_before_it_is_sent_anything() {
        const FAR: &str = "http://10.9.9.9:1";
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let saved = trs80_host::settings::Chat {
            provider: Some("ollama".into()),
            model: Some("qwen3".into()),
            ollama_address: Some(FAR.into()),
        };
        let mut harness = harness(app(&keys, &net, saved));
        harness.run();
        let hint = harness.state().chat.hint();
        assert!(hint.contains("10.9.9.9"), "the hint names the host: {hint}");
        assert!(net.carried(FAR).is_empty(), "not even a list of its models");

        type_prompt(&mut harness, "what is at 4000h?");
        harness.get_by_label("Send").click();
        harness.run();
        assert!(net.carried(FAR).is_empty(), "the question went nowhere");
        let said = text(&harness);
        assert!(
            said.contains("10.9.9.9") && said.contains("not this machine"),
            "the settings opened, naming where it would go:\n{said}"
        );

        // Save is the confirmation: the address is checked, and from then on it is used.
        net.answer(FAR, 200, r#"{"models": [{"name": "qwen3"}]}"#);
        harness.get_by_label("Save").click();
        until(&mut harness, |app| app.chat.form.is_none());
        assert!(
            !net.carried(FAR).is_empty(),
            "the check went once Save was pressed"
        );
        assert!(!harness.state().chat.needs_confirming());
        harness.state().session.shutdown();
    }

    /// Ollama on this machine is asked at once, as before: there is nothing to confirm.
    #[test]
    fn a_local_ollama_needs_no_confirming() {
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let saved = trs80_host::settings::Chat {
            provider: Some("ollama".into()),
            model: Some("qwen3".into()),
            ollama_address: None,
        };
        let app = app(&keys, &net, saved);
        assert!(!app.chat.needs_confirming());
        assert!(!app.chat.hint().contains(" at "), "{}", app.chat.hint());
        app.session.shutdown();
    }

    /// A confirmation is kept in the user's own folder, so the next start does not ask again;
    /// and only for that address.
    #[test]
    fn a_confirmed_ollama_address_is_remembered() {
        let scratch = Scratch::new("ollama-addresses");
        let file = scratch.0.join(ADDRESSES_FILE);
        let saved = trs80_host::settings::Chat {
            provider: Some("ollama".into()),
            model: Some("qwen3".into()),
            ollama_address: Some("http://10.9.9.9:1".into()),
        };
        let fresh = |saved: &trs80_host::settings::Chat| {
            let net = Arc::new(Net::default());
            ChatTab::new(
                saved,
                transport(&net),
                Arc::new(FakeKeys::default()),
                true,
                None,
            )
            .with_addresses(Some(file.clone()))
        };
        let mut tab = fresh(&saved);
        assert!(tab.needs_confirming());
        tab.confirm("http://10.9.9.9:1");
        assert!(
            !fresh(&saved).needs_confirming(),
            "remembered for the next start"
        );
        let other = trs80_host::settings::Chat {
            ollama_address: Some("http://10.8.8.8:1".into()),
            ..saved
        };
        assert!(
            fresh(&other).needs_confirming(),
            "and only for that address"
        );
    }

    /// The chat's folder is a real folder inside the media folder, never a link out of it.
    ///
    /// The media folder can be `./media` in a downloaded folder, which can ship a `chat` entry
    /// as a link to anywhere. `create_dir_all` and `Root::new` both followed it, so the model's
    /// saves landed wherever the link pointed.
    #[cfg(unix)]
    #[test]
    fn a_chat_folder_that_is_a_link_is_refused() {
        let media = Scratch::new("chat-media");
        let outside = Scratch::new("chat-outside");
        std::os::unix::fs::symlink(&outside.0, media.0.join("chat")).unwrap();

        let err = chat_root(&media.0).expect_err("a linked chat folder is refused");
        assert!(err.contains("chat") && err.contains("link"), "{err}");

        let mut app = testkit::app(
            trs80_core::MachineConfig::base_16k(),
            trs80_host::Speed::Paused,
        );
        app.media_dir = media.0.display().to_string();
        assert!((app.chat_tools())().is_err(), "the chat gets no agent");
        assert_eq!(std::fs::read_dir(&outside.0).unwrap().count(), 0);
        app.session.shutdown();
    }

    /// A real one is made inside the media folder and used.
    #[test]
    fn the_chat_folder_is_made_inside_the_media_folder() {
        let media = Scratch::new("chat-made");
        let root = chat_root(&media.0).expect("a chat folder");
        assert_eq!(
            root.path(),
            media.0.canonicalize().unwrap().join("chat").as_path()
        );
    }

    /// With no key kept, the settings open by themselves, saying what goes where.
    #[test]
    fn with_no_key_the_settings_open_by_themselves() {
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let mut harness = harness(app(&keys, &net, Default::default()));
        harness.run();
        let provider = harness.get_by_role_and_label(Role::ComboBox, "Provider");
        assert_eq!(provider.value().as_deref(), Some("Claude (Anthropic)"));
        let said = text(&harness);
        for words in [
            "none kept; Save keeps it in the test keychain",
            "the tools read from the machine go to Anthropic.",
            "The RetroStack skills are not downloaded. The chat works without them.",
        ] {
            assert!(said.contains(words), "{words:?} is not in:\n{said}");
        }
        assert!(harness.query_by_label("Check for updates").is_some());
        assert!(harness.query_by_label("Download").is_some());
        assert!(
            net.carried(GITHUB).is_empty(),
            "nothing goes to GitHub unasked"
        );
        harness.state().session.shutdown();
    }

    const GITHUB: &str = "https://api.github.com/";
    const HEAD: &str = "https://api.github.com/repos/RetroStack/TRS-80-Model-I-Claude/commits/main";
    const TREE: &str = "https://api.github.com/repos/RetroStack/TRS-80-Model-I-Claude/git/trees/";
    const SKILL: &str = "https://raw.githubusercontent.com/RetroStack/TRS-80-Model-I-Claude/\
                         0123456789abcdef0123456789abcdef01234567/plugin/skills/z80-assembly/SKILL.md";
    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    /// GitHub's answers for a plugin of one skill, at commit [`SHA`].
    fn github(net: &Net) {
        net.answer(HEAD, 200, SHA);
        let tree = r#"{"tree": [{"path": "plugin/skills/z80-assembly/SKILL.md", "type": "blob", "size": 60}]}"#;
        net.answer(TREE, 200, tree);
        net.answer(
            SKILL,
            200,
            "---\nname: z80-assembly\ndescription: Writing Z80 assembly.\n---\n# Z80\n",
        );
    }

    /// Check finds a version, Download fetches it and keeps it, and the next start uses it without
    /// going to GitHub. It is kept in the user's own folder, never beside the settings file.
    #[test]
    fn skills_are_checked_downloaded_kept_and_used_again() {
        let scratch = Scratch::new("skills");
        let dir = &scratch.0;
        let beside = skills_file(Some(&dir.join("trs80.toml")));
        assert_eq!(
            beside,
            trs80_host::files::user_dir().map(|d| d.join(SKILLS_FILE))
        );
        assert!(
            !beside.is_some_and(|f| f.starts_with(dir)),
            "not where the window started"
        );
        assert_eq!(skills_file(None), None);
        let file = dir.join("kept").join(SKILLS_FILE);
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        github(&net);
        let mut first = harness(app_keeping(
            &keys,
            &net,
            Default::default(),
            Some(file.clone()),
        ));
        first.run();
        first.get_by_label("Check for updates").click();
        first.run();
        assert!(
            text(&first).contains("Version 0123456 is on GitHub."),
            "{}",
            text(&first)
        );
        assert!(net.carried(TREE).is_empty(), "a check downloads nothing");
        first.get_by_label("Download 0123456").click();
        first.run();
        let said = text(&first);
        assert!(
            said.contains("The RetroStack skills: 1 from plugin commit 0123456."),
            "{said}"
        );
        assert!(
            said.contains(&format!("Kept in {}.", file.display())),
            "{said}"
        );
        assert!(first.query_by_label("Download 0123456").is_none());
        let kept = std::fs::read_to_string(&file).unwrap();
        assert!(kept.contains(SHA) && kept.contains("Writing Z80 assembly."));
        first.state().session.shutdown();

        let again = Arc::new(Net::default());
        let mut second = harness(app_keeping(&keys, &again, Default::default(), Some(file)));
        second.run();
        let said = text(&second);
        assert!(
            said.contains("The RetroStack skills: 1 from plugin commit 0123456."),
            "{said}"
        );
        assert!(again.carried(GITHUB).is_empty() && again.carried("https://raw").is_empty());
        second.state().session.shutdown();
    }

    /// With no settings file the skills last the session; and a copy that cannot be written is
    /// still used, and the settings say why it was not kept.
    #[test]
    fn skills_with_nowhere_to_go_last_the_session() {
        let scratch = Scratch::new("nowhere");
        let dir = &scratch.0;
        // A file where the folder should be.
        std::fs::write(dir.join("blocked"), b"a file").unwrap();
        for (file, said) in [
            (None, "They last this session"),
            (
                Some(dir.join("blocked").join(SKILLS_FILE)),
                "They could not be kept: ",
            ),
        ] {
            let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
            github(&net);
            let mut harness = harness(app_keeping(&keys, &net, Default::default(), file));
            harness.run();
            harness.get_by_label("Download").click();
            harness.run();
            let text = text(&harness);
            assert!(text.contains("1 from plugin commit 0123456."), "{text}");
            assert!(text.contains(said), "{said:?} is not in:\n{text}");
            harness.state().session.shutdown();
        }
        assert_eq!(
            std::fs::read_dir(dir).unwrap().count(),
            1,
            "nothing was written"
        );
    }

    /// The chat opens with room for its transcript or its settings: at 760 by 620 points it had
    /// 159 between the tab row and the prompt, what a 190-point panel left, which is about four
    /// lines of conversation. Its own panel opens at most of the window.
    #[test]
    fn the_chat_opens_with_room_above_its_prompt() {
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let app = app(&keys, &net, Default::default());
        let view = (**app.session.view()).clone();
        let mut harness = Harness::builder()
            .with_size(egui::vec2(760.0, 620.0))
            .build_ui_state(
                move |ui, app: &mut App| {
                    app.chat_pump(ui.ctx());
                    let _ = app.editor_layout(ui, &view);
                },
                app,
            );
        harness.run();
        let tab = harness.get_by_label("Chat").rect();
        let send = harness.get_by_label("Send").rect();
        let room = send.top() - tab.bottom();
        assert!(
            room >= 240.0,
            "only {room} points between the tabs and the prompt"
        );
        // With no key the settings are open, and their Save sits above the prompt. The
        // assembler's own Save is on its bar at the top.
        let save = harness
            .query_all_by_label("Save")
            .map(|n| n.rect())
            .max_by(|a, b| a.top().total_cmp(&b.top()))
            .expect("the settings' Save");
        assert!(
            save.bottom() <= send.top(),
            "Save at {save:?}, the prompt at {send:?}"
        );
    }

    /// Save checks a key before it keeps it. A refused one is kept nowhere and the settings say
    /// why; one that works is kept, the settings close, and a model is chosen from the list. The
    /// settings file is given the provider and the model, and never the key.
    #[test]
    fn a_key_is_kept_only_once_its_check_passes() {
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let refused = r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#;
        net.answer(MODELS, 401, refused);
        let mut harness = harness(app(&keys, &net, Default::default()));
        harness.run();
        harness.get_by_role(Role::PasswordInput).focus();
        harness.run();
        harness
            .get_by_role(Role::PasswordInput)
            .type_text("sk-ant-wrong");
        harness.get_by_label("Save").click();
        harness.run();
        assert!(
            keys.asked.lock().unwrap().is_empty(),
            "a refused key is kept nowhere"
        );
        let said = text(&harness);
        assert!(
            said.contains("The key was refused: invalid x-api-key"),
            "{said}"
        );
        let checked = &net.carried(MODELS)[0];
        assert_eq!(
            (checked.header, checked.key.as_deref()),
            (Some("x-api-key"), Some("sk-ant-wrong")),
            "the key being checked went in Anthropic's header"
        );

        let list = r#"{"data":[{"id":"claude-opus-5-5","display_name":"Claude Opus 5.5","created_at":"2026-01-01T00:00:00Z"}]}"#;
        net.answer(MODELS, 200, list);
        net.answer(MODELS, 200, list);
        let form = harness.state_mut().chat.form.as_mut().expect("still open");
        form.key = "sk-ant-right".into();
        harness.get_by_label("Save").click();
        harness.run();
        assert_eq!(*keys.asked.lock().unwrap(), ["sk-ant-right"]);
        assert!(
            harness.query_by_label("Save").is_none(),
            "the settings closed"
        );
        let saved = harness
            .state()
            .snapshot()
            .into_settings(&Default::default());
        assert_eq!(
            saved.chat,
            trs80_host::settings::Chat {
                provider: Some("anthropic".into()),
                model: Some("claude-opus-5-5".into()),
                ollama_address: None,
            }
        );
        harness.state().session.shutdown();
    }

    /// A question whose answer edits the source: the edit lands in the editor, with the key kept
    /// for the provider in its header and nowhere else, and Undo AI edit puts the source back.
    #[test]
    fn the_models_edit_lands_in_the_source_and_undo_puts_it_back() {
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let saved = ready(&keys);
        let replace = r#"{"op":"replace","old":"LD\tA,5","new":"LD\tA,6"}"#;
        net.answer(MESSAGES, 200, &tool_use("trs80_editor", replace));
        net.answer(MESSAGES, 200, &says("Done: A is now 6."));
        let mut app = app(&keys, &net, saved);
        let before = "\tLD\tA,5\n\tRET\n";
        app.editor.text = before.into();
        let mut harness = harness(app);
        harness.run();
        type_prompt(&mut harness, "make it six");
        harness.key_press(egui::Key::Enter);
        harness.run();

        let app = harness.state();
        assert_eq!(app.editor.text, "\tLD\tA,6\n\tRET\n");
        assert!(app.editor.dirty, "an edit of the model's is an edit");
        assert!(app.chat.prompt.is_empty(), "the prompt was sent");
        let said = text(&harness);
        assert!(said.contains("> trs80_editor"), "{said}");
        assert!(said.contains("Done: A is now 6."), "{said}");
        let sent = net.carried(MESSAGES);
        assert_eq!(sent.len(), 2);
        for request in &sent {
            assert_eq!(request.header, Some("x-api-key"));
            assert_eq!(request.key.as_deref(), Some("sk-ant-kept"));
            assert!(!request.body.contains("sk-ant-kept"), "never in the body");
        }

        harness.get_by_label("Undo AI edit").click();
        harness.run();
        assert_eq!(harness.state().editor.text, before);
        assert!(harness.query_by_label("Undo AI edit").is_none());
        harness.state().session.shutdown();
    }

    /// Opening another document drops the undo of the model's edits, which were to the last one.
    ///
    /// Undo AI edit kept the source from before the edits, and put it back into whatever was in
    /// the editor by then: A's old text into B, which the next Save wrote over B.
    #[test]
    fn opening_another_document_drops_the_undo() {
        let dir = Scratch::new("undo-other");
        let other = dir.0.join("other.asm");
        std::fs::write(&other, "\tNOP\n").unwrap();
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let saved = ready(&keys);
        let replace = r#"{"op":"replace","old":"LD\tA,5","new":"LD\tA,6"}"#;
        net.answer(MESSAGES, 200, &tool_use("trs80_editor", replace));
        net.answer(MESSAGES, 200, &says("Done."));
        let mut app = app(&keys, &net, saved);
        app.editor.text = "\tLD\tA,5\n\tRET\n".into();
        let mut harness = harness(app);
        harness.run();
        type_prompt(&mut harness, "make it six");
        harness.key_press(egui::Key::Enter);
        harness.run();
        let can_undo = |app: &App| app.chat.chat.as_ref().is_some_and(Chat::can_undo);
        assert!(can_undo(harness.state()), "the model edited the source");

        // Saved first, so the open goes ahead without asking.
        harness.state_mut().editor.dirty = false;
        harness.state_mut().editor.path = Some(dir.0.join("first.asm"));
        harness.state_mut().editor_preload(&other).unwrap();
        harness.run();
        assert_eq!(harness.state().editor.text, "\tNOP\n");
        assert!(
            !can_undo(harness.state()),
            "the undo would write the last file's text here"
        );
        assert!(harness.query_by_label("Undo AI edit").is_none());
        harness.state().session.shutdown();
    }

    /// Clear asks first, and says the undo goes with the conversation. One click emptied the
    /// transcript and dropped the only way back to the source as it was before the model's edits.
    #[test]
    fn clear_asks_first_and_says_the_undo_goes_too() {
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let saved = ready(&keys);
        let replace = r#"{"op":"replace","old":"LD\tA,5","new":"LD\tA,6"}"#;
        net.answer(MESSAGES, 200, &tool_use("trs80_editor", replace));
        net.answer(MESSAGES, 200, &says("Done: A is now 6."));
        let mut app = app(&keys, &net, saved);
        app.editor.text = "\tLD\tA,5\n\tRET\n".into();
        let mut harness = harness(app);
        harness.run();
        type_prompt(&mut harness, "make it six");
        harness.key_press(egui::Key::Enter);
        harness.run();

        harness.get_by_label("Clear").click();
        harness.run();
        let said = text(&harness);
        assert!(
            said.contains("Done: A is now 6."),
            "one click cleared it: {said}"
        );
        assert!(said.contains("Undo AI edit goes with it"), "{said}");
        harness.get_by_label("Cancel").click();
        harness.run();
        assert!(text(&harness).contains("Done: A is now 6."));
        assert!(harness.query_by_label("Undo AI edit").is_some());

        harness.get_by_label("Clear").click();
        harness.run();
        harness.get_by_label("Clear conversation").click();
        harness.run();
        assert!(!text(&harness).contains("Done: A is now 6."));
        assert!(harness.query_by_label("Undo AI edit").is_none());
        harness.state().session.shutdown();
    }

    /// Forget key asks first: one click took the key out of the keychain.
    #[test]
    fn forget_key_asks_first() {
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let saved = ready(&keys);
        let mut app = app(&keys, &net, saved);
        app.editor.pane = Pane::Registers;
        let mut harness = editor(app);
        harness.run();
        harness.get_by_label("Chat").click();
        harness.run();
        harness.get_by_label("Chat settings").click();
        harness.run();
        harness.get_by_label("Forget key").click();
        harness.run();
        let has = |keys: &FakeKeys| keys.kept.lock().unwrap().contains_key(&Provider::Anthropic);
        assert!(has(&keys), "one click forgot the key");
        assert!(text(&harness).contains("out of"), "{}", text(&harness));
        harness.get_by_label("Cancel").click();
        harness.run();
        assert!(has(&keys));
        harness.get_by_label("Forget key").click();
        harness.run();
        harness.get_by_label("Forget the key").click();
        harness.run();
        assert!(!has(&keys), "the confirmed forget kept the key");
        harness.state().session.shutdown();
    }

    /// The editor's source, which holds `text`. The prompt beside it is another multiline field.
    fn source<'h>(harness: &'h Harness<'_, App>, text: &'h str) -> egui_kittest::Node<'h> {
        let mut found = harness.get_all_by_value(text);
        found
            .find(|n| n.accesskit_node().role() == Role::MultilineTextInput)
            .expect("the source")
    }

    /// Typing in the source after the model's edit makes the edit yours: there is nothing left to
    /// undo that would not throw away what was typed.
    #[test]
    fn typing_in_the_source_ends_the_undo() {
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let saved = ready(&keys);
        let replace = r#"{"op":"replace","old":"A,5","new":"A,6"}"#;
        net.answer(MESSAGES, 200, &tool_use("trs80_editor", replace));
        net.answer(MESSAGES, 200, &says("Done."));
        let mut app = app(&keys, &net, saved);
        app.editor.text = "\tLD\tA,5\n".into();
        let mut harness = editor(app);
        harness.run();
        let chat = harness.state_mut().chat.chat.as_mut().expect("begun");
        assert!(chat.ask("make it six"));
        harness.run();
        assert!(harness.query_by_label("Undo AI edit").is_some());

        source(&harness, "\tLD\tA,6\n").focus();
        harness.run();
        source(&harness, "\tLD\tA,6\n").type_text(";");
        harness.run();
        assert!(harness.query_by_label("Undo AI edit").is_none());
        let chat = harness.state().chat.chat.as_ref().expect("begun");
        assert!(!chat.can_undo());
        harness.state().session.shutdown();
    }

    /// Enter sends, and Shift+Enter starts a new line in the same question.
    #[test]
    fn enter_sends_and_shift_enter_starts_a_new_line() {
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let saved = ready(&keys);
        net.answer(MESSAGES, 200, &says("Two lines."));
        let mut harness = harness(app(&keys, &net, saved));
        harness.run();
        type_prompt(&mut harness, "first");
        harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Enter);
        harness.run();
        harness
            .get_by_role(Role::MultilineTextInput)
            .type_text("second");
        harness.run();
        assert_eq!(harness.state().chat.prompt, "first\nsecond");
        assert!(net.carried(MESSAGES).is_empty(), "nothing sent yet");

        harness.key_press(egui::Key::Enter);
        harness.run();
        assert!(harness.state().chat.prompt.is_empty());
        let chat = harness.state().chat.chat.as_ref().expect("begun");
        assert_eq!(chat.rows()[0], Row::You("first\nsecond".into()));
        assert_eq!(net.carried(MESSAGES).len(), 1);
        harness.state().session.shutdown();
    }

    /// The chat's Save keeps the provider and model in the settings file then, as the phones do.
    ///
    /// They went into the file only with the window's other settings, which are written on the
    /// way out only when asked: the key went to the keychain at once, so the next start had the
    /// key, the default provider and no model.
    #[test]
    fn save_keeps_the_provider_and_model_in_the_settings_file() {
        let dir = Scratch::new("chat-save");
        let file = dir.0.join("trs80.toml");
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let saved = ready(&keys);
        let mut app = app(&keys, &net, saved);
        app.save_to = Some(file.clone());
        assert!(
            !app.save_on_exit,
            "the window's own settings are not saved on the way out"
        );
        let mut harness = harness(app);
        harness.run();
        harness.state_mut().chat.open_settings();
        harness.state_mut().chat.form.as_mut().unwrap().model = "claude-next".into();
        harness.run();
        harness.get_by_label("Save").click();
        until(&mut harness, |app| app.chat.form.is_none());
        harness.run();
        let kept = trs80_host::Settings::read(&file).expect("the file was written");
        assert_eq!(kept.chat.provider.as_deref(), Some("anthropic"));
        assert_eq!(kept.chat.model.as_deref(), Some("claude-next"));
        harness.state().session.shutdown();
    }

    /// A keychain that will not keep a key, answering after the settings have closed, is said in
    /// the hint and in the settings when they open again. It was said only to an open form.
    #[test]
    fn a_keychain_failure_with_the_settings_closed_is_kept_for_the_hint() {
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let mut app = app(&keys, &net, ready(&keys));
        assert!(app.chat.form.is_none());
        let provider = app.chat.setup.provider;
        app.chat
            .hear(News::Saved(provider, Err("keychain locked".into())));
        let hint = app.chat.hint();
        assert!(hint.contains("keychain locked"), "{hint}");
        app.chat.open_settings();
        let said = app.chat.form.as_ref().and_then(|f| f.said.clone());
        assert_eq!(said, Some(("keychain locked".to_string(), true)));
        app.chat.hear(News::Saved(provider, Ok(())));
        assert!(!app.chat.hint().contains("keychain locked"));
        app.session.shutdown();
    }

    /// A key the keychain will not give up is said as that, not as "No answer came", which sent
    /// people looking at their network; and nothing is sent.
    #[test]
    fn a_key_the_keychain_refuses_is_said_and_nothing_goes() {
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let saved = ready(&keys);
        *keys.refusal.lock().unwrap() = Some("denied".into());
        let mut harness = harness(app(&keys, &net, saved));
        harness.run();
        // The lookup at the start failed with the settings closed: the hint says so.
        until(&mut harness, |app| app.chat.hint().contains("denied"));
        assert_eq!(
            harness.state().chat.hint(),
            "The key could not be read: denied."
        );
        type_prompt(&mut harness, "hello");
        harness.key_press(egui::Key::Enter);
        harness.run();
        until(&mut harness, |app| {
            app.chat.chat.as_ref().is_some_and(|chat| !chat.busy())
        });
        let chat = harness.state().chat.chat.as_ref().expect("begun");
        let Some(Row::Error(why)) = chat.rows().last() else {
            panic!("{:?}", chat.rows())
        };
        assert_eq!(why, "Claude (Anthropic): The key could not be read: denied");
        assert!(net.carried(MESSAGES).is_empty());
        harness.state().session.shutdown();
    }

    /// Stop, while the question is out and the model still thinking, ends the answer. What it
    /// says when it does come back is dropped.
    #[test]
    fn stop_ends_an_answer_and_a_late_reply_is_dropped() {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let keys = Arc::new(FakeKeys::default());
        let net = Arc::new(Net {
            gate: Some(gate.clone()),
            ..Net::default()
        });
        let saved = ready(&keys);
        net.answer(MESSAGES, 200, &says("Too late."));
        let mut harness = harness(app(&keys, &net, saved));
        until(&mut harness, |app| app.chat.chat.is_some());
        type_prompt(&mut harness, "what is on the screen?");
        harness.key_press(egui::Key::Enter);
        // Out, rather than only asked: it is carried on a thread of its own.
        until(&mut harness, |_| !net.carried(MESSAGES).is_empty());
        assert!(harness.state().chat.chat.as_ref().is_some_and(Chat::busy));
        harness.get_by_label("Stop").click();
        harness.run_steps(2);
        assert!(!harness.state().chat.chat.as_ref().is_some_and(Chat::busy));
        assert!(
            harness.query_by_label("Send").is_some(),
            "Stop is Send again"
        );

        let (open, turn) = &*gate;
        *open.lock().unwrap() = true;
        turn.notify_all();
        until(&mut harness, |_| net.answers.lock().unwrap().is_empty());
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(5));
            harness.step();
        }
        let said = text(&harness);
        assert!(said.contains("stopped"), "{said}");
        assert!(!said.contains("Too late."), "{said}");
        harness.state().session.shutdown();
    }

    /// The gear is beside the fold only on the Chat tab. It opens the settings and closes them, and
    /// never takes the keyboard from the machine.
    #[test]
    fn the_gear_opens_the_settings_without_taking_the_keyboard() {
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let saved = ready(&keys);
        let mut app = app(&keys, &net, saved);
        app.editor.pane = Pane::Registers;
        let mut harness = editor(app);
        harness.run();
        assert!(harness.query_by_label("Chat settings").is_none());
        harness.get_by_label("Chat").click();
        harness.run();
        // The editor has a Save of its own; Forget key is only ever the settings'.
        assert!(
            harness.query_by_label("Forget key").is_none(),
            "with a key and a model, the settings wait for the gear"
        );
        harness.get_by_label("Chat settings").click();
        harness.run();
        assert!(harness.query_by_label("Forget key").is_some());
        assert!(!harness.ctx.wants_keyboard_input());
        harness.get_by_label("Chat settings").click();
        harness.run();
        assert!(harness.query_by_label("Forget key").is_none());
        assert!(!harness.ctx.wants_keyboard_input());
        harness.state().session.shutdown();
    }

    /// What the proportional font lacks becomes ASCII that says the same; what it has stays.
    #[test]
    fn what_the_fonts_cannot_draw_is_swapped_for_ascii() {
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |_| {});
        let plain = egui::FontId::proportional(14.0);
        assert_eq!(
            drawable(&ctx, &plain, "A \u{2192} B, caf\u{e9}"),
            "A -> B, caf\u{e9}"
        );
        assert_eq!(drawable(&ctx, &plain, "\u{6F22}"), "?");
    }
}
