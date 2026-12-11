//! The pieces a form is made of, as Lectern's grouped forms have them: a section is a rounded box
//! on the group colour with a heading above and a footnote below; a row inside it has its label
//! on the left and its control on the right, a hairline between one row and the next; an "i"
//! beside a label holds the longer explanation. A switch and a segmented control sit in rows.
//!
//! The inspector's panes are built from the rest: a foldable section with a chevron, a bold title
//! and a one-line summary while it is folded; a tile, an icon over a caption; a row of tiles in
//! which a tile's options sit only beside the tile they change; and the ground a borderless button
//! is painted on.
//!
//! Every piece says what it is to a screen reader in egui's own words — a switch is a checkbox,
//! a segment a selectable label — so a test that finds a control by its role and label finds it
//! here too. Every piece that can be clicked takes a [`Focus`]: `Never` in the machine's window,
//! where a control that took the keyboard would leave the machine deaf, and `Takes` in Settings,
//! a window of its own.
//!
//! Ported from Arduino_Workbench's `theme/form.rs`, its translation of Lectern into this same
//! egui.

// Nothing draws with these yet: the inspector's panes and the Settings window are built on them
// in the steps after this one. `expect` rather than `allow`, so the build fails once every piece
// has a caller and this line is due to go.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the form kit's callers arrive with the inspector and Settings"
    )
)]

use crate::icons::{self, Icon};
use crate::theme::Palette;
use crate::Focus;
use egui::{pos2, vec2, Align, Color32, CornerRadius, FontId, Layout, Rect, Response, Stroke, Ui};
use egui::{StrokeKind, WidgetInfo, WidgetType};

/// The space a section takes from the next.
pub(crate) const SECTION_GAP: f32 = 16.0;

/// A row's least height: a control's, and a little air.
pub(crate) const ROW_HEIGHT: f32 = 28.0;

/// A section's or a pane's heading: 13 points, bold.
pub(crate) fn headline() -> FontId {
    FontId::new(13.0, crate::theme::bold())
}

/// `font` as `ctx` can draw it: in the text's own family when its family has no fonts there,
/// as on a context the look was never installed on (a test drawing one widget alone), where a
/// bold heading would otherwise panic.
pub(crate) fn bound(ctx: &egui::Context, font: FontId) -> FontId {
    let known = ctx.fonts(|f| f.families().contains(&font.family));
    match known {
        true => font,
        false => FontId::proportional(font.size),
    }
}

/// The rows of one section, which [`section`] hands its body.
pub(crate) struct Rows<'a> {
    ui: &'a mut Ui,
    rows: usize,
    focus: Focus,
}

impl Rows<'_> {
    /// A row: `label` on the left, with an "i" holding `info` when there is one, and what `add`
    /// draws on the right. The label's response, so a field can be read out under it.
    pub(crate) fn row<R>(
        &mut self,
        label: &str,
        info: Option<&str>,
        add: impl FnOnce(&mut Ui, &Response) -> R,
    ) -> R {
        self.staged(label, false, info, add)
    }

    /// [`row`](Self::row), with a dot before `label` while `changed`: a setting that waits for
    /// Apply and differs from the running machine.
    pub(crate) fn staged<R>(
        &mut self,
        label: &str,
        changed: bool,
        info: Option<&str>,
        add: impl FnOnce(&mut Ui, &Response) -> R,
    ) -> R {
        self.rule();
        let focus = self.focus;
        let ui = &mut *self.ui;
        #[cfg(test)]
        record(ui.ctx(), label, info);
        let found = ui.ctx().data(|d| d.get_temp::<Found>(found_id()));
        let found = found.filter(|f| f.title == label);
        let behind = found.as_ref().map(|_| ui.painter().add(egui::Shape::Noop));
        let row = ui.horizontal(|ui| {
            ui.set_min_height(ROW_HEIGHT);
            if changed {
                changed_dot(ui);
            }
            let said = ui.label(label);
            if let Some(info) = info {
                info_button(ui, label, info, focus);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| add(ui, &said))
                .inner
        });
        if let (Some(found), Some(behind)) = (found, behind) {
            light(ui, found, behind, row.response.rect);
        }
        row.inner
    }

    /// A row that is all one thing: a note, a list, a button standing alone.
    pub(crate) fn full<R>(&mut self, add: impl FnOnce(&mut Ui) -> R) -> R {
        self.rule();
        let ui = &mut *self.ui;
        ui.horizontal_wrapped(|ui| {
            ui.set_min_height(ROW_HEIGHT);
            add(ui)
        })
        .inner
    }

    /// The `Ui` the rows are drawn in, for what is neither: a grid, a scroll area.
    pub(crate) fn ui(&mut self) -> &mut Ui {
        self.ui
    }

    /// A hairline before every row but the first.
    fn rule(&mut self) {
        if self.rows > 0 {
            let ui = &mut *self.ui;
            let line = Palette::of(ui.visuals()).line;
            let width = ui.available_width();
            let (rect, _) = ui.allocate_exact_size(vec2(width, 1.0), egui::Sense::hover());
            ui.painter()
                .hline(rect.x_range(), rect.center().y, Stroke::new(1.0_f32, line));
        }
        self.rows += 1;
    }
}

/// How long a row a search found stays lit, in seconds.
const FOUND_FOR: f64 = 2.0;

/// The row a search found: its title, until when it is lit, and whether it has been brought
/// into view yet.
#[derive(Clone)]
struct Found {
    title: String,
    until: f64,
    shown: bool,
}

fn found_id() -> egui::Id {
    egui::Id::new("form::found")
}

/// Light the row titled `title` for a moment, and bring it into view, as Settings' Search shows
/// the page it is on.
pub(crate) fn find_row(ctx: &egui::Context, title: &str) {
    let until = ctx.input(|i| i.time) + FOUND_FOR;
    let title = title.to_owned();
    let found = Found {
        title,
        until,
        shown: false,
    };
    ctx.data_mut(|d| d.insert_temp(found_id(), found));
}

/// The found row's light, fading as its moment passes, painted at `behind` under the row at
/// `rect`; and the row brought into view the first time it is drawn.
fn light(ui: &Ui, found: Found, behind: egui::layers::ShapeIdx, rect: Rect) {
    let now = ui.input(|i| i.time);
    let left = ((found.until - now) / FOUND_FOR).clamp(0.0, 1.0) as f32;
    if left <= 0.0 {
        return;
    }
    let ink = Palette::of(ui.visuals()).accent.gamma_multiply(0.25 * left);
    let lit = egui::Shape::rect_filled(rect.expand2(vec2(6.0, 1.0)), 6, ink);
    ui.painter().set(behind, lit);
    if !found.shown {
        ui.scroll_to_rect(rect, Some(Align::Center));
        let found = Found {
            shown: true,
            ..found
        };
        ui.ctx().data_mut(|d| d.insert_temp(found_id(), found));
    }
    ui.ctx().request_repaint();
}

/// The rows drawn since [`start_recording`], each its title and its ⓘ: what a test holds the
/// search's index to.
#[cfg(test)]
pub(crate) fn recorded(ctx: &egui::Context) -> Vec<(String, Option<String>)> {
    ctx.data(|d| d.get_temp(recorded_id())).unwrap_or_default()
}

/// Record every row drawn from now on.
#[cfg(test)]
pub(crate) fn start_recording(ctx: &egui::Context) {
    let none: Vec<(String, Option<String>)> = Vec::new();
    ctx.data_mut(|d| d.insert_temp(recorded_id(), none));
}

#[cfg(test)]
fn recorded_id() -> egui::Id {
    egui::Id::new("form::recorded")
}

#[cfg(test)]
fn record(ctx: &egui::Context, label: &str, info: Option<&str>) {
    ctx.data_mut(|d| {
        if let Some(mut rows) = d.get_temp::<Vec<(String, Option<String>)>>(recorded_id()) {
            rows.push((label.to_owned(), info.map(str::to_owned)));
            d.insert_temp(recorded_id(), rows);
        }
    });
}

/// The dot before a changed row: in the warning colour, read out as "Changed", and what that
/// means on hover. Painted, so no font has to carry it: a `•` label rendered as a box in one.
fn changed_dot(ui: &mut Ui) {
    let (rect, response) = ui.allocate_exact_size(vec2(8.0, 8.0), egui::Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, "Changed"));
    let ink = crate::theme::warn(ui.visuals());
    ui.painter().circle_filled(rect.center(), 3.5, ink);
    response.on_hover_text("Changed: the machine is built with it when you apply.");
}

/// A section: `header` above the box in bold, the rows `add` draws inside it, and `footer` under
/// it in the caption size. A section with one part says what it is in its "i" instead of a
/// heading, as Lectern's do, so either may be left out. `focus` is passed to the "i"s.
pub(crate) fn section<R>(
    ui: &mut Ui,
    header: Option<&str>,
    footer: Option<&str>,
    focus: Focus,
    add: impl FnOnce(&mut Rows<'_>) -> R,
) -> R {
    let p = Palette::of(ui.visuals());
    if let Some(header) = header {
        ui.label(egui::RichText::new(header).font(bound(ui.ctx(), headline())));
    }
    let inner = egui::Frame::new()
        .fill(p.group)
        .stroke(Stroke::new(1.0_f32, p.line))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 2.0;
            add(&mut Rows { ui, rows: 0, focus })
        })
        .inner;
    if let Some(footer) = footer {
        ui.add_space(2.0);
        let text = egui::RichText::new(footer)
            .font(crate::theme::caption())
            .color(p.secondary);
        ui.add(egui::Label::new(text).wrap());
    }
    ui.add_space(SECTION_GAP);
    inner
}

/// An "i" for the longer word about `about`: the word on hover, and in a popup on a click. Read
/// out as "About {about}".
pub(crate) fn info_button(ui: &mut Ui, about: &str, text: &str, focus: Focus) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(16.0, 16.0), focus.sense());
    let said = format!("About {about}");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), &said));
    if ui.is_rect_visible(rect) {
        let p = Palette::of(ui.visuals());
        let ink = if response.hovered() {
            p.text
        } else {
            p.secondary
        };
        let painter = ui.painter();
        let c = rect.center();
        painter.circle_stroke(c, 6.5, Stroke::new(1.2_f32, ink));
        // The "i" drawn, so no font has to carry a circled letter.
        painter.circle_filled(pos2(c.x, c.y - 3.2), 1.0, ink);
        painter.line_segment(
            [pos2(c.x, c.y - 1.0), pos2(c.x, c.y + 3.8)],
            Stroke::new(1.4_f32, ink),
        );
    }
    let response = response.on_hover_text(text);
    egui::Popup::from_toggle_button_response(&response)
        .width(300.0)
        .show(|ui| {
            ui.set_max_width(300.0);
            ui.add(egui::Label::new(text).wrap());
        });
    response
}

/// A switch for `on`, read out as a checkbox named `name`: the accent when on, a grey when off.
/// Whether it was flipped is on the response.
pub(crate) fn switch(ui: &mut Ui, on: &mut bool, name: &str, focus: Focus) -> Response {
    let size = vec2(36.0, 20.0);
    let (rect, mut response) = ui.allocate_exact_size(size, focus.sense());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let state = *on;
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), state, name));
    if ui.is_rect_visible(rect) {
        let p = Palette::of(ui.visuals());
        let t = ui.ctx().animate_bool_responsive(response.id, state);
        let off = if ui.visuals().dark_mode {
            Color32::from_gray(0x5A)
        } else {
            Color32::from_gray(0xD9)
        };
        let track = egui::lerp(egui::Rgba::from(off)..=egui::Rgba::from(p.accent), t);
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(10), Color32::from(track));
        let r = rect.height() / 2.0 - 2.0;
        let x = egui::lerp(rect.left() + r + 2.0..=rect.right() - r - 2.0, t);
        let knob = pos2(x, rect.center().y);
        painter.circle_filled(knob + vec2(0.0, 0.5), r, Color32::from_black_alpha(40));
        painter.circle_filled(knob, r, Color32::WHITE);
    }
    response
}

/// A segmented control: one segment per choice, each as wide as its name, the chosen one raised.
/// Each is read out as a selectable label, so `get_by_label` finds it as it found the old tab
/// rows. Whether the choice changed.
pub(crate) fn segmented<T: PartialEq + Copy>(
    ui: &mut Ui,
    value: &mut T,
    choices: &[(T, &str)],
    focus: Focus,
) -> bool {
    segmented_marked(ui, value, choices, &[], focus)
}

/// [`segmented`], with a dot after each choice in `marked`, read out as "Model (changed)": the
/// parts of a Settings tab with a change waiting in them.
pub(crate) fn segmented_marked<T: PartialEq + Copy>(
    ui: &mut Ui,
    value: &mut T,
    choices: &[(T, &str)],
    marked: &[T],
    focus: Focus,
) -> bool {
    const DOT: f32 = 10.0;
    let p = *Palette::of(ui.visuals());
    let dark = ui.visuals().dark_mode;
    let font = egui::TextStyle::Button.resolve(ui.style());
    let pad = 10.0;
    let widths: Vec<f32> = (choices.iter())
        .map(|(choice, label)| {
            let galley = ui
                .painter()
                .layout_no_wrap(label.to_string(), font.clone(), p.text);
            let dot = if marked.contains(choice) { DOT } else { 0.0 };
            galley.size().x + 2.0 * pad + dot
        })
        .collect();
    let height = ui.spacing().interact_size.y;
    let total = vec2(widths.iter().sum::<f32>() + 4.0, height);
    let (outer, _) = ui.allocate_exact_size(total, egui::Sense::hover());
    let track = if dark {
        Color32::from_gray(0x36)
    } else {
        Color32::from_gray(0xDE)
    };
    ui.painter()
        .rect_filled(outer, CornerRadius::same(7), track);
    let mut changed = false;
    let mut x = outer.left() + 2.0;
    for ((choice, label), w) in choices.iter().zip(widths) {
        let rect = egui::Rect::from_min_size(pos2(x, outer.top() + 2.0), vec2(w, height - 4.0));
        x += w;
        let id = ui.id().with(("segment", label));
        let response = ui.interact(rect, id, focus.sense());
        let chosen = *value == *choice;
        let dotted = marked.contains(choice);
        let said = match dotted {
            true => format!("{label} (changed)"),
            false => label.to_string(),
        };
        response.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, ui.is_enabled(), chosen, &said)
        });
        if response.clicked() && !chosen {
            *value = *choice;
            changed = true;
        }
        let painter = ui.painter();
        if chosen {
            painter.rect_filled(
                rect.translate(vec2(0.0, 0.5)),
                5,
                Color32::from_black_alpha(30),
            );
            let raised = if dark {
                Color32::from_gray(0x63)
            } else {
                Color32::WHITE
            };
            painter.rect_filled(rect, 5, raised);
        } else if response.hovered() {
            painter.rect_filled(rect, 5, p.text.gamma_multiply(0.06));
        }
        let shift = if dotted { DOT / 2.0 } else { 0.0 };
        let text = painter.text(
            rect.center() - vec2(shift, 0.0),
            egui::Align2::CENTER_CENTER,
            *label,
            font.clone(),
            p.text,
        );
        if dotted {
            let ink = crate::theme::warn(ui.visuals());
            painter.circle_filled(
                pos2(text.right() + DOT / 2.0 + 1.0, text.center().y),
                3.0,
                ink,
            );
        }
    }
    changed
}

/// The chevron a foldable section opens with, as Lectern's pane sections have it: in the
/// secondary colour, pointing right when folded and turning down as it opens.
pub(crate) fn chevron(ui: &Ui, openness: f32, rect: Rect, hovered: bool) {
    let p = Palette::of(ui.visuals());
    let c = rect.center();
    let angle = openness * std::f32::consts::FRAC_PI_2;
    let turn = |v: egui::Vec2| c + egui::emath::Rot2::from_angle(angle) * v;
    let points = vec![
        turn(vec2(-2.0, -4.0)),
        turn(vec2(2.0, 0.0)),
        turn(vec2(-2.0, 4.0)),
    ];
    let ink = if hovered { p.text } else { p.secondary };
    ui.painter()
        .add(egui::Shape::line(points, Stroke::new(1.5_f32, ink)));
}

/// A foldable section of a pane: a chevron and `title` in bold on one line, `summary` beside the
/// title in the secondary colour while it is folded ("Drive 0 — LDOS.dsk, modified"), and what
/// `add` draws when it is open. Held open while `attention` says something in it needs looking
/// at. Whether it is open is the caller's, in `open`, which a click flips: the inspector keeps
/// it in `window.toml`. egui keeps only the animation. What `add` returned, when it was open.
pub(crate) fn fold<R>(
    ui: &mut Ui,
    title: &str,
    summary: &str,
    attention: bool,
    open: &mut bool,
    focus: Focus,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    use egui::collapsing_header::CollapsingState;
    let id = ui.make_persistent_id(("fold", title));
    let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, *open);
    state.set_open(*open || attention);
    let shown = state.is_open();
    let height = ui.spacing().interact_size.y;
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), focus.sense());
    // Folded, the summary is what a screen reader hears after the title, as a sighted reader
    // sees it beside it.
    response.widget_info(|| {
        let mut info =
            WidgetInfo::selected(WidgetType::CollapsingHeader, ui.is_enabled(), shown, title);
        if !shown && !summary.is_empty() {
            info.current_text_value = Some(summary.to_owned());
        }
        info
    });
    if response.clicked() && !attention {
        *open = !*open;
        state.toggle(ui);
    }
    if ui.is_rect_visible(rect) {
        let p = Palette::of(ui.visuals());
        let mark = Rect::from_min_size(rect.min, vec2(14.0, rect.height()));
        chevron(ui, state.openness(ui.ctx()), mark, response.hovered());
        let font = bound(ui.ctx(), headline());
        let at = pos2(mark.right() + 4.0, rect.center().y);
        let painter = ui.painter_at(rect);
        let shown = painter.text(at, egui::Align2::LEFT_CENTER, title, font, p.text);
        if !state.is_open() && !summary.is_empty() {
            let at = pos2(shown.right() + 8.0, rect.center().y);
            let font = crate::theme::caption();
            painter.text(at, egui::Align2::LEFT_CENTER, summary, font, p.secondary);
        }
    }
    let inner = state
        .show_body_unindented(ui, |ui| add(ui))
        .map(|r| r.inner);
    ui.add_space(SECTION_GAP);
    inner
}

/// The ground a borderless button is painted on, as Lectern's are: nothing at rest, a faint fill
/// while it is hovered or pressed, and the accent at 15 % with an accent edge while it is on. The
/// colour its glyph is drawn in.
pub(crate) fn button_ground(ui: &Ui, rect: Rect, response: &Response, on: bool) -> Color32 {
    let p = Palette::of(ui.visuals());
    let painter = ui.painter();
    let radius = CornerRadius::same(6);
    if on {
        let edge = Stroke::new(1.0_f32, p.accent);
        painter.rect(
            rect,
            radius,
            p.accent.gamma_multiply(0.15),
            edge,
            StrokeKind::Inside,
        );
        return p.accent;
    }
    if response.is_pointer_button_down_on() {
        painter.rect_filled(rect, radius, p.text.gamma_multiply(0.14));
    } else if response.hovered() || response.has_focus() {
        painter.rect_filled(rect, radius, p.text.gamma_multiply(0.07));
    }
    p.text
}

/// A tile's size: room for an icon over a two-word caption.
pub(crate) const TILE: egui::Vec2 = egui::vec2(64.0, 52.0);

/// A tile: `icon` over `caption`, on [`button_ground`], lit while `on`. Read out as a button
/// named `caption`, pressed while it is on.
pub(crate) fn tile(ui: &mut Ui, icon: Icon, caption: &str, on: bool, focus: Focus) -> Response {
    tile_named(ui, icon, caption, caption, on, focus)
}

/// [`tile`], read out as `name`: its caption and what it carries, such as "Machine (2 waiting)".
pub(crate) fn tile_named(
    ui: &mut Ui,
    icon: Icon,
    caption: &str,
    name: &str,
    on: bool,
    focus: Focus,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(TILE, focus.sense());
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), on, name));
    if ui.is_rect_visible(rect) {
        let ink = button_ground(ui, rect, &response, on);
        let glyph =
            Rect::from_center_size(pos2(rect.center().x, rect.top() + 18.0), vec2(20.0, 20.0));
        let bg = ui.visuals().panel_fill;
        ui.painter().extend(icons::shapes(glyph, ink, bg, icon));
        let text = pos2(rect.center().x, rect.bottom() - 10.0);
        let font = crate::theme::caption();
        ui.painter_at(rect)
            .text(text, egui::Align2::CENTER_CENTER, caption, font, ink);
    }
    response
}

/// One tile and its options, as Lectern's TileRow has them: the options sit beside the tile they
/// change and nowhere else, so a setting is never a row away from what it sets. The tile's
/// response and what `options` returned.
pub(crate) fn tile_row<R>(
    ui: &mut Ui,
    tile: impl FnOnce(&mut Ui) -> Response,
    options: impl FnOnce(&mut Ui) -> R,
) -> (Response, R) {
    ui.horizontal(|ui| {
        let pressed = tile(ui);
        let set = ui.vertical(options).inner;
        (pressed, set)
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::{Role, Toggled};
    use egui_kittest::kittest::{NodeT, Queryable};
    use egui_kittest::Harness;

    struct Form {
        on: bool,
        part: u8,
    }

    fn harness(focus: Focus) -> Harness<'static, Form> {
        Harness::builder()
            .with_size(egui::vec2(600.0, 400.0))
            .build_state(
                move |ctx, f: &mut Form| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        crate::testkit::themed(ui);
                        section(
                            ui,
                            Some("Display"),
                            Some("Said under the box."),
                            focus,
                            |rows| {
                                rows.row("Scanline Gaps", None, |ui, _| {
                                    switch(ui, &mut f.on, "Scanline Gaps", focus)
                                });
                                rows.row("Part", Some("Which part of the tab shows."), |ui, _| {
                                    segmented(
                                        ui,
                                        &mut f.part,
                                        &[(0, "ROMs"), (1, "Characters")],
                                        focus,
                                    )
                                });
                                rows.full(|ui| ui.label("A note on a row of its own."));
                                rows.ui().label("Drawn straight into the box.");
                            },
                        );
                    });
                },
                Form { on: false, part: 0 },
            )
    }

    /// Each piece is found by its role and its label, and does what it says when clicked.
    #[test]
    fn the_pieces_read_out_and_work() {
        let mut h = harness(Focus::Never);
        h.run();
        h.get_by_label("Display");
        h.get_by_label("Said under the box.");
        h.get_by_label("About Part");
        h.get_by_label("A note on a row of its own.");
        h.get_by_label("Drawn straight into the box.");

        let toggled = |h: &Harness<'_, Form>, role: Role, label: &str| {
            h.get_by_role_and_label(role, label)
                .accesskit_node()
                .toggled()
                == Some(Toggled::True)
        };
        assert!(!toggled(&h, Role::CheckBox, "Scanline Gaps"));
        h.get_by_role_and_label(Role::CheckBox, "Scanline Gaps")
            .click();
        h.run();
        assert!(h.state().on);
        assert!(toggled(&h, Role::CheckBox, "Scanline Gaps"));

        h.get_by_label("Characters").click();
        h.run();
        assert_eq!(h.state().part, 1);
        assert!(h.get_by_label("Characters").accesskit_node().toggled() == Some(Toggled::True));
        assert!(h.get_by_label("ROMs").accesskit_node().toggled() != Some(Toggled::True));
    }

    /// The "i" shows its word in a popup when clicked.
    #[test]
    fn the_info_button_opens_its_word() {
        let mut h = harness(Focus::Never);
        h.run();
        assert!(h.query_by_label("Which part of the tab shows.").is_none());
        h.get_by_label("About Part").click();
        h.run();
        h.get_by_label("Which part of the tab shows.");
    }

    /// In the machine's window Tab lands on none of the pieces, so the machine keeps the keys; in
    /// Settings, a window of its own, it reaches them.
    #[test]
    fn tab_reaches_the_pieces_only_where_they_take_the_focus() {
        crate::testkit::tab_focuses_nothing(&mut harness(Focus::Never));
        let mut h = harness(Focus::Takes);
        h.run();
        h.key_press(egui::Key::Tab);
        h.run();
        assert!(
            h.ctx.memory(|m| m.focused()).is_some(),
            "Tab should reach a piece that takes the focus"
        );
    }

    /// The pane's pieces, in a harness of their own.
    struct Pane {
        warn: bool,
        open: bool,
        speaker: bool,
        presses: usize,
        opened: usize,
    }

    fn pane() -> Harness<'static, Pane> {
        Harness::builder()
            .with_size(egui::vec2(400.0, 400.0))
            .build_state(
                |ctx, s: &mut Pane| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        crate::testkit::themed(ui);
                        let drawn = fold(
                            ui,
                            "Drive 0",
                            "LDOS.dsk, modified",
                            s.warn,
                            &mut s.open,
                            Focus::Never,
                            |ui| ui.label("Track 17"),
                        );
                        if drawn.is_some() {
                            s.opened += 1;
                        }
                        let (pressed, ()) = tile_row(
                            ui,
                            |ui| tile(ui, Icon::Speaker, "Speaker", s.speaker, Focus::Never),
                            |ui| {
                                ui.label("Volume");
                            },
                        );
                        if pressed.clicked() {
                            s.speaker = !s.speaker;
                            s.presses += 1;
                        }
                    });
                },
                Pane {
                    warn: false,
                    open: true,
                    speaker: false,
                    presses: 0,
                    opened: 0,
                },
            )
    }

    /// A fold starts open; a click folds it, its body goes and the summary shows beside the
    /// title; another opens it again.
    #[test]
    fn a_fold_folds_and_says_what_it_holds() {
        let mut h = pane();
        h.run();
        h.get_by_label("Track 17");
        h.get_by_label("Drive 0").click();
        h.run();
        assert!(
            h.query_by_label("Track 17").is_none(),
            "the body should be folded away"
        );
        assert!(
            h.get_by_label("Drive 0").accesskit_node().toggled() != Some(Toggled::True),
            "folded is read out as not expanded"
        );
        assert_eq!(
            h.get_by_label("Drive 0")
                .accesskit_node()
                .value()
                .as_deref(),
            Some("LDOS.dsk, modified"),
            "folded, it says what it holds"
        );
        assert!(!h.state().open, "the caller is told it folded");
        h.get_by_label("Drive 0").click();
        h.run();
        h.get_by_label("Track 17");
        assert!(h.state().open);
    }

    /// While something in it needs attention a fold stays open, and a click does not close it.
    #[test]
    fn a_fold_that_needs_attention_stays_open() {
        let mut h = pane();
        h.run();
        h.get_by_label("Drive 0").click();
        h.run();
        assert!(h.query_by_label("Track 17").is_none());
        h.state_mut().warn = true;
        h.run();
        h.get_by_label("Track 17");
        h.get_by_label("Drive 0").click();
        h.run();
        h.get_by_label("Track 17");
    }

    /// A tile is a button named by its caption, read out as pressed while it is on, with its
    /// option beside it.
    #[test]
    fn a_tile_reads_out_its_state_and_keeps_its_options_beside_it() {
        let mut h = pane();
        h.run();
        let pressed = |h: &Harness<'_, Pane>| {
            h.get_by_label("Speaker").accesskit_node().toggled() == Some(Toggled::True)
        };
        assert!(!pressed(&h));
        h.get_by_label("Speaker").click();
        h.run();
        assert_eq!(h.state().presses, 1);
        assert!(pressed(&h));
        let tile = h.get_by_label("Speaker").rect();
        let option = h.get_by_label("Volume").rect();
        assert!(option.left() >= tile.right(), "{option:?} beside {tile:?}");
        assert!(option.top() < tile.bottom(), "{option:?} on the tile's row");
    }

    /// In the machine's window Tab lands on neither a fold nor a tile.
    #[test]
    fn tab_lands_on_no_fold_or_tile() {
        crate::testkit::tab_focuses_nothing(&mut pane());
    }

    /// A tile's ground is the accent while it is on and the text colour at rest: the colour its
    /// glyph is drawn in.
    #[test]
    fn a_tiles_glyph_takes_the_accent_while_it_is_on() {
        let ctx = egui::Context::default();
        ctx.set_visuals(crate::theme::visuals(false));
        let mut inks = Vec::new();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let (rect, response) = ui.allocate_exact_size(TILE, egui::Sense::CLICK);
                for on in [false, true] {
                    inks.push(button_ground(ui, rect, &response, on));
                }
            });
        });
        assert_eq!(inks, [crate::theme::LIGHT.text, crate::theme::LIGHT.accent]);
    }

    /// A changed row is marked by a dot read out as "Changed" just before its label, and a
    /// marked segment is read out as changed. Neither is there while nothing has changed.
    #[test]
    fn a_change_is_marked_on_its_row_and_its_segment() {
        for changed in [false, true] {
            let mut h = Harness::builder()
                .with_size(egui::vec2(600.0, 200.0))
                .build_state(
                    move |ctx, part: &mut u8| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            crate::testkit::themed(ui);
                            section(ui, None, None, Focus::Takes, |rows| {
                                rows.staged("RAM", changed, None, |ui, _| ui.label("16K"));
                            });
                            let marked: &[u8] = if changed { &[1] } else { &[] };
                            let parts = [(0, "Model"), (1, "Drives")];
                            segmented_marked(ui, part, &parts, marked, Focus::Takes);
                        });
                    },
                    0_u8,
                );
            h.run();
            let said = crate::testkit::describe(&h);
            assert_eq!(
                said.contains("Label Changed\n  Label RAM\n"),
                changed,
                "{said}"
            );
            assert_eq!(h.query_by_label("Drives (changed)").is_some(), changed);
            assert_eq!(h.query_by_label("Drives").is_some(), !changed);
        }
    }
}
