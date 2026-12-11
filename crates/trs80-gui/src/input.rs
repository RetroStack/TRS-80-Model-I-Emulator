//! The keyboard, as the window hears it: the function keys that drive the emulator, and every
//! other key turned into the machine's matrix, held as long as a person holds it.
//!
//! Moved out of `lib.rs` as it was, so the keys the emulator keeps and the keys the machine is
//! given sit together.

use crate::keymap::{self, KeyMode};
use crate::App;
use trs80_core::{InputKind, InputSource, Key, TypingTiming};
use trs80_host::MachineView;

/// The function keys the emulator keeps for itself, which the machine is never given: the
/// commands' keys in [`crate::commands`]. F11 is left to the window manager, and no key of the
/// machine's.
pub(crate) const FUNCTION_KEYS: [egui::Key; 11] = [
    egui::Key::F1,
    egui::Key::F2,
    egui::Key::F3,
    egui::Key::F4,
    egui::Key::F5,
    egui::Key::F6,
    egui::Key::F7,
    egui::Key::F8,
    egui::Key::F9,
    egui::Key::F10,
    egui::Key::F12,
];

/// Keep Tab from moving the keyboard off the machine: in the main window, while nothing there
/// has the keyboard, Tab is taken out of the input before egui sees it.
///
/// The machine has no Tab key (`keymap` leaves it out), so in the main window Tab only moves
/// egui's focus, and with the sidebar's panes beside the screen there is always something for it
/// to move to. One press parked the keyboard on a pane's first control: the machine went deaf,
/// and the Space bar BASIC needs pressed the button instead. Once someone has clicked into a
/// field, Tab moves between the fields as usual, and Escape or a click on the screen gives the
/// keyboard back.
///
/// Done here, on the way in, because egui reads Tab as it starts a pass and offers no way to
/// take the move back once a pass has begun. The Settings and assembler windows are left alone.
pub(crate) fn hold_tab(raw: &mut egui::RawInput, focused: bool) {
    if raw.viewport_id == egui::ViewportId::ROOT && !focused {
        raw.events.retain(|e| {
            !matches!(
                e,
                egui::Event::Key {
                    key: egui::Key::Tab,
                    ..
                }
            )
        });
    }
}

impl App {
    /// Translate this frame's input events into matrix transitions.
    ///
    /// Key state is posted as it happens rather than synthesised with the typing
    /// timings: a person really is holding the key down, and the ROM's debounce sees
    /// exactly that.
    pub(crate) fn handle_input(&mut self, ctx: &egui::Context, view: &MachineView) {
        let posts = self.machine_posts(ctx, view);
        if posts.is_empty() {
            return;
        }
        // A tapped character arrives as press-and-release in the same frame, which is
        // shorter than the ROM's debounce window. Schedule those through the machine's
        // input queue at proper timings instead of applying them instantly.
        self.session.post(move |ctx| {
            let now = ctx.machine.cycles();
            let mut t = now;
            let mut i = 0;
            while i < posts.len() {
                let (key, down) = match posts[i] {
                    // In its place in the order, so a key pressed earlier in the same frame
                    // is let go too, rather than pressed after the release.
                    Post::ReleaseAll => {
                        ctx.machine.schedule_input(trs80_core::ScheduledInput {
                            at: t,
                            source: InputSource::Human,
                            kind: InputKind::ReleaseAll,
                        });
                        i += 1;
                        continue;
                    }
                    Post::Key(key, down) => (key, down),
                };
                // A press immediately followed by its own release is a tap.
                let tap =
                    down && matches!(posts.get(i + 1), Some(&Post::Key(k2, false)) if k2 == key);
                if tap {
                    let timing = TypingTiming::FAST;
                    ctx.machine.schedule_input(trs80_core::ScheduledInput {
                        at: t,
                        source: InputSource::Human,
                        kind: InputKind::Key { key, down: true },
                    });
                    ctx.machine.schedule_input(trs80_core::ScheduledInput {
                        at: t + timing.hold,
                        source: InputSource::Human,
                        kind: InputKind::Key { key, down: false },
                    });
                    t += timing.per_char();
                    i += 2;
                } else {
                    ctx.machine.schedule_input(trs80_core::ScheduledInput {
                        at: t,
                        source: InputSource::Human,
                        kind: InputKind::Key { key, down },
                    });
                    i += 1;
                }
            }
        });
    }

    /// What this frame's events ask of the machine's keyboard, with text pasted into it on the
    /// way: what [`App::handle_input`] posts.
    pub(crate) fn machine_posts(&mut self, ctx: &egui::Context, view: &MachineView) -> Vec<Post> {
        let lowercase = view.config.lowercase_mod;
        let to_widget = ctx.wants_keyboard_input();
        let mut events = ctx.input(|i| i.events.clone());
        // Esc closes a menu or a pop-up that was open, and is the pop-up's: it is BREAK too, and
        // closing the File menu sent the machine a BREAK on the way.
        if egui::Popup::is_any_open(ctx) {
            events.retain(|e| {
                !matches!(
                    e,
                    egui::Event::Key {
                        key: egui::Key::Escape,
                        ..
                    }
                )
            });
        }
        for text in pasted(&events, to_widget) {
            self.paste_into_machine(&text);
        }
        // Copy with the machine in front copies its screen: Ctrl-C does it where there is no
        // menu bar to take the key.
        if !to_widget && events.iter().any(|e| matches!(e, egui::Event::Copy)) {
            self.copy_screen_text(ctx);
        }
        let shift = ctx.input(|i| i.modifiers.shift);
        keyboard_posts(
            &events,
            self.key_mode,
            lowercase,
            to_widget,
            &mut self.held,
            shift,
        )
    }

    /// The window's keys: every command's shortcut and function key, from the command table,
    /// consumed so nothing after this sees them.
    pub(crate) fn hotkeys(&mut self, ctx: &egui::Context, view: &MachineView) {
        self.run_keys(ctx, view, crate::commands::Scope::Main);
    }
}

/// The text pasted this frame, for the machine: none while a text field has the keyboard,
/// since the paste is that field's. egui turns Cmd-V or Ctrl-V into one of these, and the
/// window used to drop it.
pub(crate) fn pasted(events: &[egui::Event], to_widget: bool) -> Vec<String> {
    if to_widget {
        return Vec::new();
    }
    events
        .iter()
        .filter_map(|e| match e {
            egui::Event::Paste(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// What one frame's events ask of the machine's keyboard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Post {
    Key(Key, bool),
    /// Let go of every key a person is holding.
    ReleaseAll,
}

/// Translate one frame's events into what the machine's keyboard should do.
///
/// `held` is the keys pressed and not yet released, kept between frames. When focus leaves the
/// window, or moves to a widget here (`to_widget`), they are all let go, once: winit sends no
/// key-up after focus leaves on macOS, nor when a text field takes the keyboard, so a held
/// arrow, Space or Esc stayed down in the matrix until it was pressed again.
pub(crate) fn keyboard_posts(
    events: &[egui::Event],
    mode: KeyMode,
    lowercase: bool,
    to_widget: bool,
    held: &mut std::collections::HashSet<Key>,
    shift: bool,
) -> Vec<Post> {
    use std::collections::HashSet;
    fn let_go(posts: &mut Vec<Post>, held: &mut HashSet<Key>) {
        if !held.is_empty() {
            held.clear();
            posts.push(Post::ReleaseAll);
        }
    }
    fn press(posts: &mut Vec<Post>, held: &mut HashSet<Key>, k: Key, down: bool) {
        if down {
            held.insert(k);
        } else {
            held.remove(&k);
        }
        posts.push(Post::Key(k, down));
    }
    // In positional mode the machine's SHIFT follows the host's, posted only as it changes.
    // Posted before every key, it parted a press from its release in the same frame, so a tap
    // was never scheduled as one; posted before none of the keys without a character,
    // Shift+Left, the ROM's line erase, could not be typed.
    fn follow_shift(posts: &mut Vec<Post>, held: &mut HashSet<Key>, shift: bool) {
        if held.contains(&Key::Shift) != shift {
            press(posts, held, Key::Shift, shift);
        }
    }
    let mut posts = Vec::new();
    // egui hands every widget the same event queue, and a `TextEdit` reads a
    // filtered *copy* of it — so a focused text field does not stop the machine
    // from also receiving what is typed into it. Without this, entering an address
    // in the debugger types that address at the BASIC prompt as well, and Backspace
    // is mapped to `Key::Left`, which is the ROM's destructive backspace.
    //
    // The function keys are not affected: `hotkeys` reads them before this runs, so
    // F10 still closes the panel a field is being typed into.
    if to_widget {
        let_go(&mut posts, held);
        return posts;
    }
    let mut focus_left = false;
    for event in events {
        match event {
            egui::Event::WindowFocused(false) => {
                focus_left = true;
                let_go(&mut posts, held);
            }
            egui::Event::Key {
                key,
                pressed,
                modifiers,
                ..
            } => {
                // With Cmd, Ctrl or Alt held, a key is the window's shortcut, not the
                // machine's: Cmd+Q pressed Q and Cmd+Left the ROM's backspace. Only the
                // press is held back, so a key that went down alone still comes up.
                if *pressed && (modifiers.command || modifiers.ctrl || modifiers.alt) {
                    continue;
                }
                // Function keys drive the emulator, not the machine.
                if FUNCTION_KEYS.contains(key) {
                    continue;
                }
                if let Some(k) = keymap::special(*key) {
                    if mode == KeyMode::Positional {
                        follow_shift(&mut posts, held, modifiers.shift);
                    }
                    press(&mut posts, held, k, *pressed);
                    continue;
                }
                if mode == KeyMode::Positional {
                    if let Some(k) = keymap::positional(*key) {
                        follow_shift(&mut posts, held, modifiers.shift);
                        press(&mut posts, held, k, *pressed);
                    }
                }
            }
            // In symbolic mode the text event is the source of truth, because
            // it already accounts for the host's own layout and modifiers.
            egui::Event::Text(t) if mode == KeyMode::Symbolic => {
                for ch in t.chars() {
                    if let Some((k, shift)) =
                        // The *running* machine's setting, not `pending`, which
                        // is what the user has typed into the settings panel and
                        // has not restarted into yet. Reading it here decoded
                        // live keystrokes against a machine that does not exist.
                        trs80_core::keyboard::ascii_to_key(ch, lowercase)
                    {
                        press(&mut posts, held, Key::Shift, shift);
                        press(&mut posts, held, k, true);
                        press(&mut posts, held, k, false);
                        if shift {
                            press(&mut posts, held, Key::Shift, false);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    // Shift pressed or let go alone sends no key event, only the frame's modifiers.
    if mode == KeyMode::Positional && !focus_left {
        follow_shift(&mut posts, held, shift);
    }
    posts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tab is taken out only in the main window, and only while nothing there has the keyboard.
    #[test]
    fn tab_is_held_only_while_the_machine_has_the_keyboard() {
        let tab = |viewport| egui::RawInput {
            viewport_id: viewport,
            events: vec![
                egui::Event::Key {
                    key: egui::Key::Tab,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Text("a".into()),
            ],
            ..Default::default()
        };
        let mut raw = tab(egui::ViewportId::ROOT);
        hold_tab(&mut raw, false);
        assert_eq!(raw.events, vec![egui::Event::Text("a".into())]);
        let mut raw = tab(egui::ViewportId::ROOT);
        hold_tab(&mut raw, true);
        assert_eq!(
            raw.events.len(),
            2,
            "a field has the keyboard: Tab moves on"
        );
        let mut raw = tab(crate::editor::viewport_id());
        hold_tab(&mut raw, false);
        assert_eq!(raw.events.len(), 2, "another window keeps its Tab");
    }

    /// Every function key a command runs on is in the list the machine is never given: one left
    /// off would also be typed into BASIC. The list was kept by hand beside the keys it had to
    /// match, with nothing tying the two together.
    #[test]
    fn every_function_key_the_emulator_keeps_is_held_back_from_the_machine() {
        use crate::commands::{Command, MAC};
        for command in Command::ALL {
            for keys in command.all_keys(MAC) {
                let name = format!("{:?}", keys.logical_key);
                let function = name.len() > 1
                    && name.starts_with('F')
                    && name[1..].bytes().all(|b| b.is_ascii_digit());
                assert!(
                    !function || FUNCTION_KEYS.contains(&keys.logical_key),
                    "{name} drives {command:?} and reaches the machine"
                );
            }
        }
        let kept: Vec<String> = FUNCTION_KEYS.iter().map(|k| format!("{k:?}")).collect();
        for f in [
            "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F12",
        ] {
            assert!(kept.iter().any(|k| k == f), "{f}");
        }
    }
}
