//! The registers as pills: each name in a rounded, tinted box with its value after it, in the
//! groups the core puts them in — and what the last stop changed, in yellow for a moment.
//!
//! One routine for both places the registers are shown, the editor's Registers tab and the
//! debugger window, so the two cannot come to draw them differently. The groups, the values and
//! which of them changed are all decided in `trs80-core`; this file only lays them out.

use eframe::egui;
use std::time::{Duration, Instant};
use trs80_asm::hl::Kind;
use trs80_core::{Cell, Changes, Registers, FLASH_MS};

/// Room for the longest group title, so every row's first pill starts in the same column.
const TITLE: f32 = 70.0;
/// The readout's text size: a size smaller than the source, as the rest of the panel is.
const FONT: f32 = 12.5;

/// What the last stop changed, and when it was first seen.
///
/// Fed once per frame from the published view; read by both windows that draw the registers.
#[derive(Default)]
pub(crate) struct Flash {
    changes: Changes,
    /// When the current stop was first seen, which is where the yellow is timed from. An
    /// `Instant` rather than egui's clock: each window keeps its own `i.time`, and the two
    /// windows drawing these must agree about when a stop happened.
    since: Option<Instant>,
}

impl Flash {
    /// Take in this frame's registers.
    pub(crate) fn see(&mut self, regs: &Registers, paused: bool) {
        if self.changes.see(regs, paused) {
            self.since = Some(Instant::now());
        }
    }

    /// Whether this cell is lit now: it changed at this stop, and the stop is recent.
    pub(crate) fn lit(&self, key: &str) -> bool {
        self.since
            .is_some_and(|at| at.elapsed() < Duration::from_millis(u64::from(FLASH_MS)))
            && self.changes.lit(key)
    }

    /// Move the current stop into the past, so a test can see the yellow end without waiting
    /// for it.
    #[cfg(test)]
    pub(crate) fn age(&mut self, by: Duration) {
        self.since = self.since.and_then(|at| at.checked_sub(by));
    }
}

/// How a changed value is drawn: the ink, and the yellow it sits on, if any.
pub(crate) struct Lit {
    pub(crate) ink: egui::Color32,
    pub(crate) marker: Option<egui::Color32>,
}

/// The yellow of a changed value, in each theme.
///
/// On the dark theme the value itself turns yellow: the lamps' amber, which reads at 11:1 there.
/// On the light theme it cannot. Yellow text on a pale panel measures nearly 1:1, and the darkest
/// amber that reaches text's 4.5:1 reads as olive, not yellow. So there the value keeps its dark
/// ink and sits on a yellow marker instead, which is unmistakably yellow and reads at 8:1.
/// `a_changed_value_reads_in_both_themes` holds both to 4.5:1 on a panel and a window.
pub(crate) fn lit_look(v: &egui::Visuals) -> Lit {
    if v.dark_mode {
        Lit {
            ink: crate::lamps::flash(v),
            marker: None,
        }
    } else {
        Lit {
            ink: v.strong_text_color(),
            marker: Some(egui::Color32::from_rgb(0xFF, 0xE4, 0x5C)),
        }
    }
}

/// Every group, one row each: its title, then its cells, wrapping where the panel is narrow.
pub(crate) fn draw(ui: &mut egui::Ui, regs: &Registers, flash: &Flash) {
    for group in regs.groups() {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 4.0);
            let title = ui.label(
                egui::RichText::new(group.title)
                    .size(FONT - 1.5)
                    .color(ui.visuals().weak_text_color()),
            );
            ui.add_space((TITLE - title.rect.width() - 10.0).max(0.0));
            for cell in &group.cells {
                pill(ui, group.title, cell, flash.lit(cell.key));
            }
        });
    }
}

/// One cell: the name in its pill, then the value. A flag is the pill alone, filled when set; a
/// word of the stack is the value alone.
fn pill(ui: &mut egui::Ui, group: &str, cell: &Cell, lit: bool) -> egui::Response {
    let v = ui.visuals().clone();
    let font = egui::FontId::monospace(FONT);
    let layout = |text: &str| {
        ui.fonts(|f| f.layout_no_wrap(text.to_owned(), font.clone(), egui::Color32::PLACEHOLDER))
    };
    let name = (!cell.name.is_empty()).then(|| layout(cell.name));
    let value = (!cell.value.is_empty()).then(|| layout(&cell.value));

    let pad = egui::vec2(5.0, 1.5);
    // Room for the marker either way, so a value does not move when it lights.
    let vpad = egui::vec2(3.0, 1.0);
    let pill = name.as_ref().map(|g| g.size() + 2.0 * pad);
    let gap = if pill.is_some() && value.is_some() {
        2.0
    } else {
        0.0
    };
    let value_size = value
        .as_ref()
        .map_or(egui::Vec2::ZERO, |g| g.size() + 2.0 * vpad);
    let size = egui::vec2(
        pill.map_or(0.0, |p| p.x) + gap + value_size.x,
        pill.map_or(0.0, |p| p.y).max(value_size.y),
    );
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());

    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let look = lit_look(&v);
        // The editor's own colour for a register, so a pill reads as the word it names.
        let accent = crate::editor::colour(ui.visuals(), Kind::Register);
        let mut x = rect.left();
        if let (Some(g), Some(p)) = (&name, pill) {
            let at = egui::Rect::from_min_size(egui::pos2(x, rect.center().y - p.y / 2.0), p);
            let (mut fill, mut ink, mut stroke) = match cell.set {
                Some(true) => (
                    accent.gamma_multiply(0.45),
                    v.strong_text_color(),
                    egui::Stroke::NONE,
                ),
                Some(false) => (
                    egui::Color32::TRANSPARENT,
                    v.weak_text_color(),
                    egui::Stroke::new(1.0_f32, accent.gamma_multiply(0.5)),
                ),
                None => (
                    accent.gamma_multiply(0.2),
                    v.strong_text_color(),
                    egui::Stroke::NONE,
                ),
            };
            // A flag has no value to colour, so its pill carries the yellow.
            if lit && cell.set.is_some() {
                match look.marker {
                    Some(marker) => {
                        fill = marker;
                        ink = look.ink;
                    }
                    None => {
                        ink = look.ink;
                        stroke = egui::Stroke::new(1.5_f32, look.ink);
                    }
                }
            }
            painter.rect(
                at,
                egui::CornerRadius::same((p.y / 2.0) as u8),
                fill,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.galley(at.min + pad, g.clone(), ink);
            x = at.right() + gap;
        }
        if let Some(g) = &value {
            let at = egui::Rect::from_min_size(
                egui::pos2(x, rect.center().y - value_size.y / 2.0),
                value_size,
            );
            let ink = match (lit, look.marker) {
                (false, _) => v.text_color(),
                (true, Some(marker)) => {
                    painter.rect_filled(at, egui::CornerRadius::same(3), marker);
                    look.ink
                }
                (true, None) => look.ink,
            };
            painter.galley(at.min + vpad, g.clone(), ink);
        }
    }

    let label = spoken(group, cell, lit);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &label));
    response
}

/// What a cell says to a screen reader, and to a test: its name and value, and "changed" while
/// it is lit, so the yellow is never the only way to tell.
fn spoken(group: &str, cell: &Cell, lit: bool) -> String {
    let mut said = match (cell.name, cell.set) {
        ("", _) => format!("{group} {}", cell.value),
        (name, Some(on)) => format!("{name} {}", if on { "set" } else { "clear" }),
        (name, None) => format!("{name} {}", cell.value),
    };
    if lit {
        said.push_str(", changed");
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A changed value is text, so it is held to text's 4.5:1 against what it sits on — its marker
    /// where it has one, and otherwise the editor's panel or the debugger's window — in both
    /// themes.
    #[test]
    fn a_changed_value_reads_in_both_themes() {
        fn channel(c: u8) -> f32 {
            let c = c as f32 / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        fn luminance(c: egui::Color32) -> f32 {
            0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
        }
        fn contrast(a: egui::Color32, b: egui::Color32) -> f32 {
            let (a, b) = (luminance(a), luminance(b));
            let (hi, lo) = if a > b { (a, b) } else { (b, a) };
            (hi + 0.05) / (lo + 0.05)
        }
        for v in [egui::Visuals::light(), egui::Visuals::dark()] {
            let look = lit_look(&v);
            for (surface, bg) in [("panel", v.panel_fill), ("window", v.window_fill)] {
                let ratio = contrast(look.ink, look.marker.unwrap_or(bg));
                assert!(
                    ratio >= 4.5,
                    "dark={}: a changed value is {ratio:.2}:1 on the {surface}",
                    v.dark_mode
                );
            }
        }
    }

    #[test]
    fn a_cell_says_what_it_is_and_whether_it_changed() {
        let cell = |name, value: &str, set| Cell {
            key: "k",
            name,
            value: value.to_owned(),
            set,
        };
        assert_eq!(
            spoken("Program", &cell("PC", "7D00", None), false),
            "PC 7D00"
        );
        assert_eq!(
            spoken("Program", &cell("PC", "7D00", None), true),
            "PC 7D00, changed"
        );
        assert_eq!(spoken("Flags", &cell("Z", "", Some(true)), false), "Z set");
        assert_eq!(
            spoken("Flags", &cell("C", "", Some(false)), false),
            "C clear"
        );
        assert_eq!(
            spoken("Stack", &cell("", "1234", None), false),
            "Stack 1234"
        );
    }
}
