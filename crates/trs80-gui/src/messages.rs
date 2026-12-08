//! The window's recent messages: every status the bar has shown, kept so that one which has
//! gone from the bar can still be read in full and copied into a report.
//!
//! The bar has one slot, cut to the room the lamps leave, and a success leaves it after a few
//! seconds. A restore warning or a disk error was gone before it could be copied, and a second
//! message replaced the first without a trace.

use crate::{App, Severity, Status};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How many messages are kept. Enough for a session's worth of trouble, few enough to read.
const KEPT: usize = 50;

/// The messages, oldest first, and whether their window is open.
#[derive(Default)]
pub(crate) struct Messages {
    kept: VecDeque<Status>,
    pub(crate) open: bool,
}

impl Messages {
    /// Keep one, letting the oldest go once there are [`KEPT`].
    pub(crate) fn push(&mut self, status: Status) {
        if self.kept.len() == KEPT {
            self.kept.pop_front();
        }
        self.kept.push_back(status);
    }

    /// Oldest first. The window reads them newest first, from inside this module.
    #[cfg(test)]
    pub(crate) fn iter(&self) -> impl DoubleEndedIterator<Item = &Status> {
        self.kept.iter()
    }

    /// Every message as plain text, newest first, each saying how long ago it was.
    pub(crate) fn text(&self, now: Instant) -> String {
        self.kept
            .iter()
            .rev()
            .map(|s| {
                format!(
                    "{} ({})",
                    worded(s),
                    ago(now.saturating_duration_since(s.at))
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// A message with its level in words, as the bar says a failure: colour alone is not read by
/// everyone, and is lost on the clipboard.
fn worded(s: &Status) -> String {
    match s.level {
        Severity::Ok => s.text.clone(),
        Severity::Warn => format!("Warning: {}", s.text),
        Severity::Fail => format!("Error: {}", s.text),
    }
}

/// How long ago, in the largest unit that is at least one.
fn ago(d: Duration) -> String {
    match d.as_secs() {
        0 => "just now".into(),
        s @ 1..60 => format!("{s} s ago"),
        s @ 60..3600 => format!("{} min ago", s / 60),
        s => format!("{} h ago", s / 3600),
    }
}

impl App {
    /// Open the recent messages. The newest is there in full, so a failure held on the bar
    /// until it was read can go.
    pub(crate) fn open_messages(&mut self) {
        self.messages.open = true;
        if self.status.as_ref().is_some_and(Status::failed) {
            self.status = None;
        }
    }

    /// The Recent messages window: newest first, each in its colour and in words, with Copy.
    pub(crate) fn messages_window(&mut self, ctx: &egui::Context) {
        let mut open = self.messages.open;
        let now = Instant::now();
        egui::Window::new("Recent messages")
            .open(&mut open)
            .default_width(460.0)
            .show(ctx, |ui| {
                if self.messages.kept.is_empty() {
                    ui.label("Nothing has been said yet.");
                    return;
                }
                if ui
                    .button("Copy")
                    .on_hover_text("copy every message, for a bug report")
                    .clicked()
                {
                    ui.ctx().copy_text(self.messages.text(now));
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        for s in self.messages.kept.iter().rev() {
                            let text = egui::RichText::new(worded(s));
                            let text = match s.level {
                                Severity::Fail => text.color(crate::theme::error(ui.visuals())),
                                Severity::Warn => text.color(crate::theme::warn(ui.visuals())),
                                Severity::Ok => text,
                            };
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    egui::RichText::new(ago(now.saturating_duration_since(s.at)))
                                        .color(crate::theme::secondary(ui.visuals())),
                                );
                                ui.label(text);
                            });
                        }
                    });
            });
        self.messages.open = open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(text: &str, level: Severity, at: Instant) -> Status {
        Status {
            text: text.into(),
            level,
            at,
        }
    }

    /// Only the newest [`KEPT`] are kept, oldest first.
    #[test]
    fn the_oldest_message_goes_once_the_list_is_full() {
        let now = Instant::now();
        let mut m = Messages::default();
        for n in 0..KEPT + 2 {
            m.push(status(&format!("m{n}"), Severity::Ok, now));
        }
        let texts: Vec<&str> = m.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(texts.len(), KEPT);
        assert_eq!(texts[0], "m2");
        assert_eq!(texts[KEPT - 1], format!("m{}", KEPT + 1));
    }

    /// The copied text is newest first, with each level in words and its age.
    #[test]
    fn copied_messages_say_their_level_and_age() {
        let now = Instant::now();
        let mut m = Messages::default();
        m.push(status("restored with changed disks", Severity::Warn, now));
        m.push(status("could not read game.cas", Severity::Fail, now));
        let later = now + Duration::from_secs(90);
        assert_eq!(
            m.text(later),
            "Error: could not read game.cas (1 min ago)\n\
             Warning: restored with changed disks (1 min ago)"
        );
    }
}
