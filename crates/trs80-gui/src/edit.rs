//! The Edit menu: Undo, Redo, Cut, Copy, Paste and Select All, for the window in front.
//!
//! Where a text field has the keyboard, an edit is handed to it as the key or the event egui
//! makes of its shortcut. The macOS menu bar takes ⌘C and the rest before the window sees them,
//! so without this the field would never hear of them. Where no field has it, in the main window
//! the machine does: Paste types the clipboard into the machine, as ⌘V already did there, and
//! Copy copies the screen's text, which is Copy Screen Text in the menu.
//!
//! egui reads a window's input only while it draws that window, so an edit waits for the start
//! of its window's next pass ([`App::take_edit`]), before anything there is drawn. For the main
//! window that is also what makes the menu band work: the click that chose the edit is a click
//! outside the field, and a field handed the edit in that same pass lets go of the keyboard
//! before it reads it.
//!
//! On Windows and Linux the menus are a band inside the main window, and opening one takes the
//! keyboard from the field that had it. The field that had it last is remembered
//! ([`App::remember_field`]) and given it back before the edit.

use crate::commands::Command;
use crate::App;

/// An edit waiting for the window it is for, with the clipboard's text for a Paste.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pending {
    viewport: egui::ViewportId,
    edit: Command,
    text: Option<String>,
}

/// The events egui makes of an edit's shortcut, for a text field.
fn events(edit: Command, pasted: Option<String>) -> Vec<egui::Event> {
    let key = |key, modifiers| {
        [true, false]
            .map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            })
            .to_vec()
    };
    match edit {
        Command::Undo => key(egui::Key::Z, egui::Modifiers::COMMAND),
        Command::Redo => key(
            egui::Key::Z,
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        ),
        Command::SelectAll => key(egui::Key::A, egui::Modifiers::COMMAND),
        Command::Cut => vec![egui::Event::Cut],
        Command::Copy => vec![egui::Event::Copy],
        Command::Paste => pasted.map(egui::Event::Paste).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// The text on the clipboard, if it holds any.
pub(crate) fn clipboard() -> Option<String> {
    arboard::Clipboard::new().ok()?.get_text().ok()
}

/// The window in front: the Assembler or Settings in a window of its own, or the main window.
pub(crate) fn front(ctx: &egui::Context) -> egui::ViewportId {
    [
        crate::editor::viewport_id(),
        crate::settings::setup::viewport_id(),
    ]
    .into_iter()
    .find(|&id| ctx.input_for(id, |i| i.viewport().focused) == Some(true))
    .unwrap_or(egui::ViewportId::ROOT)
}

impl App {
    /// Carry out an Edit command for the window in front, at the start of its next pass.
    pub(crate) fn edit(&mut self, edit: Command, ctx: &egui::Context) {
        let text = match edit {
            Command::Paste => match (self.clipboard)() {
                Some(text) => Some(text),
                None => return self.fail("the clipboard holds no text to paste"),
            },
            _ => None,
        };
        self.pending_edit = Some(Pending {
            viewport: front(ctx),
            edit,
            text,
        });
    }

    /// Hand a waiting edit for `viewport` to it, at the start of its pass: to the field that has
    /// the keyboard, or in the main window to the one that had it before a menu opened, or else
    /// to the machine. In the main window this comes before [`App::remember_field`], which would
    /// forget the field a menu took the keyboard from.
    pub(crate) fn take_edit(&mut self, ctx: &egui::Context, viewport: egui::ViewportId) {
        let Some(pending) = self.pending_edit.take_if(|p| p.viewport == viewport) else {
            return;
        };
        let main = viewport == egui::ViewportId::ROOT;
        let field = ctx
            .memory(|m| m.focused())
            .or(if main { self.last_field } else { None });
        match field {
            Some(id) => {
                ctx.memory_mut(|m| m.request_focus(id));
                ctx.input_mut(|i| i.events.extend(events(pending.edit, pending.text)));
            }
            None if main => match pending.edit {
                Command::Paste => {
                    if let Some(text) = pending.text {
                        self.paste_into_machine(&text);
                    }
                }
                Command::Copy => self.copy_screen_text(ctx),
                _ => {}
            },
            None => {}
        }
    }

    /// Keep the field that has the main window's keyboard, so an edit chosen from a menu that
    /// took it can give it back. A click takes the keyboard as it starts, before the menu it
    /// opens is open, so the field is kept while a click is under way or a menu is open, and
    /// forgotten after one that opened nothing: the screen was clicked, and the machine has it.
    pub(crate) fn remember_field(&mut self, ctx: &egui::Context) {
        let clicking = ctx
            .input(|i| i.pointer.any_down() || i.pointer.any_pressed() || i.pointer.any_released());
        match ctx.memory(|m| m.focused()) {
            Some(id) => self.last_field = Some(id),
            None if !clicking && !egui::Popup::is_any_open(ctx) => self.last_field = None,
            None => {}
        }
    }

    /// Whether a text field has the keyboard in the window in front, which Undo, Redo, Cut and
    /// Select All need, and which makes Copy the field's rather than the screen's.
    pub(crate) fn typing(&self, ctx: &egui::Context) -> bool {
        match front(ctx) {
            id if id == crate::editor::viewport_id() => self.editor.typing,
            id if id == crate::settings::setup::viewport_id() => self.setup_typing,
            _ => self.last_field.is_some(),
        }
    }

    /// Put the screen's text on the clipboard: Copy, with the machine in front.
    pub(crate) fn copy_screen_text(&mut self, ctx: &egui::Context) {
        ctx.copy_text(self.screen_said.1.clone());
        self.say("screen text copied");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable;
    use egui_kittest::Harness;

    /// The window, the field's text, and an edit chosen from a menu for the next frame.
    type State = (App, String, Option<Command>);

    /// A text field beside the machine, as the debugger's address fields are. A chosen edit
    /// runs at the start of a frame, as the menu bar's choices do.
    fn window() -> Harness<'static, State> {
        let mut app = crate::testkit::app(
            trs80_core::MachineConfig::base_16k(),
            trs80_host::Speed::Paused,
        );
        app.clipboard = || Some("HELLO".into());
        Harness::builder()
            .with_size(egui::vec2(400.0, 200.0))
            .build_ui_state(
                |ui, (app, text, chosen): &mut State| {
                    if let Some(edit) = chosen.take() {
                        app.edit(edit, ui.ctx());
                    }
                    app.take_edit(ui.ctx(), egui::ViewportId::ROOT);
                    app.remember_field(ui.ctx());
                    ui.add(egui::TextEdit::singleline(text).id_salt("field"));
                },
                (app, String::new(), None),
            )
    }

    /// Choose an edit, run the one frame it is carried out in, and answer what that frame put
    /// on the clipboard.
    fn choose(h: &mut Harness<'static, State>, edit: Command) -> Option<String> {
        h.state_mut().2 = Some(edit);
        h.step();
        let copied = h
            .output()
            .platform_output
            .commands
            .iter()
            .find_map(|c| match c {
                egui::OutputCommand::CopyText(text) => Some(text.clone()),
                _ => None,
            });
        h.run();
        copied
    }

    /// With a field focused, each edit reaches it: Paste puts the clipboard's text in, Select All
    /// and Copy copy it, Cut takes it out, and Undo puts it back.
    #[test]
    fn an_edit_reaches_the_field_that_has_the_keyboard() {
        let mut h = window();
        h.run();
        h.get_by_role(egui::accesskit::Role::TextInput).click();
        h.run();
        choose(&mut h, Command::Paste);
        assert_eq!(h.state().1, "HELLO");
        choose(&mut h, Command::SelectAll);
        assert_eq!(choose(&mut h, Command::Copy).as_deref(), Some("HELLO"));
        assert_eq!(choose(&mut h, Command::Cut).as_deref(), Some("HELLO"));
        assert_eq!(h.state().1, "");
        choose(&mut h, Command::Undo);
        assert_eq!(h.state().1, "HELLO");
        choose(&mut h, Command::Redo);
        assert_eq!(h.state().1, "");
        h.state().0.session.shutdown();
    }

    /// With nothing focused, the machine has the keyboard: Copy copies the screen's text and
    /// Paste types into the machine, neither touching the field.
    #[test]
    fn with_no_field_focused_the_edit_is_the_machines() {
        let mut h = window();
        h.run();
        h.state_mut().0.screen_said.1 = "READY".into();
        assert_eq!(choose(&mut h, Command::Copy).as_deref(), Some("READY"));
        choose(&mut h, Command::Paste);
        assert_eq!(h.state().1, "", "the field was not focused");
        let said = h.state().0.status.as_ref().map(|s| s.text.clone());
        assert!(said.as_ref().is_some_and(|s| s.contains("typ")), "{said:?}");
        h.state().0.session.shutdown();
    }

    /// An empty clipboard says so rather than pasting nothing.
    #[test]
    fn an_empty_clipboard_says_so() {
        let mut h = window();
        h.state_mut().0.clipboard = || None;
        h.run();
        choose(&mut h, Command::Paste);
        let said = h.state().0.status.as_ref().map(|s| s.text.clone());
        assert!(
            said.as_ref().is_some_and(|s| s.contains("clipboard")),
            "{said:?}"
        );
        h.state().0.session.shutdown();
    }

    /// An edit for another window waits for that window's pass, and the main window's pass does
    /// not take it.
    #[test]
    fn an_edit_for_another_window_waits_for_it() {
        let ctx = egui::Context::default();
        let mut app = crate::testkit::app(
            trs80_core::MachineConfig::base_16k(),
            trs80_host::Speed::Paused,
        );
        let editor = crate::editor::viewport_id();
        app.pending_edit = Some(Pending {
            viewport: editor,
            edit: Command::Copy,
            text: None,
        });
        app.take_edit(&ctx, egui::ViewportId::ROOT);
        assert!(
            app.pending_edit.is_some(),
            "the main window took the editor's edit"
        );
        app.take_edit(&ctx, editor);
        assert!(app.pending_edit.is_none());
        app.session.shutdown();
    }
}
