//! The chat's settings, on the controller the desktop's Chat tab runs on
//! ([`trs80_chat::form::Settings`]): a provider, a key, an address and a model, the key checked
//! before it is kept, and the choice put in use only once it works.
//!
//! Each phone had its own port of this flow, and the ports had drifted from the desktop's in
//! their hints, their key-shape wording and their copy of Ollama's address (DUP-20). Now the
//! decisions are made here, once, and a phone keeps only what it alone can do: the keystore, the
//! threads that wait on it, the preferences the choice is remembered in, and drawing the form.
//! It reads the form with [`Emu::chat_settings`], changes it with [`Emu::chat_settings_do`], and
//! takes what it is asked to do with [`Emu::chat_settings_want`], answering each with
//! [`Emu::chat_settings_answer`].
//!
//! A key typed in the form is held by the form while it is open, as the desktop's is, and goes
//! back to the app only to be kept once its check has passed, or to be carried by the check
//! itself ([`Emu::chat_typed_key`]). It is never in a readout.

use super::*;
use serde_json::json;
use trs80_chat::form::{Saving, Settings, Want};

impl Emu {
    /// Begin the chat with what the app remembered: the provider (by id), the model and Ollama's
    /// address, and the Ollama addresses off the device the person confirmed on an earlier run,
    /// as a JSON array of strings. With no key kept, or nothing to choose a model from, the form
    /// opens by itself once the app has said whether a key is kept. Begun once; later calls change
    /// nothing.
    pub fn chat_begin(
        &mut self,
        provider: &str,
        model: &str,
        address: &str,
        confirmed: &str,
    ) -> Result<(), String> {
        if self.chat_settings.is_some() {
            return Ok(());
        }
        self.chat_setup(provider, model, address)?;
        let confirmed: Vec<String> = serde_json::from_str(confirmed).unwrap_or_default();
        let chat = self.chat_mut()?;
        let mut settings = Settings::new(chat.setup().clone(), confirmed);
        settings.begin(chat);
        self.remembered = Some(settings.setup().clone());
        self.chat_settings = Some(settings);
        Ok(())
    }

    /// The settings and the chat they belong to, once the chat has begun.
    fn settings_and_chat(&mut self) -> Option<(&mut Settings, &mut Chat)> {
        Some((self.chat_settings.as_mut()?, self.chat.as_mut()?))
    }

    /// Move the settings on with whatever the chat has answered since: a Save whose check is in,
    /// a model for a provider with none once its list is in.
    pub(super) fn pump_settings(&mut self) {
        if let Some((settings, chat)) = self.settings_and_chat() {
            settings.pump(chat);
        }
    }

    /// Change the form: `action` is one of
    /// - `open`, `close` and `toggle`; `confirm`, which opens it on an Ollama address off the
    ///   device that the next question would go to, saying why;
    /// - `provider`, `key`, `address` and `model`, each set to `value` (a provider by its id);
    /// - `save`, `forget` and `list_again`.
    pub fn chat_settings_do(&mut self, action: &str, value: &str) -> Result<(), String> {
        let (settings, chat) = self
            .settings_and_chat()
            .ok_or_else(|| "the chat has not begun".to_string())?;
        match action {
            "open" => settings.open(chat),
            "close" => settings.close(),
            "toggle" => settings.toggle(chat),
            "confirm" => settings.confirm_first(chat),
            "provider" => settings.pick(super::chat::provider_of(value)?, chat),
            "key" | "address" | "model" => {
                let form = settings
                    .form_mut()
                    .ok_or("the chat's settings are not open")?;
                let field = match action {
                    "key" => &mut form.key,
                    "address" => &mut form.address,
                    _ => &mut form.model,
                };
                *field = value.to_string();
            }
            "save" => settings.save(chat),
            "forget" => settings.forget(),
            "list_again" => settings.list_again(chat),
            other => return Err(format!("unknown chat settings action \"{other}\"")),
        }
        self.pump_settings();
        Ok(())
    }

    /// The settings as the Chat page draws them, as JSON: `{}` before the chat has begun, and
    /// otherwise
    /// - `setup`: the `provider`, `model` and `address` in use;
    /// - `hint`: what the prompt says before anything is typed;
    /// - `confirm`: whether the next question would go to an Ollama off the device that the
    ///   person has not confirmed, so the form must be shown first;
    /// - `form`: null while it is closed, and otherwise its `provider`, `address` and `model`,
    ///   `typed` (whether a key is typed, never the key), `saving` (`idle`, `checking` or
    ///   `keeping`), `kept` (whether a key is kept for its provider: null while that is being
    ///   found out) and `said`, `{"text", "failed"}` or null.
    pub fn chat_settings(&self) -> String {
        let Some(settings) = &self.chat_settings else {
            return "{}".to_string();
        };
        let s = settings.setup();
        let form = settings.form().map(|f| {
            json!({
                "provider": f.provider.id(),
                "address": f.address,
                "model": f.model,
                "typed": !f.key.trim().is_empty(),
                "saving": match f.saving() {
                    Saving::Idle => "idle",
                    Saving::Checking => "checking",
                    Saving::Keeping => "keeping",
                },
                "kept": settings.kept(f.provider),
                "said": f.said().map(|(text, failed)| json!({ "text": text, "failed": failed })),
            })
        });
        json!({
            "setup": { "provider": s.provider.id(), "model": s.model, "address": s.address },
            "hint": settings.hint(),
            "confirm": settings.needs_confirming(),
            "form": form,
        })
        .to_string()
    }

    /// The next thing the settings ask of the app, as JSON, or `None` when there is nothing:
    /// - `{"want": "look_up", "provider"}`: say whether a key is kept for it;
    /// - `{"want": "keep", "provider", "key"}`: keep this key, whose check it passed;
    /// - `{"want": "forget", "provider"}`: take its key away;
    /// - `{"want": "confirmed", "addresses"}`: remember these Ollama addresses for the next run;
    /// - `{"want": "remember", "provider", "model", "address"}`: what is in use has changed, by a
    ///   Save or a model chosen for a provider that had none; remember it for the next run.
    ///
    /// The first three are answered with [`Emu::chat_settings_answer`].
    pub fn chat_settings_want(&mut self) -> Option<String> {
        let settings = self.chat_settings.as_mut()?;
        let want = match settings.next_want() {
            Some(Want::LookUp(p)) => json!({ "want": "look_up", "provider": p.id() }),
            Some(Want::Keep(p, key)) => json!({ "want": "keep", "provider": p.id(), "key": key }),
            Some(Want::Forget(p)) => json!({ "want": "forget", "provider": p.id() }),
            Some(Want::Confirmed(all)) => json!({ "want": "confirmed", "addresses": all }),
            None => {
                settings.take_applied();
                let now = settings.setup();
                if self.remembered.as_ref() == Some(now) {
                    return None;
                }
                self.remembered = Some(now.clone());
                json!({
                    "want": "remember", "provider": now.provider.id(),
                    "model": now.model, "address": now.address,
                })
            }
        };
        Some(want.to_string())
    }

    /// The app's answer to a want: `want` is `look_up`, `keep` or `forget`, for `provider` (by
    /// id). `outcome` is `kept` or `none` for a look-up the keystore answered, `done` for a key
    /// kept or forgotten, and `failed` with `why` for anything the keystore refused.
    pub fn chat_settings_answer(
        &mut self,
        want: &str,
        provider: &str,
        outcome: &str,
        why: &str,
    ) -> Result<(), String> {
        let p = super::chat::provider_of(provider)?;
        let failed = (outcome == "failed").then(|| why.to_string());
        let (settings, chat) = self
            .settings_and_chat()
            .ok_or_else(|| "the chat has not begun".to_string())?;
        match want {
            "look_up" => {
                let kept = failed.map_or(Ok(outcome == "kept"), Err);
                settings.key_looked_up(p, kept, chat);
            }
            "keep" => settings.key_kept(p, failed.map_or(Ok(()), Err), chat),
            "forget" => settings.key_forgotten(p, failed.map_or(Ok(()), Err)),
            other => return Err(format!("unknown chat settings want \"{other}\"")),
        }
        self.pump_settings();
        Ok(())
    }

    /// The key typed for `provider`, which its check carries before it is kept: as it was when
    /// Save was pressed, and `None` once the form is not checking.
    pub fn chat_typed_key(&self, provider: &str) -> Option<String> {
        let p = Provider::from_id(provider)?;
        self.chat_settings.as_ref()?.typed_key(p)
    }
}
