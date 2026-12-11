//! The keyboard, as the window hears it: the function keys that drive the emulator, and every
//! other key turned into the machine's matrix, held as long as a person holds it.
//!
//! Moved out of `lib.rs` as it was, so the keys the emulator keeps and the keys the machine is
//! given sit together.

use crate::keymap::{self, KeyMode};
use crate::{editor, shortcuts, speed_said, App};
use trs80_core::{InputKind, InputSource, Key, TypingTiming};
use trs80_host::{MachineView, Speed};

/// The function keys the emulator keeps for itself, which the machine is never given: what
/// [`App::hotkeys`] acts on. F11 is left to the window manager, and no key of the machine's.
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

impl App {
    /// Translate this frame's input events into matrix transitions.
    ///
    /// Key state is posted as it happens rather than synthesised with the typing
    /// timings: a person really is holding the key down, and the ROM's debounce sees
    /// exactly that.
    pub(crate) fn handle_input(&mut self, ctx: &egui::Context, view: &MachineView) {
        let lowercase = view.config.lowercase_mod;
        let to_widget = ctx.wants_keyboard_input();
        let events = ctx.input(|i| i.events.clone());
        for text in pasted(&events, to_widget) {
            self.paste_into_machine(&text);
        }
        let shift = ctx.input(|i| i.modifiers.shift);
        let posts = keyboard_posts(
            &events,
            self.key_mode,
            lowercase,
            to_widget,
            &mut self.held,
            shift,
        );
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

    pub(crate) fn hotkeys(&mut self, ctx: &egui::Context, view: &MachineView) {
        // Consumed, so nothing after this sees them.
        for s in &shortcuts::SHORTCUTS {
            if !s.window.includes(shortcuts::Window::Main) {
                continue;
            }
            let keys = s.keys(shortcuts::MAC);
            if ctx.input_mut(|i| i.consume_shortcut(&keys)) {
                self.shortcut(s.command, view, ctx);
            }
        }
        let pressed = |k: egui::Key| ctx.input(|i| i.key_pressed(k));
        for (key, speed) in [
            (egui::Key::F1, Speed::Ratio(0.25)),
            (egui::Key::F2, Speed::AUTHENTIC),
            (egui::Key::F3, Speed::Ratio(4.0)),
            (egui::Key::F4, Speed::Unthrottled),
        ] {
            if pressed(key) {
                self.speed_to(speed, speed_said(speed));
            }
        }
        if pressed(egui::Key::F5) {
            self.session.reset(false);
            self.say("RESET button (warm start)");
        }
        if pressed(egui::Key::F8) {
            self.library_window.show_media = !self.library_window.show_media;
        }
        if pressed(egui::Key::F9) {
            self.show_debugger = !self.show_debugger;
        }
        if pressed(egui::Key::F10) {
            self.show_setup = !self.show_setup;
        }
        // F11 is the window manager's on most desktops, so the editor takes F12 — the only
        // function key this window had left.
        // Shift+F12 goes straight to the chat, which was the assembler's sixth tab and found
        // only by looking.
        if pressed(egui::Key::F12) {
            if ctx.input(|i| i.modifiers.shift) {
                self.show_editor = true;
                self.editor.pane = editor::Pane::Chat;
                self.editor.panel_open = true;
            } else {
                self.show_editor = !self.show_editor;
            }
        }
        // Quick save and quick restore, which is the whole point of a slot. The name is
        // whatever the Program tab's field says, so the keys and the buttons act on the
        // same thing.
        let slot = self.program.slot_name.trim().to_string();
        if !slot.is_empty() {
            if pressed(egui::Key::F6) {
                self.save_slot(&slot);
            }
            if pressed(egui::Key::F7) {
                self.load_slot_undoably(&slot);
            }
        } else if pressed(egui::Key::F6) || pressed(egui::Key::F7) {
            // They did nothing, silently.
            self.fail(crate::text::NAME_A_SLOT);
        }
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

    /// Every function key `hotkeys` acts on is in the list the machine is never given: one left
    /// off would also be typed into BASIC. The list was kept by hand beside the keys it had to
    /// match, with nothing tying the two together.
    #[test]
    fn every_function_key_the_emulator_keeps_is_held_back_from_the_machine() {
        let source = include_str!("input.rs");
        let from = source.find("pub(crate) fn hotkeys(").expect("hotkeys");
        let to = from + source[from..].find("\n    }\n").expect("its end");
        let mut acted = Vec::new();
        for (at, _) in source[from..to].match_indices("egui::Key::F") {
            let name: String = source[from + at + "egui::Key::".len()..]
                .chars()
                .take_while(char::is_ascii_alphanumeric)
                .collect();
            acted.push(name);
        }
        assert!(acted.len() >= 11, "{acted:?}");
        let kept: Vec<String> = FUNCTION_KEYS.iter().map(|k| format!("{k:?}")).collect();
        for name in &acted {
            assert!(
                kept.contains(name),
                "{name} drives the emulator and reaches the machine"
            );
        }
        for f in [
            "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F12",
        ] {
            assert!(kept.iter().any(|k| k == f), "{f}");
        }
    }
}
