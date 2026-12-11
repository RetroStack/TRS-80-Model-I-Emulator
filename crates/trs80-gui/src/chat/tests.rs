use super::*;

use crate::editor::Pane;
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
