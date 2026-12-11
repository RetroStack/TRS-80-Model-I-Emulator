//! The editor's bottom panel: which pane is showing, the tab row that picks one, and the chevron
//! that folds it.

use super::*;
use crate::icons::Icon;

/// The six things the bottom panel can show.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Pane {
    /// First, and where the panel opens: while debugging it is what is read after every step.
    #[default]
    Registers,
    /// What is wrong with the last build. Next to the registers because a build that fails
    /// comes here by itself.
    Errors,
    /// Where the last build would land, and on what machine.
    Report,
    Memory,
    Watch,
    /// A conversation with a language model that can work the machine and edit the source.
    Chat,
}

impl Pane {
    /// Every pane, in the order its tab is drawn.
    pub(crate) const ALL: [(Pane, &'static str); 6] = [
        (Pane::Registers, "Registers"),
        (Pane::Errors, "Errors"),
        (Pane::Report, "Report"),
        (Pane::Memory, "Memory"),
        (Pane::Watch, "Watch"),
        (Pane::Chat, "Chat"),
    ];
}

impl App {
    /// The tab row over the bottom panel.
    ///
    /// Tabs because six things in one 190-point panel is the only way "show everything" fits, and
    /// the panel is already resizable for the rest.
    ///
    /// The row ends in the fold: a chevron that takes the panel away, leaving this row where it
    /// was, and brings it back. A tab pressed while it is folded brings it back on that tab, which
    /// is the only reason to press one then. Beside it, while the chat is showing, is "Chat
    /// Settings…", which opens Settings on its Chat tab.
    pub(crate) fn editor_pane_tabs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let problems = self.editor.problems();
            let errors_now = self.editor.problems_key();
            // The conversation's rows, not the chat's version, which moves with anything its
            // settings show: a model list or the skills, in Settings, marked the tab new.
            let chat_now = (self.chat.chat.as_ref()).map_or(0, |c| c.rows().len() as u64);
            // What the open tab shows is seen.
            if self.editor.panel_open {
                match self.editor.pane {
                    Pane::Errors => self.editor.errors_seen = errors_now,
                    Pane::Chat => self.editor.chat_seen = chat_now,
                    _ => {}
                }
            }
            for (pane, name) in Pane::ALL {
                // Something not yet seen says so: nothing cued that a build behind another tab
                // had found problems, or that an answer had come.
                let new = match pane {
                    Pane::Errors => problems > 0 && errors_now != self.editor.errors_seen,
                    Pane::Chat => chat_now != self.editor.chat_seen,
                    _ => false,
                };
                // The Errors tab says how many, so a build with a warning is not silent.
                let name = match pane {
                    Pane::Errors if problems > 0 && new => format!("{name} ({problems}, new)"),
                    Pane::Errors if problems > 0 => format!("{name} ({problems})"),
                    _ if new => format!("{name} (new)"),
                    _ => name.to_owned(),
                };
                // Never focused: a tab holding the focus leaves the machine deaf with nothing on
                // screen to say why.
                let tab = crate::tab(ui, self.editor.pane == pane, name, crate::Focus::Never);
                if tab.clicked() {
                    self.editor.pane = pane;
                    self.editor.panel_open = true;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if chevron(ui, self.editor.panel_open).clicked() {
                    self.editor.panel_open = !self.editor.panel_open;
                }
                // A link to Settings' Chat tab, where the provider, the key and the model are. It
                // was a gear that put the form in place of the conversation.
                let chatting = self.editor.pane == Pane::Chat && self.editor.panel_open;
                if chatting {
                    let ink = crate::theme::accent(ui.visuals());
                    let words = egui::RichText::new("Chat Settings…").color(ink);
                    let link = ui
                        .add(crate::widgets::click(words).frame(false))
                        .on_hover_text("the provider, its key and the model, in Settings");
                    if link.clicked() {
                        self.open_settings_at(crate::settings::window::Tab::Chat);
                    }
                }
            });
        });
    }
}

/// The fold's control: a chevron pointing the way the panel will go.
///
/// Drawn from the icon set rather than typed: the arrow characters are in no font this window can
/// rely on, which is the icon set's reason to exist.
fn chevron(ui: &mut egui::Ui, open: bool) -> egui::Response {
    if open {
        end_button(
            ui,
            Icon::ChevronDown,
            "Hide the panel",
            "fold the panel away, leaving its tabs",
        )
    } else {
        end_button(
            ui,
            Icon::ChevronUp,
            "Show the panel",
            "bring the panel back",
        )
    }
}

/// A small drawn button at the end of the tab row: the fold, and the chat's gear.
fn end_button(ui: &mut egui::Ui, icon: Icon, label: &str, tip: &str) -> egui::Response {
    // Never focused, for the same reason as the tabs beside it.
    let (rect, response) = crate::drawn_button(ui, egui::Vec2::splat(20.0), label, None);
    if ui.is_rect_visible(rect) {
        let look = ui.style().interact(&response);
        ui.painter().extend(crate::icons::shapes(
            rect.shrink(3.0),
            look.fg_stroke.color,
            ui.visuals().window_fill,
            icon,
        ));
    }
    crate::tip(ui, &response, tip);
    response
}
