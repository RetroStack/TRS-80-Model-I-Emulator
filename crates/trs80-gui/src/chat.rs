//! The editor's Chat tab: a conversation with a language model that can work the machine and edit
//! the source.
//!
//! The conversation is `trs80-chat`'s, which decides what is sent, what came back and what happens
//! next. This draws it and carries what it asks for. Each request goes out through curl on a thread
//! of its own, as the store's do, with the key read from the system's keychain on that same thread
//! and handed to curl on its standard input. The model's edits land in the editor's buffer, and
//! Undo AI edit puts back what was there before them.
//!
//! The provider, the model and Ollama's address come from the `[chat]` table of the settings file,
//! and the key from the keychain, under [`trs80_host::keychain::SERVICE`] and the provider's id.
//!
//! Nothing is fetched and no key is read until the tab is first shown.

use crate::{App, WARN};
use std::collections::HashMap;
use std::sync::{mpsc, Arc, Mutex, OnceLock, PoisonError};
use trs80_chat::providers::{Provider, OLLAMA_ADDRESS};
use trs80_chat::wire::{Method, Request};
use trs80_chat::{Chat, Job, Key, Row, Setup};
use trs80_host::fetch::{self, Downloader, Http};
use trs80_host::keychain::Keychain;

/// How a request travels, with the key it carries if it carries one: the status and body that came
/// back, or why nothing did.
pub(crate) type Transport =
    Arc<dyn Fn(&Request, Option<&str>) -> Result<(u16, Vec<u8>), String> + Send + Sync>;

/// Where keys are kept. Reading one can be slow, or put up a prompt of the system's, so it is never
/// done on the window's thread.
pub(crate) trait Keys: Send + Sync {
    fn get(&self, provider: Provider) -> Result<Option<String>, String>;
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
}

/// The tab's state, which outlives the editor being closed.
pub(crate) struct ChatTab {
    /// The conversation, begun the first time the tab is shown.
    pub(crate) chat: Option<Chat>,
    /// The provider, model and address the conversation uses, as the settings file has them.
    setup: Setup,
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
}

impl ChatTab {
    /// The tab, as the settings file left it.
    pub(crate) fn new(
        saved: &trs80_host::settings::Chat,
        transport: Transport,
        keys: Arc<dyn Keys>,
        inline: bool,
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
            transport,
            keys,
            inline,
            sent,
            news,
            repaint: None,
            shown: None,
        }
    }

    /// The tab that talks to the world: curl, and the system's keychain.
    pub(crate) fn system(saved: &trs80_host::settings::Chat) -> ChatTab {
        let keys = Arc::new(SystemKeys::default());
        ChatTab::new(saved, Arc::new(curl), keys, false)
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

    /// Start the conversation, and fetch the skills.
    fn begin(&mut self, tools: trs80_chat::Factory) {
        let mut chat = Chat::new(self.setup.clone(), tools);
        chat.open();
        self.chat = Some(chat);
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
        changed
    }

    /// Carry one request, with the key it names: the one kept for its provider, read on the
    /// request's own thread.
    fn carry(&mut self, ticket: u64, request: Request, key: Key) {
        let (transport, keys) = (self.transport.clone(), self.keys.clone());
        self.background(move || {
            let key = match key {
                Key::None => Ok(None),
                // Only the settings ask for one, to check a key before it is kept.
                Key::Typed(p) => Err(format!("no key was typed for {}", p.name())),
                Key::Kept(p) => keys.get(p).and_then(|key| {
                    key.map(Some)
                        .ok_or_else(|| format!("no key is kept for {}", p.name()))
                }),
            };
            News::Answer(
                ticket,
                key.and_then(|key| transport(&request, key.as_deref())),
            )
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
        if s.model.is_empty() {
            return "Name a model in the [chat] table of trs80.toml.".to_string();
        }
        format!(
            "Ask {}, {}. Enter sends; Shift+Enter starts a new line.",
            s.provider.name(),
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
    pub(crate) fn chat_tools(&self) -> trs80_chat::Factory {
        let session = self.session.clone();
        let roms = self.roms.clone();
        let folder = match self.library().destination() {
            Some(dir) => dir.join("chat"),
            None => std::env::temp_dir().join("trs80-chat"),
        };
        Box::new(move || {
            std::fs::create_dir_all(&folder)
                .and_then(|()| trs80_agent::root::Root::new(&folder))
                .map_err(|e| format!("the chat's folder {}: {e}", folder.display()))
                .and_then(|root| {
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
    }

    /// The Chat tab: the transcript, over the prompt.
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
            .show_inside(ui, |ui| transcript(ui, &mut self.chat));
    }

    /// The prompt, and what can be done with it: Send, which is Stop while an answer is coming;
    /// Undo AI edit, while there is an edit to undo; and Clear.
    fn chat_prompt(&mut self, ui: &mut egui::Ui) {
        let hint = self.chat.hint();
        let tab = &mut self.chat;
        let Some(chat) = tab.chat.as_mut() else {
            return;
        };
        let (busy, undoable, empty) = (chat.busy(), chat.can_undo(), chat.rows().is_empty());
        let (mut send, mut stop, mut undo, mut clear) = (false, false, false, false);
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
        if send && chat.ask(&tab.prompt) {
            tab.prompt.clear();
        }
        if stop {
            chat.stop();
        }
        if clear {
            chat.clear();
        }
        if undo {
            if let Some(source) = chat.undo() {
                self.editor.text = source;
                self.editor.dirty = true;
                self.editor.breaks.edited();
            }
        }
    }
}

/// A button that never takes the keyboard, with its tip.
///
/// `Sense::CLICK`, as every button in the editor is: one that can hold the focus lets Tab park on
/// it, and the machine goes deaf with nothing on screen to say why.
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
            ui.colored_label(WARN, text);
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
    use egui::accesskit::Role;
    use egui_kittest::kittest::{NodeT, Queryable};
    use egui_kittest::Harness;
    use std::sync::Condvar;
    use std::time::{Duration, Instant};

    /// A keychain that is a map.
    #[derive(Default)]
    struct FakeKeys {
        kept: Mutex<HashMap<Provider, String>>,
    }

    impl Keys for FakeKeys {
        fn get(&self, provider: Provider) -> Result<Option<String>, String> {
            Ok(self.kept.lock().unwrap().get(&provider).cloned())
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
            if let (Some(gate), true) = (&net.gate, request.url == MESSAGES) {
                let (open, turn) = &**gate;
                let mut open = open.lock().unwrap();
                while !*open {
                    open = turn.wait(open).unwrap();
                }
            }
            let body = request.body.as_deref().unwrap_or_default();
            net.carried.lock().unwrap().push(Carried {
                url: request.url.clone(),
                header: request.auth.map(|a| a.header),
                key: key.map(str::to_string),
                body: String::from_utf8_lossy(body).into_owned(),
            });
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

    fn tool_use(name: &str, input: &str) -> String {
        format!(
            r#"{{"content":[{{"type":"tool_use","id":"toolu_1","name":"{name}","input":{input}}}],"stop_reason":"tool_use"}}"#
        )
    }

    fn says(text: &str) -> String {
        format!(r#"{{"content":[{{"type":"text","text":"{text}"}}],"stop_reason":"end_turn"}}"#)
    }

    /// A window on the Chat tab, over a machine, with this network and keychain.
    fn app(keys: &Arc<FakeKeys>, net: &Arc<Net>, saved: trs80_host::settings::Chat) -> App {
        use trs80_core::{MachineConfig, Roms};
        let roms = Roms::embedded();
        let session = trs80_host::Session::spawn(
            MachineConfig::base_16k(),
            roms.clone(),
            trs80_host::Speed::Paused,
        )
        .expect("a machine thread");
        let mut app = App::new(
            session,
            &roms,
            trs80_host::MediaLibrary::from_dirs(Vec::new()),
            trs80_host::Settings::default(),
            None,
        );
        let inline = net.gate.is_none();
        app.chat = ChatTab::new(&saved, transport(net), keys.clone(), inline);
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
        let mut out = String::new();
        for node in harness.root().children_recursive() {
            let node = node.accesskit_node();
            for text in [node.label(), node.value()].into_iter().flatten() {
                out.push_str(&text);
                out.push('\n');
            }
        }
        out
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

    /// Stop, while the model is still thinking, ends the answer. What it says when it does come
    /// back is dropped.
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
        until(&mut harness, |app| {
            let chat = app.chat.chat.as_ref();
            chat.is_some_and(|c| c.skills_note().contains("could not be fetched"))
        });
        type_prompt(&mut harness, "what is on the screen?");
        harness.key_press(egui::Key::Enter);
        until(&mut harness, |app| {
            app.chat.chat.as_ref().is_some_and(Chat::busy)
        });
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
        until(&mut harness, |_| !net.carried(MESSAGES).is_empty());
        harness.run();
        let said = text(&harness);
        assert!(said.contains("stopped"), "{said}");
        assert!(!said.contains("Too late."), "{said}");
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
