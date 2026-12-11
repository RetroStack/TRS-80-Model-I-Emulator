//! The value tip: what a register, a label or an address under the pointer holds, worked out from the
//! stopped machine and shown once the pointer has rested.

use super::*;

/// The value tip over the source: the last one worked out, and since when the pointer has rested
/// on its word.
#[derive(Default)]
pub(super) struct Hover {
    /// The tip, the text it was worked out for, and when — so a word is asked about once, rather
    /// than on every frame the pointer rests on it.
    pub(super) last: Option<(u64, f64, trs80_agent::inspect::Tip)>,
    /// When the pointer came to rest on the tip's word, in this window's time.
    pub(super) since: f64,
    /// Whether the word was clicked, which shows the tip at once.
    pub(super) pinned: bool,
    /// Where the text was last drawn, so a test can point at a character.
    #[cfg(test)]
    pub(super) drawn: Option<(egui::Pos2, Arc<egui::Galley>)>,
}

/// While the machine runs, how long a tip's values stand before they are read again.
pub(super) const TIP_FRESH: f64 = 0.25;

/// What a register, an address or a label under the pointer holds, as a tip over the word.
///
/// After the usual tooltip delay when the pointer rests on the word, and at once when it is
/// clicked — the caret still moves, as a click always has. egui's own tooltips refuse to show
/// straight after a click, which is why this is a popup anchored to the word.
#[allow(clippy::too_many_arguments)]
pub(super) fn value_tip(
    ui: &egui::Ui,
    out: &egui::widgets::text_edit::TextEditOutput,
    text: &str,
    hover: &mut Hover,
    built: Option<&trs80_agent::asm::Built>,
    stale: bool,
    session: &trs80_host::Session,
    view: &MachineView,
) {
    #[cfg(test)]
    {
        hover.drawn = Some((out.galley_pos, out.galley.clone()));
    }
    let now = ui.input(|i| i.time);
    let Some(at) = out
        .response
        .hover_pos()
        .and_then(|p| byte_under(out, text, p))
    else {
        hover.last = None;
        hover.pinned = false;
        return;
    };
    let key = hash(text.as_bytes());
    let reuse = hover.last.as_ref().is_some_and(|(k, made, tip)| {
        *k == key
            && (tip.start..tip.start + tip.len).contains(&at)
            && (view.paused || now - made < TIP_FRESH)
    });
    if !reuse {
        let Some(tip) = work_out(text, at, built, stale, session, view) else {
            hover.last = None;
            hover.pinned = false;
            return;
        };
        let same_word = hover
            .last
            .as_ref()
            .is_some_and(|(_, _, old)| old.start == tip.start);
        if !same_word {
            hover.since = now;
            hover.pinned = false;
        }
        hover.last = Some((key, now, tip));
    }
    if out.response.clicked() {
        hover.pinned = true;
    }
    let Some((_, _, tip)) = &hover.last else {
        return;
    };
    let rested = now - hover.since >= f64::from(ui.style().interaction.tooltip_delay);
    if !(hover.pinned || rested) {
        return;
    }
    let first = text[..tip.start].chars().count();
    let last = first + text[tip.start..tip.start + tip.len].chars().count();
    let word = out
        .galley
        .pos_from_cursor(egui::text::CCursor::new(first))
        .union(out.galley.pos_from_cursor(egui::text::CCursor::new(last)))
        .translate(out.galley_pos.to_vec2());
    egui::Popup::new(
        ui.id().with("value-tip"),
        ui.ctx().clone(),
        word,
        ui.layer_id(),
    )
    .kind(egui::PopupKind::Tooltip)
    .gap(4.0)
    .show(|ui| ui.label(egui::RichText::new(&tip.text).monospace()));
}

/// The tip for the byte at `at`, read from the machine only when it needs memory.
///
/// A dry run first, here: most words hold nothing, and a register needs nothing but the published
/// view. Only a tip that reads memory goes to the machine thread, once, for the real bytes.
pub(super) fn work_out(
    text: &str,
    at: usize,
    built: Option<&trs80_agent::asm::Built>,
    stale: bool,
    session: &trs80_host::Session,
    view: &MachineView,
) -> Option<trs80_agent::inspect::Tip> {
    use trs80_agent::inspect;
    let names = built.map(inspect::Names::of).unwrap_or_default();
    let (regs, ram_top) = (view.regs, view.config.ram.top());
    let peeked = std::cell::Cell::new(false);
    let dry = inspect::at(text, at, &names, stale, &regs, ram_top, |_| {
        peeked.set(true);
        0
    })?;
    if !peeked.get() {
        return Some(dry);
    }
    let source = text.to_owned();
    session.with(move |c| {
        inspect::at(&source, at, &names, stale, &regs, ram_top, |a| {
            c.machine.peek(a)
        })
    })
}

/// The byte offset of the character under `pointer`, if it is over one.
///
/// Not `cursor_from_pos` alone: that answers the nearest gap *between* characters, so over the
/// right half of a letter it names the one after it, and past the end of a line it names the end.
/// This asks whose box the pointer is in.
pub(super) fn byte_under(
    out: &egui::widgets::text_edit::TextEditOutput,
    text: &str,
    pointer: egui::Pos2,
) -> Option<usize> {
    let rel = pointer - out.galley_pos;
    let galley = &out.galley;
    let gap = galley.cursor_from_pos(rel);
    let index = if rel.x < galley.pos_from_cursor(gap).min.x {
        gap.index.checked_sub(1)?
    } else {
        gap.index
    };
    let left = galley.pos_from_cursor(egui::text::CCursor::new(index));
    let right = galley.pos_from_cursor(egui::text::CCursor::new(index + 1));
    let inside =
        rel.x >= left.min.x && rel.x < right.min.x && rel.y >= left.min.y && rel.y < left.max.y;
    if !inside {
        return None;
    }
    text.char_indices().nth(index).map(|(b, _)| b)
}
