//! Places in the source: a problem's span found in the text, and moving the caret or the view to a line,
//! once per stop.

use super::*;

/// A place in the text, as a problem describes it.
#[derive(Clone, Copy)]
pub(super) struct Spot {
    /// 1-based, as `Problem::line` is.
    pub(super) line: u32,
    /// A 0-based byte offset into that line, or `None` for the whole line.
    pub(super) col: Option<u32>,
    pub(super) len: u32,
}

/// Where a problem's spot is in the text, as a character index and a character count.
///
/// Characters and not bytes, because that is what a `CCursor` counts, while a problem's column
/// is a byte offset into its line — the assembler works in bytes. A comment with an accented
/// letter in it above the error is enough to make the difference show, and it would put the
/// caret a character to the left of where it belongs for the rest of the file.
pub(super) fn locate_in(text: &str, spot: Spot) -> Option<(usize, usize)> {
    let mut at = 0usize;
    for (n, line) in text.split_inclusive('\n').enumerate() {
        if n as u32 + 1 == spot.line {
            let bare = line.trim_end_matches(['\n', '\r']);
            let from = (spot.col.unwrap_or(0) as usize).min(bare.len());
            // Zero length means "no better idea than the rest of the line", which is also what
            // every problem with no column carries.
            let to = match spot.len {
                0 => bare.len(),
                n => (from + n as usize).min(bare.len()),
            };
            // Byte offsets have to land on character boundaries before they can be counted.
            let from = floor_char(bare, from);
            let to = floor_char(bare, to.max(from));
            return Some((
                text[..at].chars().count() + bare[..from].chars().count(),
                bare[from..to].chars().count(),
            ));
        }
        at += line.len();
    }
    None
}

/// The nearest character boundary at or before `byte`.
///
/// A column the assembler reported is always on one. A `len` added to it might not be, if the
/// token it measured ends inside a multi-byte character — and slicing a `str` there panics.
pub(super) fn floor_char(s: &str, byte: usize) -> usize {
    let mut at = byte.min(s.len());
    while at > 0 && !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// Put the caret on a problem, select what it covers, and scroll it into view.
///
/// Setting the cursor is not enough on its own: `TextEditState` moves the caret but the scroll
/// area has no idea anything happened, so on a long file the selection lands somewhere off
/// screen and the window looks like it ignored the click. `scroll_to_rect` is the other half.
pub(super) fn go_to(
    ui: &egui::Ui,
    out: &egui::widgets::text_edit::TextEditOutput,
    from: usize,
    len: usize,
) {
    use egui::text::CCursor;
    let (a, b) = (CCursor::new(from), CCursor::new(from + len));
    let mut state = out.state.clone();
    // Selected rather than merely pointed at, so the offending token is visible as well as
    // reachable — a bare caret in a wall of monospace is easy to lose.
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::two(a, b)));
    state.store(ui.ctx(), out.response.id);
    out.response.request_focus();

    let at = out
        .galley
        .pos_from_cursor(a)
        .translate(out.galley_pos.to_vec2());
    let to = out
        .galley
        .pos_from_cursor(b)
        .translate(out.galley_pos.to_vec2());
    ui.scroll_to_rect(at.union(to), Some(egui::Align::Center));
}

/// The line to scroll to now, if `now` is a stop the view has not followed yet.
///
/// Each stop once: a repaint of the same stop answers nothing, so somebody can scroll away and read
/// while the machine waits. A stop with no line in this source is still *seen* — the view stays
/// where it is, and the strip says why.
pub(super) fn follow(seen: &mut Option<Rest>, now: Option<Rest>, line: Option<u32>) -> Option<u32> {
    if *seen == now {
        return None;
    }
    *seen = now;
    line
}

/// Scroll a line into view without taking the keyboard or moving the caret.
///
/// [`go_to`] is the other half of this pair and does both, which is right for a click on a problem:
/// the caret should follow, because you are about to type there. A stop at a breakpoint is not a
/// click — it happens while you are watching the machine — and stealing focus would make the machine
/// deaf at exactly the moment it stopped.
pub(super) fn show_line(ui: &egui::Ui, out: &egui::widgets::text_edit::TextEditOutput, line: u32) {
    let Some(row) = out.galley.rows.get(line as usize - 1) else {
        return;
    };
    let at = egui::Rect::from_min_size(
        egui::pos2(out.galley_pos.x, out.galley_pos.y + row.min_y()),
        egui::vec2(8.0, row.height()),
    );
    ui.scroll_to_rect(at, Some(egui::Align::Center));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each stop is followed once: a repaint of the same stop leaves the view alone, and a second
    /// hit at the same address — or a second Load onto the same entry — is a new stop.
    #[test]
    fn each_stop_is_followed_once_even_at_the_same_address() {
        let first = Rest {
            loads: 1,
            pc: 0x7D00,
            cycles: 100,
        };
        let mut seen = None;
        assert_eq!(
            follow(&mut seen, Some(first), Some(2)),
            Some(2),
            "a new stop"
        );
        assert_eq!(
            follow(&mut seen, Some(first), Some(2)),
            None,
            "the same stop, painted again, must not pull the view back"
        );
        let again = Rest {
            cycles: 250,
            ..first
        };
        assert_eq!(
            follow(&mut seen, Some(again), Some(2)),
            Some(2),
            "the same breakpoint, hit again after running"
        );
        let reloaded = Rest { loads: 2, ..again };
        assert_eq!(
            follow(&mut seen, Some(reloaded), Some(2)),
            Some(2),
            "a second Load onto the entry it was already on"
        );
        assert_eq!(
            follow(&mut seen, None, None),
            None,
            "running follows nothing"
        );
        let away = Rest {
            pc: 0x0049,
            cycles: 400,
            ..reloaded
        };
        assert_eq!(
            follow(&mut seen, Some(away), None),
            None,
            "a stop with no line here leaves the view where it is"
        );
        assert_eq!(seen, Some(away), "but counts as seen");
    }

    /// The caret lands on the offending token, counted in characters rather than bytes.
    ///
    /// A problem's column is a byte offset — the assembler works in bytes — while a `CCursor`
    /// counts characters. One accented letter in a comment above the error is enough to show
    /// the difference, and it would shift the caret for the whole rest of the file.
    #[test]
    fn a_problem_points_at_its_token_even_past_a_multibyte_character() {
        let text = "; caf\u{e9} and more\n\tLD\tA,FOO\n";
        let spot = Spot {
            line: 2,
            col: Some(6),
            len: 3,
        };
        let (from, len) = locate_in(text, spot).expect("line 2 exists");
        let picked: String = text.chars().skip(from).take(len).collect();
        assert_eq!(picked, "FOO", "byte {from} for {len}");
    }

    /// A problem with no column selects the whole line, since that is all it knows.
    #[test]
    fn a_problem_with_no_column_covers_its_line() {
        let text = "\tRET\n\tLD\tHL,FOO+FOO\n";
        let (from, len) = locate_in(
            text,
            Spot {
                line: 2,
                col: None,
                len: 0,
            },
        )
        .expect("line 2 exists");
        let picked: String = text.chars().skip(from).take(len).collect();
        assert_eq!(picked, "\tLD\tHL,FOO+FOO");
    }

    /// A byte offset that lands inside a multi-byte character is walked back rather than
    /// panicking, which is what slicing a `str` there would do.
    #[test]
    fn a_column_inside_a_character_does_not_panic() {
        let text = "\tDEFM\t\"caf\u{e9}\"\n";
        // 10 is the second byte of the two-byte 'é'.
        let (from, len) = locate_in(
            text,
            Spot {
                line: 1,
                col: Some(10),
                len: 1,
            },
        )
        .expect("line 1 exists");
        let _ = text.chars().skip(from).take(len).collect::<String>();
    }
}
