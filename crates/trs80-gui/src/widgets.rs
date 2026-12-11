//! The window's own widgets, shared by its tabs and windows: buttons that never take the
//! machine's keyboard, tips said over enabled and disabled controls alike, the rows and sections
//! a form is laid out in, and the file dialogs.

use std::path::{Path, PathBuf};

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

/// A picker for the main window's panes: a click-only button showing `shown`, named `name` to a
/// screen reader as a picker is, that opens the list `choices` draws. egui's own picker takes
/// the keyboard, which the machine's window cannot allow.
pub(crate) fn click_picker(
    ui: &mut egui::Ui,
    name: &str,
    shown: &str,
    choices: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let button = ui.add(click(format!("{shown} …")));
    named(&button, name, shown);
    egui::Popup::menu(&button).show(choices);
    button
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
/// machine goes deaf with nothing on screen to say why. A window of its own, such as Settings,
/// may let the keyboard reach its controls.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Focus {
    Takes,
    Never,
}

impl Focus {
    pub(crate) fn sense(self) -> egui::Sense {
        match self {
            // `Sense::click()` is `CLICK | FOCUSABLE`.
            Focus::Takes => egui::Sense::click(),
            Focus::Never => egui::Sense::CLICK,
        }
    }
}

/// A button for the main window's panes: clicked, never focused, as the toolbar's are, so Tab
/// cannot park the keyboard on it and leave the machine deaf, and the Space bar BASIC needs
/// never presses it.
pub(crate) fn click<'a>(text: impl egui::IntoAtoms<'a>) -> egui::Button<'a> {
    egui::Button::new(text).sense(egui::Sense::CLICK)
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

/// One tab of a row of them, lit while it is the one shown. Settings', the media window's and the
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

/// A native Open dialog, filtered to what the machine can read.
///
/// The typed field beside every one of these stays: with no desktop portal running
/// this returns `None`, which is indistinguishable from someone pressing Cancel, and
/// a window whose only route to a file had silently stopped working would be worse
/// than one you can paste a path into.
///
/// Starts in `dir` when there is one, and offers every file when `exts` is empty.
pub(crate) fn open_file(
    title: &str,
    kind: &str,
    exts: &[&str],
    dir: Option<&Path>,
) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new().set_title(title);
    if !exts.is_empty() {
        dialog = dialog.add_filter(kind, exts);
    }
    if let Some(dir) = dir {
        dialog = dialog.set_directory(dir);
    }
    dialog.pick_file()
}

/// A native Save dialog: where should this new file go?
///
/// The counterpart to [`open_file`], and the reason a blank disk can be
/// made at all. A file chooser only offers files that already exist, so "Browse…"
/// could never name a disk that is not there yet — which left typing the path as the
/// only way in, and the New button lit only for a name that happened not to exist.
///
/// Starts in `dir` when there is one, with `name` filled in.
pub(crate) fn save_file(
    title: &str,
    kind: &str,
    exts: &[&str],
    name: &str,
    dir: Option<&Path>,
) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new()
        .set_title(title)
        .add_filter(kind, exts)
        .set_file_name(name);
    if let Some(dir) = dir {
        dialog = dialog.set_directory(dir);
    }
    dialog.save_file()
}

/// A native folder picker: the folder chosen, or `None` for Cancel.
pub(crate) fn pick_folder(title: &str) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(title).pick_folder()
}

/// A path field and its Browse… button: the field's response, and whether Browse… filled
/// it. `pick` says what Browse… offers, and `focus` whether the button takes the keyboard:
/// never in the main window's panes. Each caller keeps its own test of whether the path is
/// ready; this only draws the two and fills the one from the other.
pub(crate) fn path_field_with(
    ui: &mut egui::Ui,
    value: &mut String,
    hint: &str,
    width: f32,
    pick: Pick,
    focus: Focus,
) -> (egui::Response, bool) {
    // No wider than the room left on the row, so a narrow sidebar wraps the row rather than
    // running it past its edge; never so narrow that a path cannot be read.
    let width = width.min(ui.available_width().max(120.0));
    let field = ui.add(
        egui::TextEdit::singleline(value)
            .desired_width(width)
            .hint_text(hint),
    );
    let mut browsed = false;
    let browse = egui::Button::new("Browse…").small().sense(focus.sense());
    if ui.add(browse).clicked() {
        let picked = match pick {
            Pick::File { title, kind, exts } => open_file(title, kind, exts, None),
            Pick::Folder { title } => pick_folder(title),
        };
        if let Some(p) = picked {
            *value = p.display().to_string();
            browsed = true;
        }
    }
    (field, browsed)
}

/// A heading and a rule, so one piece of hardware stops where the next begins.
///
/// The tab used to be a single flat grid, and a flat grid says nothing about what
/// belongs to what: the printer's radio buttons stacked in the value column directly
/// under the real-time clock's checkbox and read as three more clock options.
pub(crate) fn group(ui: &mut egui::Ui, title: &str) {
    ui.add_space(10.0);
    ui.strong(title);
    ui.separator();
}
