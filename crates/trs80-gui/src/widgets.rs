//! The window's own widgets, shared by its tabs and windows: buttons that never take the
//! machine's keyboard, tips said over enabled and disabled controls alike, the rows and sections
//! a form is laid out in, and the file dialogs.

use crate::App;

/// A tooltip drawn on the same colour as the button it belongs to.
///
/// `Frame::popup` fills with `window_fill`, which is lighter than a button and made the
/// tip read as a piece of some other window floating over the bar. Setting it here rather
/// than in the context's style keeps the change to these buttons: `window_fill` is also
/// what the debugger and the media library are drawn on.
///
/// Both states are offered because a disabled button's tip is the one that says why it is
/// disabled; each is gated on the button's own state, so at most one ever opens.
/// Give a picker the name of its row and the choice it shows, which egui's leaves out: without
/// them a screen reader finds a button that says nothing.
pub(crate) fn named(picker: &egui::Response, name: &str, choice: &str) {
    picker.widget_info(|| {
        let mut info =
            egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, picker.enabled(), name);
        info.current_text_value = Some(choice.to_string());
        info
    });
}

/// A choice in an open list, drawn chosen when `selected` and saying so to a screen reader:
/// egui's selectable label draws the state without reporting it.
pub(crate) fn choice(ui: &mut egui::Ui, selected: bool, text: impl Into<String>) -> egui::Response {
    let text = text.into();
    let hit = ui.selectable_label(selected, &text);
    hit.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            hit.enabled(),
            selected,
            &text,
        )
    });
    hit
}

/// `name` cut to `most` characters, the last an ellipsis, and whether it was cut: a cut name
/// says so, and its whole self goes in a tip. Names were cut at 16 with nothing to say so.
pub(crate) fn clipped(name: &str, most: usize) -> (String, bool) {
    if name.chars().count() <= most {
        return (name.to_string(), false);
    }
    let mut shown: String = name.chars().take(most.saturating_sub(1)).collect();
    shown.push('…');
    (shown, true)
}

/// Give a tick box its row's name with its caption: "Drive 2 on the cable", where a screen
/// reader heard "on the cable" four times over and "fitted" four more.
pub(crate) fn ticked(tick: &egui::Response, on: bool, name: &str) {
    tick.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, tick.enabled(), on, name)
    });
}

pub(crate) fn tip(ui: &egui::Ui, response: &egui::Response, text: &str) {
    let frame = egui::Frame::popup(ui.style()).fill(ui.visuals().widgets.inactive.weak_bg_fill);
    for tooltip in [
        egui::Tooltip::for_enabled(response),
        egui::Tooltip::for_disabled(response),
    ] {
        let mut tooltip = tooltip;
        tooltip.popup = tooltip.popup.frame(frame);
        tooltip.show(|ui| ui.label(text));
    }
}

/// Whether Tab can land on a control. Never in the machine's window or the assembler, which
/// can be drawn inside it: a focused control lets `wants_keyboard_input` turn true, and the
/// machine goes deaf with nothing on screen to say why. A window of its own, such as Setup,
/// may let the keyboard reach its controls.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Focus {
    Takes,
    Never,
}

impl Focus {
    fn sense(self) -> egui::Sense {
        match self {
            // `Sense::click()` is `CLICK | FOCUSABLE`.
            Focus::Takes => egui::Sense::click(),
            Focus::Never => egui::Sense::CLICK,
        }
    }
}

/// A text button, enabled or not, with [`tip`] said over it either way: whether it was clicked.
pub(crate) fn button(
    ui: &mut egui::Ui,
    text: &str,
    enabled: bool,
    said: &str,
    focus: Focus,
) -> bool {
    let response = ui.add_enabled(enabled, egui::Button::new(text).sense(focus.sense()));
    tip(ui, &response, said);
    response.clicked()
}

/// One tab of a row of them, lit while it is the one shown. Setup's, the media window's and the
/// assembler's panes each wrote theirs.
pub(crate) fn tab(
    ui: &mut egui::Ui,
    selected: bool,
    title: impl Into<egui::WidgetText>,
    focus: Focus,
) -> egui::Response {
    ui.add(egui::Button::selectable(selected, title).sense(focus.sense()))
}

/// The place for a button the caller paints itself, `size` big: clicked, never focused, and
/// named `label` for a screen reader, which a painted shape is not. `selected` for one that can
/// be lit. The toolbar, the lamps and the assembler's end buttons each wrote this.
pub(crate) fn drawn_button(
    ui: &mut egui::Ui,
    size: egui::Vec2,
    label: &str,
    selected: Option<bool>,
) -> (egui::Rect, egui::Response) {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::CLICK);
    let enabled = ui.is_enabled();
    response.widget_info(|| match selected {
        Some(on) => egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, on, label),
        None => egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label),
    });
    (rect, response)
}

/// What a path field's Browse… offers: an existing file of one kind, or a folder.
#[derive(Clone, Copy)]
pub(crate) enum Pick<'a> {
    File {
        title: &'a str,
        kind: &'a str,
        exts: &'a [&'a str],
    },
    Folder {
        title: &'a str,
    },
}

/// A row's label: its words, and whether the row differs from the running machine.
pub(crate) struct RowLabel {
    pub(crate) text: String,
    pub(crate) changed: bool,
}

/// The rows of a [`section`], in the label column every section shares.
pub(crate) struct Rows<'u> {
    ui: &'u mut egui::Ui,
}

impl Rows<'_> {
    /// One row: `label` in the label column, the control `control` draws beside it, and `info`,
    /// what the row is for, as that control's hover text. Empty `info` adds none.
    ///
    /// A `•` comes before a label that differs from the running machine. `•` and not `●`: the
    /// filled circle is in Hack, which is the *monospace* family, and this is proportional text
    /// — so it rendered as `◻`, epaint's replacement box. See the glyph test in `lib.rs`.
    pub(crate) fn row(
        &mut self,
        label: RowLabel,
        info: &str,
        control: impl FnOnce(&mut egui::Ui) -> egui::Response,
    ) {
        self.ui.horizontal(|ui| {
            if label.changed {
                ui.colored_label(crate::theme::warn(ui.visuals()), "•")
                    .on_hover_text("changed — the machine has to restart");
            }
            ui.label(label.text);
        });
        let response = control(self.ui);
        if !info.is_empty() {
            response.on_hover_text(info);
        }
        self.ui.end_row();
    }
}

/// One part of a tab: a heading and a rule, so one piece of hardware stops where the next
/// begins; its rows, in the label column every section shares; and `footer` under them, when
/// there is one.
pub(crate) fn section(
    ui: &mut egui::Ui,
    header: &str,
    footer: Option<&str>,
    rows: impl FnOnce(&mut Rows),
) {
    App::group(ui, header);
    App::grid(header).show(ui, |ui| rows(&mut Rows { ui }));
    if let Some(footer) = footer {
        ui.small(footer);
    }
}
