//! The chat's settings, as a person changes them: a provider, a key, an address and a model, the
//! key checked before it is kept, and the choice put in use only once it works.
//!
//! The desktop window had this flow, and each phone a port of it, and the three had drifted: in
//! their hints, in what a key the keychain would not read was said to be, and in whether a check
//! that failed while the form was closed was ever said at all (DUP-20). Here it is once, as state
//! and decisions. A front end keeps what only it can do: the keychain, the threads that wait on
//! it, where the choice is remembered, and drawing the form. It is told what to do by
//! [`Settings::next_want`] and answers with [`Settings::key_looked_up`], [`Settings::key_kept`]
//! and [`Settings::key_forgotten`].
//!
//! The [`Chat`] the settings belong to is passed to each call that has to ask it something,
//! rather than kept here: it carries the checks and the model lists, and it is the front end's.

use crate::chat::{Chat, Check, Listing, Setup};
use crate::providers::{ollama_host, ollama_is_local, Provider, OLLAMA_ADDRESS};
use std::collections::{HashMap, VecDeque};
use trs80_host::keychain;

/// Where a Save has got.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Saving {
    Idle,
    /// The key or the address is being tried.
    Checking,
    /// It worked, and the key is going into the keychain.
    Keeping,
}

/// The settings, as they are being changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Form {
    pub provider: Provider,
    /// The key as typed. Never drawn, and kept nowhere until its check has passed.
    pub key: String,
    pub address: String,
    pub model: String,
    saving: Saving,
    /// The key as it was when Save was pressed: what the check carries, and what is kept once
    /// it passes, whatever the field says by then.
    checking: String,
    /// What the form last had to say, and whether it is a failure.
    said: Option<(String, bool)>,
}

impl Form {
    /// Where a Save has got: the form's buttons wait while it is anything but `Idle`.
    pub fn saving(&self) -> Saving {
        self.saving
    }

    /// What the form has to say, and whether it is a failure.
    pub fn said(&self) -> Option<(&str, bool)> {
        self.said
            .as_ref()
            .map(|(text, failed)| (text.as_str(), *failed))
    }
}

/// Something only the front end can do, which the settings are waiting on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Want {
    /// Find out whether a key is kept for this provider, and answer with
    /// [`Settings::key_looked_up`].
    LookUp(Provider),
    /// Keep this key for this provider, whose check it passed, and answer with
    /// [`Settings::key_kept`].
    Keep(Provider, String),
    /// Take this provider's key away, and answer with [`Settings::key_forgotten`].
    Forget(Provider),
    /// The Ollama addresses off this machine the person has pressed Save on, all of them, to be
    /// remembered for the next run. See [`Settings::needs_confirming`].
    Confirmed(Vec<String>),
}

/// The chat's settings: what is in use, the form while it is open, and what is known about the
/// keys.
#[derive(Debug)]
pub struct Settings {
    /// The provider, model and address the conversation uses.
    setup: Setup,
    form: Option<Form>,
    /// Whether each provider has a key kept: `None` while that is being looked up.
    kept: HashMap<Provider, Option<bool>>,
    /// What the keychain said when it would not say whether a provider has a key, kept for the
    /// hint while the form, which also shows it, is closed.
    unreadable: HashMap<Provider, String>,
    /// What the keychain said when keeping or forgetting a key failed while the form was closed
    /// or showing another provider: said in the hint, and in the form when it next opens on that
    /// provider. Said only to an open form, it was usually thrown away.
    key_trouble: HashMap<Provider, String>,
    /// The Ollama addresses off this machine that may be sent anything: those the person saved.
    confirmed: Vec<String>,
    /// Save has just put new settings in use, for the front end to remember.
    applied: bool,
    wants: VecDeque<Want>,
}

impl Settings {
    /// The settings with `setup` in use, and the Ollama addresses the person confirmed on an
    /// earlier run.
    pub fn new(setup: Setup, confirmed: Vec<String>) -> Settings {
        Settings {
            setup,
            form: None,
            kept: HashMap::new(),
            unreadable: HashMap::new(),
            key_trouble: HashMap::new(),
            confirmed,
            applied: false,
            wants: VecDeque::new(),
        }
    }

    /// The provider, model and address in use.
    pub fn setup(&self) -> &Setup {
        &self.setup
    }

    /// The form, while it is open.
    pub fn form(&self) -> Option<&Form> {
        self.form.as_ref()
    }

    /// The form, to type into.
    pub fn form_mut(&mut self) -> Option<&mut Form> {
        self.form.as_mut()
    }

    /// Whether a key is kept for `provider`: `None` when that is not known yet.
    pub fn kept(&self, provider: Provider) -> Option<bool> {
        self.kept.get(&provider).copied().flatten()
    }

    /// The next thing the front end is asked to do.
    pub fn next_want(&mut self) -> Option<Want> {
        self.wants.pop_front()
    }

    /// Whether Save has put new settings in use since this was last asked.
    pub fn take_applied(&mut self) -> bool {
        std::mem::take(&mut self.applied)
    }

    /// The key typed in the form for `provider`, which a check carries before it is kept: as it
    /// was when Save was pressed, and nothing once the form is not checking.
    pub fn typed_key(&self, provider: Provider) -> Option<String> {
        self.form
            .as_ref()
            .filter(|f| f.provider == provider && f.saving == Saving::Checking)
            .map(|f| f.checking.clone())
    }

    // ---- Ollama off this machine ---------------------------------------------------------------

    /// Whether the next question would go to an Ollama the person has not confirmed.
    ///
    /// The provider, model and address can come from a settings file found in whatever folder a
    /// front end was started in, and a folder of games can ship one. Ollama on this machine is
    /// what the provider is for and goes ahead. An address off it gets the questions and the
    /// editor's whole source, in cleartext, and its answers drive the machine and the editor, so it
    /// is used only once the person has seen it in the form and pressed Save.
    pub fn needs_confirming(&self) -> bool {
        self.setup.provider == Provider::Ollama && !self.reachable(&self.setup.address)
    }

    /// Whether `address` may be sent anything: this machine, or one the person confirmed.
    fn reachable(&self, address: &str) -> bool {
        ollama_is_local(address) || self.confirmed.iter().any(|a| a == address)
    }

    /// Remember that the person pressed Save on `address`. Save on an Ollama address does this
    /// itself; it is here for a front end that confirms one some other way.
    pub fn confirm(&mut self, address: &str) {
        if self.reachable(address) {
            return;
        }
        self.confirmed.push(address.to_string());
        self.wants
            .push_back(Want::Confirmed(self.confirmed.clone()));
    }

    /// Open the form on the address the next question would go to, saying why.
    pub fn confirm_first(&mut self, chat: &mut Chat) {
        self.open(chat);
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

    // ---- the form -------------------------------------------------------------------------------

    /// The conversation has begun: find out whether there is a key. With none, or nothing to
    /// choose a model from, the form opens by itself.
    pub fn begin(&mut self, chat: &mut Chat) {
        let provider = self.setup.provider;
        if provider.keyed() {
            self.look_up(provider);
        } else if self.setup.model.is_empty() {
            self.open(chat);
        }
    }

    /// The gear: open the form, or close it.
    pub fn toggle(&mut self, chat: &mut Chat) {
        if self.form.take().is_none() {
            self.open(chat);
        }
    }

    /// Open the form on what is in use.
    pub fn open(&mut self, chat: &mut Chat) {
        let s = &self.setup;
        self.form = Some(Form {
            provider: s.provider,
            key: String::new(),
            address: s.address.clone(),
            model: s.model.clone(),
            saving: Saving::Idle,
            checking: String::new(),
            said: self.key_trouble.remove(&s.provider).map(|why| (why, true)),
        });
        self.showing(s.provider, chat);
    }

    /// Close the form, keeping nothing.
    pub fn close(&mut self) {
        self.form = None;
    }

    /// The person picked `provider` in the form. Another provider starts with an empty key and,
    /// unless it is the one in use, no model.
    pub fn pick(&mut self, provider: Provider, chat: &mut Chat) {
        let Some(form) = &mut self.form else { return };
        if form.provider == provider {
            return;
        }
        form.provider = provider;
        form.model = if provider == self.setup.provider {
            self.setup.model.clone()
        } else {
            String::new()
        };
        form.key.clear();
        form.said = None;
        form.saving = Saving::Idle;
        self.showing(provider, chat);
    }

    /// The form is showing `provider`: find out whether it has a key, and list its models if they
    /// can be listed yet.
    fn showing(&mut self, provider: Provider, chat: &mut Chat) {
        if provider.keyed() {
            self.look_up(provider);
        }
        self.list(provider, chat);
    }

    /// List the models of the provider the form shows again, after a list that failed.
    pub fn list_again(&mut self, chat: &mut Chat) {
        if let Some(provider) = self.form.as_ref().map(|f| f.provider) {
            self.list(provider, chat);
        }
    }

    /// List `provider`'s models, unless that needs a key and none is kept.
    fn list(&mut self, provider: Provider, chat: &mut Chat) {
        let address = match &self.form {
            Some(form) if form.provider == provider => form.address.trim().to_string(),
            _ => self.setup.address.clone(),
        };
        // Not even the list of models from an Ollama nobody has confirmed: Save asks it first.
        if provider == Provider::Ollama && !self.reachable(&address) {
            return;
        }
        if !provider.list_needs_key() || self.kept(provider) == Some(true) {
            chat.list(provider, &address);
        }
    }

    /// Ask the front end whether `provider` has a key kept, unless that is known or being asked.
    fn look_up(&mut self, provider: Provider) {
        if self.kept.contains_key(&provider) {
            return;
        }
        self.kept.insert(provider, None);
        self.wants.push_back(Want::LookUp(provider));
    }

    /// The answer to [`Want::LookUp`].
    pub fn key_looked_up(
        &mut self,
        provider: Provider,
        kept: Result<bool, String>,
        chat: &mut Chat,
    ) {
        match kept {
            Ok(kept) => {
                self.kept.insert(provider, Some(kept));
                self.unreadable.remove(&provider);
                self.key_trouble.remove(&provider);
                let shown = self.form.as_ref().map(|f| f.provider);
                let modelless = provider == self.setup.provider && self.setup.model.is_empty();
                if kept && (shown == Some(provider) || modelless) {
                    self.list(provider, chat);
                } else if !kept && provider == self.setup.provider && shown.is_none() {
                    self.open(chat);
                }
            }
            Err(why) => {
                self.kept.remove(&provider);
                self.unreadable.insert(provider, why.clone());
                self.say(provider, why, true);
            }
        }
    }

    /// The answer to [`Want::Keep`].
    pub fn key_kept(&mut self, provider: Provider, done: Result<(), String>, chat: &mut Chat) {
        match done {
            Ok(()) => {
                self.kept.insert(provider, Some(true));
                self.key_trouble.remove(&provider);
                if self.form.as_ref().is_some_and(|f| f.provider == provider) {
                    self.apply(chat);
                }
            }
            Err(why) => self.say(provider, why, true),
        }
    }

    /// The answer to [`Want::Forget`].
    pub fn key_forgotten(&mut self, provider: Provider, done: Result<(), String>) {
        let (text, failed) = match done {
            Ok(()) => {
                self.kept.insert(provider, Some(false));
                self.key_trouble.remove(&provider);
                ("The key is forgotten.".to_string(), false)
            }
            Err(why) => (why, true),
        };
        self.say(provider, text, failed);
    }

    /// Put `text` under the form, if it is showing `provider`, and end any Save. A failure it is
    /// not there to show is kept for the hint and for when it next opens.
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
    pub fn save(&mut self, chat: &mut Chat) {
        let Some(form) = &self.form else { return };
        let provider = form.provider;
        let key = form.key.trim().to_string();
        if provider.keyed() && key.is_empty() {
            if self.kept(provider) == Some(true) {
                return self.apply(chat);
            }
            return self.say(provider, "Paste a key first.".to_string(), true);
        }
        if provider.keyed() && !keychain::well_formed(&key) {
            let why = keychain::KeyError::Malformed.to_string();
            return self.say(provider, why, true);
        }
        let Some(form) = &mut self.form else { return };
        if form.address.trim().is_empty() {
            form.address = OLLAMA_ADDRESS.to_string();
        }
        form.said = None;
        form.saving = Saving::Checking;
        form.checking = key;
        chat.check(provider, form.address.trim());
    }

    /// Take Forget Key: ask the front end to take the key away.
    pub fn forget(&mut self) {
        if let Some(form) = &self.form {
            self.wants.push_back(Want::Forget(form.provider));
        }
    }

    /// Move on whatever the chat has answered since: a Save whose check is in, and a model for a
    /// provider that has none once its list is in. Called each time the chat is pumped.
    pub fn pump(&mut self, chat: &mut Chat) {
        self.follow(chat);
        self.fill_models(chat);
    }

    /// Move a Save on once its check has an answer: keep the key that passed, or say why it did
    /// not.
    fn follow(&mut self, chat: &mut Chat) {
        let Some(form) = &self.form else { return };
        if form.saving != Saving::Checking {
            return;
        }
        let (provider, key) = (form.provider, form.checking.clone());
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
                self.wants.push_back(Want::Keep(provider, key));
            }
            Ok(()) => self.apply(chat),
        }
    }

    /// Use what the form says, and close it. A model is chosen for a provider that has none yet
    /// once its list is in.
    fn apply(&mut self, chat: &mut Chat) {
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
        chat.set_setup(self.setup.clone());
        self.applied = true;
        if self.setup.model.is_empty() {
            self.list(self.setup.provider, chat);
        }
    }

    /// A model for whatever has none, once the provider's list is in: the one this project was
    /// made with where it is there, and otherwise the newest.
    fn fill_models(&mut self, chat: &mut Chat) {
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

    /// What the prompt says before anything is typed: who will be asked, or what is missing.
    /// How a question is sent is the front end's to add, once [`Settings::ready`].
    pub fn hint(&self) -> String {
        if let Some(missing) = self.missing() {
            return missing;
        }
        let s = &self.setup;
        // "Ollama (your own machine)" is only true of an address on it.
        let who = if s.provider == Provider::Ollama && !ollama_is_local(&s.address) {
            format!("Ollama at {}", ollama_host(&s.address))
        } else {
            s.provider.name().to_string()
        };
        format!("Ask {who}, {}.", s.model)
    }

    /// Whether nothing is missing to ask a question: a key that can be read where one is
    /// needed, and a model.
    pub fn ready(&self) -> bool {
        self.missing().is_none()
    }

    /// What has to be put right before a question can be asked, said as the hint says it.
    fn missing(&self) -> Option<String> {
        let s = &self.setup;
        if let Some(why) = self.unreadable.get(&s.provider) {
            return Some(format!("{}.", crate::KeyTrouble::Unreadable(why.clone())));
        }
        if let Some(why) = self.key_trouble.get(&s.provider) {
            return Some(format!("The keychain would not change the key: {why}."));
        }
        if s.provider.keyed() && self.kept(s.provider) == Some(false) {
            return Some(format!(
                "Add a key for {} in Chat Settings.",
                s.provider.name()
            ));
        }
        if s.model.is_empty() {
            return Some("Choose a model in Chat Settings.".to_string());
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::{Job, Key};

    fn setup(provider: Provider, model: &str) -> Setup {
        Setup {
            provider,
            model: model.into(),
            address: OLLAMA_ADDRESS.into(),
        }
    }

    /// A chat that makes no machine calls, which nothing here needs.
    fn chat(setup: Setup) -> Chat {
        Chat::new(setup, Box::new(|| Err("no machine here".to_string())))
    }

    /// The request the chat queued next, its ticket and whose key it carries.
    fn fetch(chat: &mut Chat) -> (u64, Key) {
        match chat.next_job() {
            Some(Job::Fetch { ticket, key, .. }) => (ticket, key),
            _ => panic!("no request was queued"),
        }
    }

    fn said(s: &Settings) -> Option<(String, bool)> {
        s.form()
            .and_then(Form::said)
            .map(|(text, failed)| (text.to_string(), failed))
    }

    /// With no key kept, the form opens by itself and the hint says what is missing; Save asks
    /// for a key, and refuses one that is not shaped like a key.
    #[test]
    fn with_no_key_kept_the_form_opens_and_asks_for_one() {
        let mut s = Settings::new(setup(Provider::OpenAi, "gpt-5"), vec![]);
        let mut c = chat(s.setup().clone());
        s.begin(&mut c);
        assert_eq!(s.next_want(), Some(Want::LookUp(Provider::OpenAi)));
        assert!(s.form().is_none());

        s.key_looked_up(Provider::OpenAi, Ok(false), &mut c);
        assert!(s.form().is_some(), "opened by itself");
        assert!(s.hint().starts_with("Add a key for OpenAI"), "{}", s.hint());
        assert!(!s.ready(), "nothing can be asked yet");

        s.save(&mut c);
        assert_eq!(said(&s), Some(("Paste a key first.".into(), true)));
        s.form_mut().unwrap().key = "has a space".into();
        s.save(&mut c);
        let malformed = keychain::KeyError::Malformed.to_string();
        assert_eq!(said(&s), Some((malformed, true)));
        assert!(c.next_job().is_none(), "nothing was checked");
    }

    /// Save checks the typed key, asks for it to be kept once the check passes, and only once it
    /// is kept puts the form's choice in use.
    #[test]
    fn a_key_is_kept_only_once_its_check_passes_and_then_the_choice_is_used() {
        let mut s = Settings::new(setup(Provider::OpenAi, "gpt-5"), vec![]);
        let mut c = chat(s.setup().clone());
        s.open(&mut c);
        assert_eq!(s.next_want(), Some(Want::LookUp(Provider::OpenAi)));
        let form = s.form_mut().unwrap();
        form.key = " sk-good ".into();
        form.model = "gpt-6".into();
        s.save(&mut c);
        assert_eq!(s.form().unwrap().saving(), Saving::Checking);

        let (ticket, key) = fetch(&mut c);
        assert_eq!(key, Key::Typed(Provider::OpenAi));
        assert_eq!(s.typed_key(Provider::OpenAi).as_deref(), Some("sk-good"));
        c.done(ticket, Ok((200, b"{\"data\":[]}".to_vec())));
        s.pump(&mut c);
        assert_eq!(
            s.next_want(),
            Some(Want::Keep(Provider::OpenAi, "sk-good".into()))
        );
        assert_eq!(s.form().unwrap().saving(), Saving::Keeping);
        assert!(!s.take_applied(), "not in use until it is kept");

        s.key_kept(Provider::OpenAi, Ok(()), &mut c);
        assert!(s.form().is_none());
        assert_eq!(s.setup().model, "gpt-6");
        assert_eq!(c.setup().model, "gpt-6", "and the chat uses it");
        assert_eq!(s.kept(Provider::OpenAi), Some(true));
        assert!(s.take_applied());
        assert!(!s.take_applied(), "said once");
        // Who is asked, and nothing about keys: how a question is sent is each front end's.
        assert!(s.ready());
        assert_eq!(s.hint(), "Ask OpenAI, gpt-6.");
    }

    /// The key kept is the one checked. The field could be edited while its check was out, and
    /// the key was read from it again when the check was carried and when it passed: one never
    /// checked was kept.
    #[test]
    fn the_key_kept_is_the_one_checked_whatever_the_field_says_by_then() {
        let mut s = Settings::new(setup(Provider::OpenAi, "gpt-5"), vec![]);
        let mut c = chat(s.setup().clone());
        s.open(&mut c);
        s.next_want();
        s.form_mut().unwrap().key = " sk-checked ".into();
        s.save(&mut c);
        s.form_mut().unwrap().key = "sk-never-checked".into();
        let (ticket, _) = fetch(&mut c);
        assert_eq!(s.typed_key(Provider::OpenAi).as_deref(), Some("sk-checked"));
        c.done(ticket, Ok((200, b"{\"data\":[]}".to_vec())));
        s.pump(&mut c);
        assert_eq!(
            s.next_want(),
            Some(Want::Keep(Provider::OpenAi, "sk-checked".into()))
        );
    }

    /// A key whose check fails is kept nowhere, and the form says why.
    #[test]
    fn a_failed_check_keeps_nothing_and_says_why() {
        let mut s = Settings::new(setup(Provider::OpenAi, "gpt-5"), vec![]);
        let mut c = chat(s.setup().clone());
        s.open(&mut c);
        s.form_mut().unwrap().key = "sk-bad".into();
        s.save(&mut c);
        let (ticket, _) = fetch(&mut c);
        let refused = br#"{"error":{"message":"Incorrect API key provided: sk-x."}}"#;
        c.done(ticket, Ok((401, refused.to_vec())));
        s.pump(&mut c);
        assert_eq!(s.next_want(), Some(Want::LookUp(Provider::OpenAi)));
        assert_eq!(s.next_want(), None, "nothing is kept");
        assert_eq!(s.form().unwrap().saving(), Saving::Idle);
        assert!(said(&s).is_some_and(|(_, failed)| failed));
        assert!(!s.take_applied());
    }

    /// What the keychain says while the form is closed is not thrown away: the hint says it, and
    /// so does the form when it next opens.
    #[test]
    fn keychain_trouble_while_the_form_is_closed_is_kept_for_the_hint_and_the_form() {
        let mut s = Settings::new(setup(Provider::OpenAi, "gpt-5"), vec![]);
        let mut c = chat(s.setup().clone());
        s.begin(&mut c);
        s.key_looked_up(Provider::OpenAi, Ok(true), &mut c);
        assert!(s.form().is_none());

        s.key_kept(
            Provider::OpenAi,
            Err("the keychain is locked".into()),
            &mut c,
        );
        assert!(s.hint().contains("the keychain is locked"), "{}", s.hint());
        s.open(&mut c);
        assert_eq!(said(&s), Some(("the keychain is locked".into(), true)));

        s.close();
        s.key_looked_up(Provider::OpenAi, Err("access denied".into()), &mut c);
        assert!(s.hint().contains("access denied"), "{}", s.hint());
    }

    /// Picking another provider starts its form afresh: no key, and no model unless it is the
    /// provider in use.
    #[test]
    fn picking_another_provider_starts_its_form_afresh() {
        let mut s = Settings::new(setup(Provider::OpenAi, "gpt-5"), vec![]);
        let mut c = chat(s.setup().clone());
        s.open(&mut c);
        s.form_mut().unwrap().key = "sk-typed".into();
        s.pick(Provider::Anthropic, &mut c);
        let form = s.form().unwrap();
        assert_eq!(form.provider, Provider::Anthropic);
        assert!(form.key.is_empty() && form.model.is_empty(), "{form:?}");
        assert_eq!(s.next_want(), Some(Want::LookUp(Provider::OpenAi)));
        assert_eq!(s.next_want(), Some(Want::LookUp(Provider::Anthropic)));

        s.pick(Provider::OpenAi, &mut c);
        assert_eq!(
            s.form().unwrap().model,
            "gpt-5",
            "the one in use comes back"
        );
        assert_eq!(s.next_want(), None, "already looked up");
    }

    /// The confirmation reads an address's host loosely, so `http://localhost:11434@evil.example`
    /// reads to it as this machine. That is safe only because nothing is ever sent to an address
    /// that holds more than a scheme, a host and a port: the chat refuses one before it builds a
    /// request, for a list, a check or a question alike. This pins that.
    #[test]
    fn an_address_dressed_as_this_machine_is_never_sent_anything() {
        for address in [
            "http://localhost:11434@evil.example",
            "http://evil.example@localhost:11434",
            "http://localhost:11434/@evil.example",
            "http://127.0.0.1:11434#@evil.example",
        ] {
            let dressed = Setup {
                provider: Provider::Ollama,
                model: "qwen3".into(),
                address: address.into(),
            };
            let mut s = Settings::new(dressed.clone(), vec![]);
            let mut c = chat(dressed);
            s.open(&mut c);
            assert!(
                c.next_job().is_none(),
                "{address}: its models were asked for"
            );
            s.save(&mut c);
            assert!(c.next_job().is_none(), "{address}: it was checked");
            s.pump(&mut c);
            assert!(said(&s).is_some_and(|(_, failed)| failed), "{address}");
            c.ask("What is at 3C00?");
            assert!(c.next_job().is_none(), "{address}: it was asked a question");
        }
    }

    /// An Ollama off this machine is not asked anything, not even for its models, until the
    /// person has seen its address in the form and pressed Save; then it is remembered.
    #[test]
    fn an_ollama_off_this_machine_is_used_only_once_saved() {
        let away = Setup {
            provider: Provider::Ollama,
            model: "qwen3".into(),
            address: "http://10.0.0.5:11434".into(),
        };
        let mut s = Settings::new(away.clone(), vec![]);
        let mut c = chat(away.clone());
        assert!(s.needs_confirming());
        s.confirm_first(&mut c);
        let (text, failed) = said(&s).expect("says why");
        assert!(text.contains("10.0.0.5") && !failed, "{text}");
        assert!(c.next_job().is_none(), "not even its models are asked for");

        s.save(&mut c);
        let (ticket, key) = fetch(&mut c);
        assert_eq!(key, Key::None);
        c.done(ticket, Ok((200, b"{\"models\":[]}".to_vec())));
        s.pump(&mut c);
        assert!(s.form().is_none());
        assert_eq!(
            s.next_want(),
            Some(Want::Confirmed(vec!["http://10.0.0.5:11434".into()]))
        );
        assert!(!s.needs_confirming());
        assert!(!Settings::new(away, vec!["http://10.0.0.5:11434".into()]).needs_confirming());
    }
}
