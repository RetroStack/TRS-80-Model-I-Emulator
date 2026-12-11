//! The conversation as the window draws it: each turn under whose it is, what the fonts cannot draw
//! swapped for ASCII, and the whole of it as text to copy.

use super::*;

/// The conversation, newest at the bottom, staying there as it grows.
pub(super) fn transcript(ui: &mut egui::Ui, tab: &mut ChatTab) {
    let busy = tab.chat.as_ref().is_some_and(Chat::busy);
    let askers = tab.askers.clone();
    let asked_at = tab.asked_at;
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
            // Whose each turn is: "You" over a question, and who it went to over the first of
            // the answer's rows. Nothing said who had said what.
            let (mut asked, mut answering) = (0usize, false);
            for (at, row) in rows.iter().enumerate() {
                match row {
                    Row::You(_) => {
                        speaker(ui, "You");
                        asked += 1;
                        answering = true;
                    }
                    Row::Prose(_) | Row::Code(_) | Row::Tool(_) if answering => {
                        answering = false;
                        if let Some(who) = askers.get(asked - 1) {
                            speaker(ui, who);
                        }
                    }
                    _ => {}
                }
                draw_row(ui, at, row);
            }
            if busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak(working(asked_at.map(|t| t.elapsed())));
                });
            }
        });
}

/// The conversation as text, for a bug report: a question as `you:`, a call as `> `, a note as
/// `note:` and a failure as `error:`, the model's prose and code as they are.
pub(crate) fn as_text(rows: &[Row]) -> String {
    let mut out = String::new();
    for row in rows {
        let line = match row {
            Row::You(t) => format!("you: {t}"),
            Row::Prose(t) | Row::Code(t) => t.clone(),
            Row::Tool(t) => format!("> {t}"),
            Row::Note(t) => format!("note: {t}"),
            Row::Error(t) => format!("error: {t}"),
        };
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// What the chat says while the model works: "working", and how long once it is a second or
/// more. "working" alone could not tell a slow answer from one that had stopped coming.
pub(crate) fn working(elapsed: Option<std::time::Duration>) -> String {
    match elapsed.map(|d| d.as_secs()) {
        Some(secs) if secs >= 1 => format!("working, {secs} s"),
        _ => "working".to_string(),
    }
}

/// The caption over a turn, saying whose it is.
pub(super) fn speaker(ui: &mut egui::Ui, who: &str) {
    ui.label(egui::RichText::new(who).small().strong());
}

pub(super) fn draw_row(ui: &mut egui::Ui, at: usize, row: &Row) {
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
            ui.colored_label(crate::theme::warn(ui.visuals()), text);
        }
    }
}

/// A row with every character its font cannot draw swapped for one it can.
pub(super) fn drawable_row(ctx: &egui::Context, row: &Row) -> Row {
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
pub(super) fn drawable(ctx: &egui::Context, font: &egui::FontId, text: &str) -> String {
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
pub(super) fn stand_in(c: char) -> &'static str {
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

    /// The conversation copies as text, each row saying what it is, so a failure can go into a
    /// bug report: nothing could copy it, and Clear threw the error rows away.
    #[test]
    fn the_conversation_copies_as_text() {
        let rows = [
            Row::You("why does it hang?".into()),
            Row::Tool("trs80_screen".into()),
            Row::Prose("It waits for a key.".into()),
            Row::Code("\tCALL\t0049h".into()),
            Row::Note("earlier parts were left out".into()),
            Row::Error("No answer came: timed out".into()),
        ];
        assert_eq!(
            as_text(&rows),
            "you: why does it hang?\n> trs80_screen\nIt waits for a key.\n\tCALL\t0049h\n\
             note: earlier parts were left out\nerror: No answer came: timed out\n"
        );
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

    /// While the model works, the chat counts the seconds: "working" alone could not tell a
    /// slow answer from one that had stopped coming.
    #[test]
    fn working_counts_the_seconds() {
        use std::time::Duration;
        assert_eq!(working(None), "working");
        assert_eq!(working(Some(Duration::from_millis(400))), "working");
        assert_eq!(working(Some(Duration::from_secs(12))), "working, 12 s");
    }
}
