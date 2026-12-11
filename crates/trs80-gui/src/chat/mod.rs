//! The editor's Chat tab: a conversation with a language model that can work the machine and edit
//! the source. Its settings are on Settings' Chat tab, which "Chat Settings…" beside it opens.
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

use crate::courier::Courier;
use crate::App;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use trs80_chat::form::{Form, Saving, Settings, Want};
use trs80_chat::providers::{Provider, OLLAMA_ADDRESS};
use trs80_chat::wire::Request;
use trs80_chat::{Chat, Job, Key, KeyTrouble, Listing, Row, Setup};
use trs80_host::fetch::{Downloader, Http};
use trs80_host::keychain::{self, Keychain};
mod keys;
use keys::{curl, SystemKeys};
pub(crate) use keys::{Keys, Transport};
mod form;
use form::button;
mod transcript;
use transcript::{as_text, drawable_row, transcript};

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
    /// Carries each piece of work off the frame, or in a test, within it.
    courier: Courier<News>,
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
            courier: Courier::new(inline),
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

    /// The tab that talks to the world: curl, and the system's keychain. The skills are kept in
    /// the user's own folder while there is a settings file at `settings`, and nowhere without
    /// one: see [`skills_file`].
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
            chat.load_kept_skills(path, &path.display().to_string());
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

    /// Open the form on what is in use, unless it is open: Settings' Chat tab shows it whenever
    /// it is shown, and again after a Save, which closes it.
    pub(crate) fn open_form(&mut self) {
        if self.settings.form().is_some() {
            return;
        }
        if let Some(chat) = &mut self.chat {
            self.settings.open(chat);
        }
        self.serve();
    }

    /// Close the form, keeping nothing typed in it, as Settings closes.
    pub(crate) fn close_form(&mut self) {
        self.settings.close();
        if matches!(self.asking, Some(Ask::Forget | Ask::Close)) {
            self.asking = None;
        }
    }

    /// Whether the form holds a key typed and not saved, which closing Settings would drop.
    pub(crate) fn typed_key_waiting(&self) -> bool {
        (self.settings.form()).is_some_and(|f| !f.key.trim().is_empty())
    }

    /// Ask whether to drop the typed key, as Settings is asked to close with one.
    pub(crate) fn ask_close(&mut self) {
        self.asking = Some(Ask::Close);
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
        if let Some(news) = self.courier.run(work) {
            self.hear(news);
        }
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
        self.courier.frame(ctx);
        while let Some(news) = self.courier.next() {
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
        if let Some(path) = &self.skills_file {
            chat.keep_downloaded_skills(path, &path.display().to_string());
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
    /// With the form open, what to do in it, on Settings' Chat tab.
    pub(crate) fn hint(&self) -> String {
        if let Some(form) = self.settings.form() {
            let keyless = form.provider.keyed() && self.settings.kept(form.provider) == Some(false);
            if keyless && form.key.trim().is_empty() {
                return "Paste a key in Chat Settings and press Save.".to_string();
            }
            if form.model.trim().is_empty() {
                return "Choose a model in Chat Settings and press Save.".to_string();
            }
            if keyless {
                return "Press Save in Chat Settings to check the key and keep it.".to_string();
            }
        }
        let hint = self.settings.hint();
        match self.settings.ready() {
            true => format!("{hint} Enter sends; Shift+Enter starts a new line."),
            false => hint,
        }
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
            self.editor.mark_edited();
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
            return self.say("the chat uses these settings until the window closes");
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
        self.say("chat settings saved");
    }

    /// Begin the conversation, the first time anything shows it.
    fn chat_begun(&mut self) {
        if self.chat.chat.is_none() {
            let tools = self.chat_tools();
            self.chat.begin(tools);
        }
    }

    /// Settings' Chat tab: the provider, the key, the model and the skills, open whenever the tab
    /// is shown. An unsaved form stays while Settings is open, whichever tab it shows, and goes
    /// when it closes.
    pub(crate) fn chat_settings_tab(&mut self, ui: &mut egui::Ui) {
        self.chat_begun();
        // A Save that took has closed the form and is listing the models: the form opens again
        // once the list is in, rather than asking for it a second time.
        let listing =
            (self.chat.chat.as_ref()).is_some_and(|c| matches!(c.listing(), Listing::Listing(_)));
        if self.chat.settings.form().is_none() && listing {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("listing the models");
            });
            return;
        }
        self.chat.open_form();
        self.chat.folder = self.chat_parent().map(|p| p.join("chat"));
        if self.chat.settings(ui) {
            self.chat.close_form();
            self.show_settings = false;
        }
    }

    /// The editor's Chat tab: the transcript over the prompt.
    pub(crate) fn chat_pane(&mut self, ui: &mut egui::Ui) {
        self.chat_begun();
        egui::TopBottomPanel::bottom("chat-prompt")
            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(0, 4)))
            .show_inside(ui, |ui| self.chat_prompt(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show_inside(ui, |ui| transcript(ui, &mut self.chat));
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
                self.editor.take_model_text(source);
            }
        }
        // The form opens on the address, naming it, in Settings, where it is.
        if ask_first {
            self.chat.confirm_first();
            self.open_settings_at(crate::settings::window::Tab::Chat);
        }
    }
}

#[cfg(test)]
mod tests;
