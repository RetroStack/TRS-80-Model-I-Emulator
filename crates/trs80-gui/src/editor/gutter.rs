//! The gutter: line numbers that follow the view, the breakpoint dots beside them, and where each
//! line assembled to.

use super::*;

/// Room for the breakpoint dot, five digits and a four-digit address, which covers every
/// source anyone has.
pub(super) const GUTTER: f32 = 96.0;

/// The breakpoint dot's radius.
pub(super) const DOT_R: f32 = 4.0;

/// Where the gutter draws, from its left edge.
#[derive(Clone, Copy, Debug)]
pub(super) struct GutterColumns {
    /// The breakpoint dot's centre.
    pub(super) dot: f32,
    /// The right edge of the line number.
    pub(super) number: f32,
    /// The right edge of the address.
    pub(super) address: f32,
}

/// The gutter's columns for a monospace digit `digit` wide and an address digit `small` wide.
/// The dot has a lane of its own, left of the numbers: drawn at +10 with the numbers ending at
/// +34, it covered the first digit of every line from 100 on, and a five-digit number ran out
/// of the gutter altogether.
pub(super) fn gutter_columns(digit: f32, small: f32) -> GutterColumns {
    let dot = 8.0;
    let number = dot + DOT_R + 4.0 + 5.0 * digit;
    GutterColumns {
        dot,
        number,
        address: number + 6.0 + 4.0 * small,
    }
}

/// Where the numbers are drawn: the gutter's column, and the viewport's rows.
///
/// The two rectangles come from different places and only one of them is right for each axis.
/// `column` is what was reserved beside the text, and it is the authority on *x*. It is not the
/// authority on *y*: it was allocated inside the scroll area with the height that was available
/// at the time, so it is one viewport tall and anchored to the top of the document, and it
/// scrolls away with the content. `view` — the scroll area's clip rectangle — is the part of the
/// document actually on screen, in the same coordinates the galley reports, so it is the
/// authority on *y*.
///
/// Getting this wrong is what made the numbers appear only on the first screenful and then
/// vanish as soon as anything scrolled: every row below the first viewport was culled against a
/// band that had scrolled off the top.
pub(super) fn gutter_band(column: egui::Rect, view: egui::Rect) -> egui::Rect {
    egui::Rect::from_x_y_ranges(column.x_range(), view.y_range())
}

/// Line numbers, pinned to the rows the galley actually laid out.
///
/// Taken from the galley rather than counted from the top, so a row that is not `FONT` points
/// tall — anything the font substitutes into, at any scale — still gets its number beside it
/// rather than slowly drifting away from it.
///
/// Only the rows on screen are drawn, which is what keeps a 2,644-line file costing a screenful:
/// the cull is against the viewport, not the document.
pub(super) fn paint_gutter(
    ui: &egui::Ui,
    rect: egui::Rect,
    out: &egui::widgets::text_edit::TextEditOutput,
    marks: &Marks,
) -> Option<u32> {
    let band = gutter_band(rect, ui.clip_rect());
    if band.height() <= 0.0 {
        return None;
    }
    let painter = ui.painter().with_clip_rect(band);
    let dim = ui.visuals().weak_text_color();
    let font = egui::FontId::monospace(FONT);
    // A hair smaller, because a four-digit address next to a five-digit line number in the same
    // size reads as one eight-digit number.
    let small = egui::FontId::monospace(FONT - 2.0);
    let cols = ui.fonts(|f| gutter_columns(f.glyph_width(&font, '0'), f.glyph_width(&small, '0')));
    let mut clicked = None;
    for (n, row) in out.galley.rows.iter().enumerate() {
        let line = n as u32 + 1;
        let y = out.galley_pos.y + row.min_y() + row.height() / 2.0;
        if y < band.top() - FONT || y > band.bottom() + FONT {
            continue;
        }
        painter.text(
            egui::pos2(band.left() + cols.number, y),
            egui::Align2::RIGHT_CENTER,
            line.to_string(),
            font.clone(),
            dim,
        );
        // The address this line assembled to, in the part of the gutter its own documented width
        // has always left room for and nothing has ever drawn in.
        if let Some(at) = marks.addr_of(line) {
            painter.text(
                egui::pos2(band.left() + cols.address, y),
                egui::Align2::RIGHT_CENTER,
                format!("{at:04X}"),
                small.clone(),
                marks.address_colour(ui),
            );
        }
        if marks.broken(line) {
            painter.circle_filled(
                egui::pos2(band.left() + cols.dot, y),
                DOT_R,
                marks.dot_colour(ui),
            );
        }
        // The click, resolved against the row the pointer is actually over rather than by
        // dividing by the font size: a row that the font substituted into is not `FONT` tall.
        //
        // Anywhere across the gutter's width. The first version only took the leftmost 24 points,
        // which is left of where the numbers are drawn — so clicking a number, the one place anybody
        // would click, did nothing.
        let over = |at: egui::Pos2| {
            band.x_range().contains(at.x)
                && at.y >= out.galley_pos.y + row.min_y()
                && at.y < out.galley_pos.y + row.max_y()
        };
        if marks.pointer.is_some_and(over) {
            clicked = Some(line);
        }
        // Where a dot would go, shown faintly under the pointer before anything is clicked.
        if !marks.broken(line) && marks.hover.is_some_and(over) {
            painter.circle_stroke(
                egui::pos2(band.left() + cols.dot, y),
                DOT_R,
                egui::Stroke::new(1.0_f32, dim),
            );
        }
    }
    clicked
}

/// What the gutter has to draw beyond the line numbers, and where the pointer is.
///
/// A borrowed bundle rather than four more arguments, and it keeps `paint_gutter` free of any
/// opinion about what a breakpoint is.
pub(super) struct Marks<'a> {
    pub(super) breaks: &'a trs80_agent::asm::SourceBreaks,
    /// Where a click landed this frame, if one did.
    pub(super) pointer: Option<egui::Pos2>,
    /// Where the pointer is resting, for the faint mark that shows a click would land there.
    pub(super) hover: Option<egui::Pos2>,
}

impl Marks<'_> {
    pub(super) fn addr_of(&self, line: u32) -> Option<u16> {
        // Only a line that emitted something shows an address of its own. A comment shows nothing,
        // rather than the address of the instruction below it, which would read as a lie.
        self.breaks
            .map()
            .addr_of_line(line)
            .filter(|(landed, _)| *landed == line)
            .map(|(_, at)| at)
    }

    pub(super) fn broken(&self, line: u32) -> bool {
        self.breaks.contains(line)
    }

    /// Dim when the marks cannot be trusted, which is the honest way to show a stale map: the
    /// breakpoints are still real, but the lines they are drawn beside may have moved.
    pub(super) fn dot_colour(&self, ui: &egui::Ui) -> egui::Color32 {
        match self.breaks.state() {
            trs80_agent::asm::MapState::Live => WARN,
            _ => ui.visuals().weak_text_color(),
        }
    }

    pub(super) fn address_colour(&self, ui: &egui::Ui) -> egui::Color32 {
        ui.visuals().weak_text_color()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The breakpoint dot has a lane of its own left of a five-digit line number, and the
    /// numbers and addresses fit the gutter. The dot was drawn at +10, over the first digit of
    /// every line from 100 on.
    #[test]
    fn the_breakpoint_dot_clears_a_five_digit_line_number() {
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |_| {});
        let width = |size: f32| ctx.fonts(|f| f.glyph_width(&egui::FontId::monospace(size), '0'));
        let (digit, small) = (width(FONT), width(FONT - 2.0));
        let at = gutter_columns(digit, small);
        assert!(
            at.dot + DOT_R < at.number - 5.0 * digit,
            "{at:?}, digit {digit}"
        );
        assert!(
            at.number < at.address - 4.0 * small,
            "{at:?}, digit {small}"
        );
        assert!(at.address <= GUTTER, "{at:?}");
    }

    /// The numbers follow the viewport, not the column that was reserved for them.
    ///
    /// The regression this pins: the gutter's rectangle is allocated inside the scroll area, so
    /// it is one viewport tall and anchored to the top of the *document*. Once anything scrolled,
    /// that rectangle sat above the screen, every row was culled against it, and the line numbers
    /// simply stopped — they were only ever visible on the first screenful.
    #[test]
    fn the_numbers_follow_the_viewport_and_not_the_column() {
        // A document scrolled a long way down: the column still starts at y = 0, the viewport
        // is showing rows around y = 4000.
        let column = egui::Rect::from_min_size(egui::pos2(10.0, 0.0), egui::vec2(GUTTER, 480.0));
        let view = egui::Rect::from_min_size(egui::pos2(10.0, 4000.0), egui::vec2(900.0, 480.0));
        let band = gutter_band(column, view);

        // x from the column, y from the viewport.
        assert_eq!(band.left(), column.left(), "the column decides x");
        assert_eq!(band.right(), column.right(), "the column decides the width");
        assert_eq!(band.top(), view.top(), "the viewport decides y");
        assert_eq!(
            band.bottom(),
            view.bottom(),
            "the viewport decides the height"
        );

        // And the rows on screen are inside it, which is what was broken: a row at y = 4200 is
        // visible, and against the column alone it was not.
        assert!(
            band.y_range().contains(4200.0),
            "a visible row must be in the band"
        );
        assert!(
            !column.y_range().contains(4200.0),
            "the column alone would have culled it"
        );
    }

    /// An unscrolled editor still numbers its first row.
    #[test]
    fn the_first_row_is_numbered_before_anything_scrolls() {
        let column = egui::Rect::from_min_size(egui::pos2(10.0, 30.0), egui::vec2(GUTTER, 480.0));
        let band = gutter_band(column, column);
        assert!(band.y_range().contains(30.0 + FONT / 2.0));
    }
}
