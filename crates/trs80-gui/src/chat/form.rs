//! The chat's settings form: the provider, its key and where it is kept, the model, and checking
//! before saving.

use super::*;

impl ChatTab {
    /// The settings: the provider, its key or Ollama's address, the model, what is sent where, and
    /// the skills.
    pub(super) fn settings(&mut self, ui: &mut egui::Ui) {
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
pub(super) fn kept_note(kept: Option<bool>, store: Option<&str>) -> String {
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
pub(super) fn model_picker(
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
pub(super) fn submitted(ui: &egui::Ui, field: &egui::Response) -> bool {
    field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

/// Save's tip. A key is checked and kept only for a provider that has one: Ollama's Save checks
/// the address and the model.
pub(super) fn save_tip(keyed: bool) -> &'static str {
    if keyed {
        "check the key, keep it, and use these"
    } else {
        "check the address and the model, and use these"
    }
}

/// A button here: never focused. One that can hold the focus lets Tab park on it, and the machine
/// goes deaf with nothing on screen to say why. Only the inline question about unsaved changes
/// takes the focus, so the keyboard can answer it.
pub(super) fn button(ui: &mut egui::Ui, text: &str, enabled: bool, tip: &str) -> bool {
    crate::button(ui, text, enabled, tip, crate::Focus::Never)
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

    /// Save's tip speaks of a key only for a provider that has one.
    #[test]
    fn saves_tip_speaks_of_a_key_only_where_there_is_one() {
        assert!(save_tip(true).contains("key"));
        assert!(!save_tip(false).contains("key"));
    }
}
