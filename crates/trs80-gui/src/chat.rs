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
use trs80_chat::form::{Form, Saving, Settings, Want};
use trs80_chat::providers::{Provider, OLLAMA_ADDRESS};
use trs80_chat::wire::{Method, Request};
use trs80_chat::{Chat, Job, Key, KeyTrouble, Listing, Row, Setup};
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
        max_bytes: request.max_bytes,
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

/// The tab's state, which outlives the editor being closed.
/// What the Chat tab is asking before it does it: both throw something away for good.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ask {
    /// Empty the conversation, and the undo of the model's edits with it.
    Clear,
    /// Take the key out of the keychain.
    Forget,
    /// Close the settings, and with them a key typed and not saved.
    Close,
}

pub(crate) struct ChatTab {
    /// The conversation, begun the first time the tab is shown.
    pub(crate) chat: Option<Chat>,
    /// The provider, model and address in use, the form while it is open, and what is known
    /// about the keys: the flow the phones share, in `trs80-chat`. This tab carries out what it
    /// asks for: the keychain, the threads, and the confirmed addresses' file.
    pub(crate) settings: Settings,
    /// What is being typed to the model.
    pub(crate) prompt: String,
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
    /// Where the Ollama addresses off this machine that the person has pressed Save on are kept
    /// between runs: [`ADDRESSES_FILE`] in this user's own folder. See [`Settings::needs_confirming`].
    addresses_file: Option<PathBuf>,
    /// Clear or Forget key pressed, waiting for a yes: asked inline, as the disk panel asks.
    asking: Option<Ask>,
    /// Whether the key field shows what is typed into it, to check a paste.
    reveal: bool,
    /// When the question being answered was asked, for the seconds beside "working".
    asked_at: Option<std::time::Instant>,
    /// Who each question went to, in order: the caption over its answer. Taken as it is asked,
    /// so changing the model later does not relabel what an earlier one said.
    askers: Vec<String>,
    /// Where the model's saves go, for the settings to say: see [`App::chat_parent`].
    pub(crate) folder: Option<PathBuf>,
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
        let setup = Setup {
            provider: provider.unwrap_or(Provider::Anthropic),
            model: saved.model.clone().unwrap_or_default(),
            address: saved
                .ollama_address
                .clone()
                .unwrap_or_else(|| OLLAMA_ADDRESS.to_string()),
        };
        ChatTab {
            chat: None,
            settings: Settings::new(setup, Vec::new()),
            prompt: String::new(),
            transport,
            keys,
            inline,
            sent,
            news,
            repaint: None,
            shown: None,
            skills_file,
            addresses_file: None,
            asking: None,
            folder: None,
            reveal: false,
            asked_at: None,
            askers: Vec::new(),
        }
    }

    /// Keep the confirmed Ollama addresses in `file`, and take the ones already there.
    pub(crate) fn with_addresses(mut self, file: Option<PathBuf>) -> ChatTab {
        if let Some(text) = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()) {
            let confirmed = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(String::from)
                .collect();
            self.settings = Settings::new(self.settings.setup().clone(), confirmed);
        }
        self.addresses_file = file;
        self
    }

    /// Whether the next question would go to an Ollama the person has not confirmed: see
    /// [`Settings::needs_confirming`].
    pub(crate) fn needs_confirming(&self) -> bool {
        self.settings.needs_confirming()
    }

    /// Remember that the person pressed Save on `address`, for this run and, with a settings
    /// file, the next. Save does this itself; the tests confirm one directly.
    #[cfg(test)]
    pub(crate) fn confirm(&mut self, address: &str) {
        self.settings.confirm(address);
        self.serve();
    }

    /// Keep `confirmed` in the addresses file. Not kept only means the next start asks again,
    /// which is the safe way round.
    fn keep_confirmed(&self, confirmed: &[String]) {
        let Some(file) = &self.addresses_file else {
            return;
        };
        let text: String = confirmed.iter().map(|a| format!("{a}\n")).collect();
        let kept = match file.parent() {
            Some(folder) => std::fs::create_dir_all(folder),
            None => Ok(()),
        }
        .and_then(|()| trs80_host::files::replace(file, text.as_bytes()));
        if let Err(e) = kept {
            trs80_host::diag::warn(format!("could not keep {}: {e}", file.display()));
        }
    }

    /// Open the settings on the address the next question would go to, saying why.
    fn confirm_first(&mut self) {
        if let Some(chat) = &mut self.chat {
            self.settings.confirm_first(chat);
        }
        self.serve();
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
        let s = self.settings.setup();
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
        let mut chat = Chat::new(self.settings.setup().clone(), tools);
        chat.skills_keep_at(self.skills_file.as_ref().map(|p| p.display().to_string()));
        // Refused, the settings say why. Only a copy that is not there is no copy: one that
        // could not be read was taken for none.
        if let Some(path) = &self.skills_file {
            match std::fs::read_to_string(path) {
                Ok(text) => {
                    let _ = chat.load_skills(&text);
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => chat.skills_unreadable(format!("{}: {e}", path.display())),
            }
        }
        self.settings.begin(&mut chat);
        self.chat = Some(chat);
        self.serve();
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
        if let Some(chat) = &mut self.chat {
            self.settings.toggle(chat);
        }
        self.serve();
    }

    /// Open the settings, as the gear does when they are closed.
    #[cfg(test)]
    fn open_settings(&mut self) {
        if let Some(chat) = &mut self.chat {
            self.settings.open(chat);
        }
        self.serve();
    }

    /// Carry out what the settings are waiting on: the keychain, off the window's thread, and the
    /// confirmed addresses' file.
    fn serve(&mut self) {
        while let Some(want) = self.settings.next_want() {
            let keys = self.keys.clone();
            match want {
                Want::LookUp(p) => {
                    self.background(move || News::Kept(p, keys.get(p).map(|k| k.is_some())))
                }
                Want::Keep(p, key) => self.background(move || News::Saved(p, keys.set(p, &key))),
                Want::Forget(p) => self.background(move || News::Forgot(p, keys.forget(p))),
                Want::Confirmed(confirmed) => self.keep_confirmed(&confirmed),
            }
        }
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
            News::Kept(provider, kept) => {
                if let Some(chat) = &mut self.chat {
                    self.settings.key_looked_up(provider, kept, chat);
                }
            }
            News::Saved(provider, done) => {
                if let Some(chat) = &mut self.chat {
                    self.settings.key_kept(provider, done, chat);
                }
            }
            News::Forgot(provider, done) => self.settings.key_forgotten(provider, done),
        }
        self.serve();
    }

    /// Whether Save has put new settings in use since this was last asked.
    pub(crate) fn take_applied(&mut self) -> bool {
        self.settings.take_applied()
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
        if let Some(chat) = &mut self.chat {
            self.settings.pump(chat);
        }
        self.serve();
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
            chat.skills_not_kept(format!("{}: {e}", path.display()));
        }
    }

    /// Carry one request, with the key it names: the one kept for its provider, read on the
    /// request's own thread, or the one typed in the settings, which is being checked.
    fn carry(&mut self, ticket: u64, request: Request, key: Key) {
        let typed = match key {
            Key::Typed(p) => self.settings.typed_key(p),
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

    /// Who a question asked now goes to, for the caption over its answer: the provider and the
    /// model, and an Ollama off this machine by its host, as the hint names it.
    fn asked(&self) -> String {
        let s = self.settings.setup();
        let who = if s.provider == Provider::Ollama
            && !trs80_chat::providers::ollama_is_local(&s.address)
        {
            format!(
                "Ollama at {}",
                trs80_chat::providers::ollama_host(&s.address)
            )
        } else {
            s.provider.name().to_string()
        };
        format!("{who} · {}", s.model)
    }

    /// What the prompt says before anything is typed: who will be asked, or what is missing.
    ///
    /// With the settings open, what to do in them: the shared hint sends a person to the gear,
    /// and the settings are already on screen.
    pub(crate) fn hint(&self) -> String {
        if let Some(form) = self.settings.form() {
            let keyless = form.provider.keyed() && self.settings.kept(form.provider) == Some(false);
            if keyless && form.key.trim().is_empty() {
                return "Paste a key above and press Save.".to_string();
            }
            if form.model.trim().is_empty() {
                return "Choose a model above and press Save.".to_string();
            }
            if keyless {
                return "Press Save above to check the key and keep it.".to_string();
            }
        }
        self.settings.hint()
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
        let parent = self.chat_parent();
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

    /// The folder the chat's `chat` folder goes in: the media folder new files go to, or with
    /// none this user's own folder. One rule, for the chat's file tool and for the settings
    /// that say where its saves went.
    pub(crate) fn chat_parent(&self) -> Option<PathBuf> {
        self.library()
            .destination()
            .map(Path::to_path_buf)
            .or_else(trs80_host::files::user_dir)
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
                if self.chat.settings.form().is_some() {
                    self.chat.folder = self.chat_parent().map(|p| p.join("chat"));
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
        let asked = self.chat.asked();
        let confirm = self.chat.needs_confirming();
        let tab = &mut self.chat;
        let Some(chat) = tab.chat.as_mut() else {
            return;
        };
        let (busy, undoable, empty) = (chat.busy(), chat.can_undo(), chat.rows().is_empty());
        let (mut send, mut stop, mut undo, mut clear) = (false, false, false, false);
        let mut copy = false;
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
            // For a bug report: nothing could copy the conversation, and Clear threw its error
            // rows away.
            copy = button(
                ui,
                "Copy",
                !empty,
                "copy the conversation as text, each line saying what it is",
            );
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
            tab.asked_at = Some(std::time::Instant::now());
            tab.askers.push(asked);
            tab.prompt.clear();
        }
        if stop {
            chat.stop();
        }
        if clear {
            tab.asking = Some(Ask::Clear);
        }
        if copy {
            ui.ctx().copy_text(as_text(chat.rows()));
        }
        if cleared {
            chat.clear();
            tab.askers.clear();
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
            settings,
            chat: Some(chat),
            asking,
            reveal,
            ..
        } = self
        else {
            return;
        };
        let Some(provider) = settings.form().map(|f| f.provider) else {
            return;
        };
        let kept = settings.kept(provider);
        let Some(form) = settings.form_mut() else {
            return;
        };
        let mut picked = form.provider;
        let idle = form.saving() == Saving::Idle;
        let (mut save, mut forget, mut close, mut again) = (false, false, false, false);
        // Enter in a field does what Save does: Save never takes the keyboard.
        let mut entered = false;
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
                        let combo = egui::ComboBox::from_id_salt("chat-provider")
                            .selected_text(form.provider.name())
                            .show_ui(ui, |ui| {
                                for p in Provider::ALL {
                                    ui.selectable_value(&mut picked, p, p.name());
                                }
                            });
                        crate::named(&combo.response, "Provider", form.provider.name());
                        ui.end_row();
                        if form.provider.keyed() {
                            let label = ui.label("Key");
                            ui.horizontal(|ui| {
                                // Held while Save is checking, so what is kept is what was
                                // checked, and the field does not seem to say otherwise.
                                let field = ui
                                    .add_enabled(
                                        idle,
                                        egui::TextEdit::singleline(&mut form.key)
                                            .password(!*reveal)
                                            .hint_text(form.provider.key_hint())
                                            .desired_width(240.0),
                                    )
                                    .labelled_by(label.id);
                                entered |= submitted(ui, &field);
                                // To check a paste: the field was always masked.
                                let (word, tip) = match *reveal {
                                    true => ("Hide the key", "mask the key again"),
                                    false => ("Show the key", "show what was typed, to check it"),
                                };
                                if button(ui, word, true, tip) {
                                    *reveal = !*reveal;
                                }
                                ui.small(kept_note(kept, store));
                            });
                        } else {
                            let label = ui.label("Address");
                            let field = ui
                                .add_enabled(
                                    idle,
                                    egui::TextEdit::singleline(&mut form.address)
                                        .hint_text(OLLAMA_ADDRESS)
                                        .desired_width(240.0),
                                )
                                .labelled_by(label.id);
                            entered |= submitted(ui, &field);
                        }
                        ui.end_row();
                        ui.label("Model");
                        ui.horizontal(|ui| {
                            let (list_again, typed) =
                                model_picker(ui, form, chat.listing(), chat.listing_note());
                            again = list_again;
                            entered |= typed;
                        });
                        ui.end_row();
                    });
                ui.add_space(4.0);
                ui.label(form.provider.sends());
                // Where the model's saves go. Nothing said, so "the model saved game.bas" left
                // nobody knowing where to look.
                if let Some(folder) = &self.folder {
                    ui.small(format!("Files the model saves go to {}", folder.display()));
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    save = button(ui, "Save", idle, save_tip(form.provider.keyed()));
                    if form.provider.keyed()
                        && kept == Some(true)
                        && button(
                            ui,
                            "Forget key",
                            idle,
                            // By its name: "the keychain" was wrong wherever the store is not one.
                            &format!("take the key out of {}", store.unwrap_or("this window")),
                        )
                    {
                        *asking = Some(Ask::Forget);
                    }
                    close = button(ui, "Close", true, "close the settings, keeping nothing");
                    // A typed key is asked about first, as Clear and Forget key are: Close
                    // dropped it without a word.
                    if close && !form.key.trim().is_empty() {
                        close = false;
                        *asking = Some(Ask::Close);
                    }
                    match form.saving() {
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
                if *asking == Some(Ask::Close) && form.key.trim().is_empty() {
                    *asking = None;
                }
                if *asking == Some(Ask::Close) {
                    ui.horizontal(|ui| {
                        ui.colored_label(
                            crate::theme::warn(ui.visuals()),
                            "Close without keeping the key you typed?",
                        );
                        if button(
                            ui,
                            "Close and drop the key",
                            true,
                            "it has to be typed again to use",
                        ) {
                            close = true;
                            *asking = None;
                        }
                        if button(ui, "Keep editing", true, "go back to the settings") {
                            *asking = None;
                        }
                    });
                }
                if let Some((text, failed)) = form.said() {
                    ui.colored_label(crate::theme::said(ui.visuals(), failed), text);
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
        if picked != provider {
            settings.pick(picked, chat);
        }
        if again {
            settings.list_again(chat);
        }
        if entered && idle {
            save = true;
        }
        if save {
            settings.save(chat);
        }
        if forget {
            settings.forget();
        }
        if close {
            settings.close();
        }
        self.serve();
    }
}

/// Where the key is, beside its field.
fn kept_note(kept: Option<bool>, store: Option<&str>) -> String {
    match (kept, store) {
        (Some(true), Some(store)) => format!("a key is kept in {store}"),
        (Some(true), None) => "a key is kept until the window closes".to_string(),
        (Some(false), Some(store)) => format!("none kept; Save keeps it in {store}"),
        // Where the keyring is secret-tool, say how to get it: the key was typed again every
        // run with no word of what would keep it.
        (Some(false), None) if cfg!(not(any(target_os = "macos", windows))) => {
            "none kept; with no keyring here, it lasts until the window closes; install \
             secret-tool (libsecret-tools) to keep it in the system keyring"
                .to_string()
        }
        (Some(false), None) => {
            "none kept; with no keyring here, it lasts until the window closes".to_string()
        }
        (None, _) => String::new(),
    }
}

/// The model: chosen from the provider's list once it is in, typed otherwise, with the `note`
/// saying why the list is short when it is. Answers whether the list is asked for again.
///
/// Returns whether the list is asked for again, and whether Enter was pressed in a typed model.
fn model_picker(
    ui: &mut egui::Ui,
    form: &mut Form,
    listing: &Listing,
    note: Option<&str>,
) -> (bool, bool) {
    if let Listing::Listed(p, models) = listing {
        if *p == form.provider && !models.is_empty() {
            // By its name, as the list shows it: the id was shown once one was chosen.
            let shown = if form.model.is_empty() {
                "choose one".to_string()
            } else {
                models
                    .iter()
                    .find(|m| m.id == form.model)
                    .map_or_else(|| form.model.clone(), |m| m.name.clone())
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
            return (false, false);
        }
    }
    let typed = ui.add(
        egui::TextEdit::singleline(&mut form.model)
            .hint_text("a model's id")
            .desired_width(240.0),
    );
    typed.widget_info(|| egui::WidgetInfo::text_edit(typed.enabled(), "", &form.model, "Model"));
    let entered = submitted(ui, &typed);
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
            return (
                button(ui, "Try again", true, "ask for the list again"),
                entered,
            );
        }
        _ => {}
    }
    (false, entered)
}

/// Whether Enter was pressed in `field`: a single-line field gives up the focus on Enter.
fn submitted(ui: &egui::Ui, field: &egui::Response) -> bool {
    field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

/// Save's tip. A key is checked and kept only for a provider that has one: Ollama's Save checks
/// the address and the model.
fn save_tip(keyed: bool) -> &'static str {
    if keyed {
        "check the key, keep it, and use these"
    } else {
        "check the address and the model, and use these"
    }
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
    let askers = tab.askers.clone();
    let asked_at = tab.asked_at;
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
            // Whose each turn is: "You" over a question, and who it went to over the first of
            // the answer's rows. Nothing said who had said what.
            let (mut asked, mut answering) = (0usize, false);
            for (at, row) in rows.iter().enumerate() {
                match row {
                    Row::You(_) => {
                        speaker(ui, "You");
                        asked += 1;
                        answering = true;
                    }
                    Row::Prose(_) | Row::Code(_) | Row::Tool(_) if answering => {
                        answering = false;
                        if let Some(who) = askers.get(asked - 1) {
                            speaker(ui, who);
                        }
                    }
                    _ => {}
                }
                draw_row(ui, at, row);
            }
            if busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak(working(asked_at.map(|t| t.elapsed())));
                });
            }
        });
}

/// The conversation as text, for a bug report: a question as `you:`, a call as `> `, a note as
/// `note:` and a failure as `error:`, the model's prose and code as they are.
pub(crate) fn as_text(rows: &[Row]) -> String {
    let mut out = String::new();
    for row in rows {
        let line = match row {
            Row::You(t) => format!("you: {t}"),
            Row::Prose(t) | Row::Code(t) => t.clone(),
            Row::Tool(t) => format!("> {t}"),
            Row::Note(t) => format!("note: {t}"),
            Row::Error(t) => format!("error: {t}"),
        };
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// What the chat says while the model works: "working", and how long once it is a second or
/// more. "working" alone could not tell a slow answer from one that had stopped coming.
pub(crate) fn working(elapsed: Option<std::time::Duration>) -> String {
    match elapsed.map(|d| d.as_secs()) {
        Some(secs) if secs >= 1 => format!("working, {secs} s"),
        _ => "working".to_string(),
    }
}

/// The caption over a turn, saying whose it is.
fn speaker(ui: &mut egui::Ui, who: &str) {
    ui.label(egui::RichText::new(who).small().strong());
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

    /// With no keyring, the note on Linux says how to get one: it said only that the key lasts
    /// until the window closes, and the key was typed again every run.
    #[test]
    fn no_keyring_says_how_to_get_one_where_it_can() {
        let said = kept_note(Some(false), None);
        assert!(
            said.starts_with("none kept; with no keyring here"),
            "{said}"
        );
        let linux_like = cfg!(not(any(target_os = "macos", windows)));
        assert_eq!(said.contains("secret-tool"), linux_like, "{said}");
    }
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
        until(&mut harness, |app| app.chat.settings.form().is_none());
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

    /// The settings say where the model's saves go: the `chat` folder in the media folder.
    /// Nothing did, so "the model saved game.bas" left nobody knowing where to look.
    #[test]
    fn the_settings_say_where_the_models_files_go() {
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let media = Scratch::new("chat-folder-shown");
        let mut app = app(&keys, &net, Default::default());
        app.media_dir = media.0.display().to_string();
        let mut harness = harness(app);
        harness.run();
        let said = text(&harness);
        let folder = media.0.join("chat").display().to_string();
        let words = format!("Files the model saves go to {folder}");
        assert!(said.contains(&words), "{words:?} is not in:\n{said}");
        harness.state().session.shutdown();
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
        // At the skill's size and the name git gives it, which a download holds the file to.
        let tree = r#"{"tree": [{"path": "plugin/skills/z80-assembly/SKILL.md", "type": "blob", "size": 68, "sha": "93260bd9d777561bb45dd017f659781939ae4e5b"}]}"#;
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
        let form = harness
            .state_mut()
            .chat
            .settings
            .form_mut()
            .expect("still open");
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
        harness.state_mut().chat.settings.form_mut().unwrap().model = "claude-next".into();
        harness.run();
        harness.get_by_label("Save").click();
        until(&mut harness, |app| app.chat.settings.form().is_none());
        harness.run();
        let kept = trs80_host::Settings::read(&file).expect("the file was written");
        assert_eq!(kept.chat.provider.as_deref(), Some("anthropic"));
        assert_eq!(kept.chat.model.as_deref(), Some("claude-next"));
        harness.state().session.shutdown();
    }

    /// The conversation copies as text, each row saying what it is, so a failure can go into a
    /// bug report: nothing could copy it, and Clear threw the error rows away.
    #[test]
    fn the_conversation_copies_as_text() {
        let rows = [
            Row::You("why does it hang?".into()),
            Row::Tool("trs80_screen".into()),
            Row::Prose("It waits for a key.".into()),
            Row::Code("\tCALL\t0049h".into()),
            Row::Note("earlier parts were left out".into()),
            Row::Error("No answer came: timed out".into()),
        ];
        assert_eq!(
            as_text(&rows),
            "you: why does it hang?\n> trs80_screen\nIt waits for a key.\n\tCALL\t0049h\n\
             note: earlier parts were left out\nerror: No answer came: timed out\n"
        );
    }

    /// The key field can show what was typed into it, to check a paste: it was always masked.
    #[test]
    fn the_key_can_be_shown_to_check_a_paste() {
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let mut harness = harness(app(&keys, &net, Default::default()));
        harness.run();
        assert!(harness.query_by_role(Role::PasswordInput).is_some());
        harness.get_by_label("Show the key").click();
        harness.run();
        assert!(
            harness.query_by_role(Role::PasswordInput).is_none(),
            "shown"
        );
        harness.get_by_label("Hide the key").click();
        harness.run();
        assert!(
            harness.query_by_role(Role::PasswordInput).is_some(),
            "masked again"
        );
        harness.state().session.shutdown();
    }

    /// Each turn says whose it is: "You" over a question, and the provider and model it went to
    /// over the answer. Nothing said who had said what.
    #[test]
    fn each_turn_says_whose_it_is() {
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        net.answer(MESSAGES, 200, &says("Four."));
        let mut harness = harness(app(&keys, &net, ready(&keys)));
        harness.run();
        type_prompt(&mut harness, "what is two and two");
        harness.key_press(egui::Key::Enter);
        harness.run();
        let said = text(&harness);
        let lines: Vec<&str> = said.lines().collect();
        let at = |w: &str| {
            lines
                .iter()
                .position(|l| *l == w)
                .unwrap_or_else(|| panic!("{w:?} is not a line of:\n{said}"))
        };
        let model = "Claude (Anthropic) · claude-test";
        assert!(at("You") < at("what is two and two"), "{said}");
        assert!(at("what is two and two") < at(model), "{said}");
        assert!(at(model) < at("Four."), "{said}");
        harness.state().session.shutdown();
    }

    /// Enter in the key field does what Save does. Save never takes the keyboard, so the form
    /// could only be finished with the pointer.
    #[test]
    fn enter_in_the_key_field_saves() {
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let mut harness = harness(app(&keys, &net, Default::default()));
        harness.run();
        harness.get_by_role(Role::PasswordInput).focus();
        harness.run();
        harness
            .get_by_role(Role::PasswordInput)
            .type_text("sk-ant-typed");
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert!(
            net.carried(MODELS)
                .iter()
                .any(|c| c.key.as_deref() == Some("sk-ant-typed")),
            "the typed key was checked"
        );
        harness.state().session.shutdown();
    }

    /// Close with a key typed and not saved asks first, as Clear and Forget key do. It dropped
    /// the key without a word.
    #[test]
    fn close_with_a_typed_key_asks_first() {
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let mut harness = harness(app(&keys, &net, Default::default()));
        harness.run();
        harness.state_mut().chat.settings.form_mut().unwrap().key = "sk-ant-typed".into();
        harness.run();
        harness.get_by_label("Close").click();
        harness.run();
        assert!(harness.state().chat.settings.form().is_some(), "still open");
        let said = text(&harness);
        assert!(
            said.contains("Close without keeping the key you typed?"),
            "{said}"
        );
        harness.get_by_label("Close and drop the key").click();
        harness.run();
        assert!(harness.state().chat.settings.form().is_none());
        harness.state().session.shutdown();
    }

    /// The model picker shows the chosen model by its name, as the list does. It showed the id.
    #[test]
    fn the_model_picker_shows_the_models_name() {
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let list = r#"{"data":[{"id":"claude-opus-5-5","display_name":"Claude Opus 5.5","created_at":"2026-01-01T00:00:00Z"}]}"#;
        net.answer(MODELS, 200, list);
        let mut saved = ready(&keys);
        saved.model = Some("claude-opus-5-5".into());
        let mut harness = harness(app(&keys, &net, saved));
        harness.run();
        harness.state_mut().chat.open_settings();
        for _ in 0..4 {
            harness.run();
        }
        let model = harness.get_by_role_and_label(Role::ComboBox, "Model");
        assert_eq!(model.value().as_deref(), Some("Claude Opus 5.5"));
        harness.state().session.shutdown();
    }

    /// With the settings open, the prompt's hint says what to do in them, not to open them with
    /// the gear: they are already on screen.
    #[test]
    fn the_hint_points_at_the_open_settings() {
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let mut harness = harness(app(&keys, &net, Default::default()));
        harness.run();
        assert!(harness.state().chat.settings.form().is_some());
        assert_eq!(
            harness.state().chat.hint(),
            "Paste a key above and press Save."
        );
        harness.state_mut().chat.settings.form_mut().unwrap().key = "sk-ant-typed".into();
        let hint = harness.state().chat.hint();
        assert!(!hint.contains("gear"), "{hint}");
        assert!(hint.contains("Save"), "{hint}");
        harness.state().session.shutdown();
    }

    /// Save's tip speaks of a key only for a provider that has one.
    #[test]
    fn saves_tip_speaks_of_a_key_only_where_there_is_one() {
        assert!(save_tip(true).contains("key"));
        assert!(!save_tip(false).contains("key"));
    }

    /// A keychain that will not keep a key, answering after the settings have closed, is said in
    /// the hint and in the settings when they open again. It was said only to an open form.
    #[test]
    fn a_keychain_failure_with_the_settings_closed_is_kept_for_the_hint() {
        let (keys, net) = (Arc::new(FakeKeys::default()), Arc::new(Net::default()));
        let mut app = app(&keys, &net, ready(&keys));
        // Begun, as the Chat tab begins it: a key is only ever kept after a Save, which needs the
        // conversation the settings belong to.
        let tools = app.chat_tools();
        app.chat.begin(tools);
        assert!(app.chat.settings.form().is_none());
        let provider = app.chat.settings.setup().provider;
        app.chat
            .hear(News::Saved(provider, Err("keychain locked".into())));
        let hint = app.chat.hint();
        assert!(hint.contains("keychain locked"), "{hint}");
        app.chat.open_settings();
        let said = app
            .chat
            .settings
            .form()
            .and_then(|f| f.said())
            .map(|(t, f)| (t.to_string(), f));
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
