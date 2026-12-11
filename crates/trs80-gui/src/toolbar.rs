//! The row of buttons across the top of the window.
//!
//! Every active control used to live in the bottom status bar, interleaved with the
//! readouts: twelve things you press and ten things you read, in one strip of small text
//! at the bottom edge. Nothing about the arrangement said which was which. The actions
//! are up here now and the bottom is a readout.
//!
//! The icons on the buttons are drawn, not typed: [`crate::icons`] says why.

use super::*;
use crate::icons::{self, Icon};
use crate::theme::WARN;

/// The size of one button. Wide enough for a five-character caption at [`CAPTION`],
/// which `every_caption_fits_its_button` holds us to.
pub(crate) const BUTTON: egui::Vec2 = egui::vec2(40.0, 46.0);

/// The pending badge: its circle's radius and its text's size. It was 8 points in a 12-point
/// circle, too small to read.
const BADGE_R: f32 = 8.0;
const BADGE_TEXT: f32 = 10.0;

/// Whether the speed slider is what sets the speed now: not at Max, which is no point on its
/// scale, and not paused. When it is not, it is drawn dimmed and its handle says nothing.
pub(crate) fn slider_in_use(speed: trs80_host::Speed, paused: bool) -> bool {
    matches!(speed, trs80_host::Speed::Ratio(_)) && !paused
}
/// The square the icon is drawn in, at the top of the button.
pub(crate) const ICON_BOX: f32 = 22.0;
/// The caption, under the icon. Small on purpose: it names a button whose icon has
/// already said what it is, and the tooltip carries the sentence.
pub(crate) const CAPTION: f32 = 9.0;
/// Between buttons. egui's default is 8, which this bar cannot afford — see `BUDGET`
/// below, which exists only under test.
pub(crate) const ITEM_GAP: f32 = 6.0;
/// Between groups of buttons.
pub(crate) const GROUP_GAP: f32 = 10.0;
/// The speed group: a slider with its readout and two buttons under it.
pub(crate) const SPEED_W: f32 = 175.0;
/// How wide the bar may be before it wraps to a second row.
///
/// The window opens `SCREEN_W * PIXEL_ASPECT * 4.0` wide — about 799 points — and a top
/// panel's frame takes 8 of them at each side. `the_toolbar_fits_the_window_it_opens_in`
/// checks both halves of that: that the buttons fit this, and that this fits the window.
///
/// Nothing at runtime reads it — the bar is laid out by egui, not by arithmetic here. It
/// exists so the arithmetic is checked, which is why it and [`width`] are test-only.
#[cfg(test)]
pub(crate) const BUDGET: f32 = 782.0;

/// How wide a run of `n` buttons is, with the bar's gap between each. The right-hand group is
/// laid out from its own end, so the bar has to know before drawing it whether it fits.
pub(crate) fn run_width(n: usize) -> f32 {
    n as f32 * BUTTON.x + n.saturating_sub(1) as f32 * ITEM_GAP
}

/// How tall the band under a unified title bar is: the system's title bar, which the main
/// window's content runs under on macOS, its traffic lights and title drawn over the band.
const BAND: f32 = 28.0;

/// What the band takes from the main window's height: [`BAND`] on macOS, and nothing on Windows
/// and Linux, whose title bar is the system's own, outside the window.
pub(crate) const TITLE_BAND: f32 = if crate::commands::MAC { BAND } else { 0.0 };

/// The main window built with a transparent title bar its content runs under, on macOS, so the
/// title bar and the toolbar read as one surface, as a Mac's unified toolbar does. As
/// Arduino_Workbench has it: winit cannot move the traffic lights, so the toolbar keeps its own
/// row under the title rather than sharing the title bar's.
pub(crate) fn unified(builder: egui::ViewportBuilder) -> egui::ViewportBuilder {
    if crate::commands::MAC {
        builder
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
    } else {
        builder
    }
}

/// The band at the top of the toolbar, when `shown`: on macOS, and not in full screen, where the
/// system shows no title bar. It is the bar's colour, so the title bar and the toolbar read as
/// one surface; dragging it moves the window and a double-click zooms it, as dragging a title
/// bar does. Clicked and dragged, never focused. Its response, when it was drawn.
pub(crate) fn title_band(ui: &mut egui::Ui, shown: bool) -> Option<egui::Response> {
    if !shown {
        return None;
    }
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), BAND), egui::Sense::hover());
    let band = ui.interact(
        rect,
        ui.id().with("title-band"),
        egui::Sense::CLICK | egui::Sense::DRAG,
    );
    let ctx = ui.ctx();
    if band.drag_started() {
        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if band.double_clicked() {
        let zoomed = ctx.input(|i| i.viewport().maximized).unwrap_or(false);
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!zoomed));
    }
    Some(band)
}

/// The surface a row of these buttons is drawn on.
///
/// The same fill the buttons use, so the bar and the buttons on it are one surface. They
/// were a panel's `window_fill` under buttons of `weak_bg_fill` — two greys a few steps
/// apart, which reads as an unfinished strip rather than as a bar.
///
/// Shared with the debugger, so its row and this one cannot drift.
pub(crate) fn bar_frame(style: &egui::Style) -> egui::Frame {
    egui::Frame::side_top_panel(style).fill(style.visuals.widgets.inactive.weak_bg_fill)
}

/// How a button is being shown.
#[derive(Clone, Copy, Default)]
pub(crate) struct State {
    /// Drawn as held down — for the buttons that toggle a window open.
    pub(crate) selected: bool,
    /// A count in the corner, for the changes waiting on a restart.
    pub(crate) badge: Option<usize>,
}

/// One toolbar button: an icon over a caption.
///
/// Returns the `Response` so the caller can add the tooltip and read the click, in the
/// order every other button in this crate does.
pub(crate) fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    caption: &str,
    state: State,
) -> egui::Response {
    // `Sense::CLICK`, never `Sense::click()`. The latter is `CLICK | FOCUSABLE`, and
    // `Context::wants_keyboard_input` is "something has focus" — so one focusable button
    // on this bar lets Tab park here, after which `handle_input` silences the machine
    // with nothing on screen to say why, and a focused button swallows the Space bar that
    // BASIC needs. The screen widget and the lamp row carry the same scar.
    //
    // Named, which is load-bearing, not politeness. A non-focusable widget builds no AccessKit
    // node of its own, and a painted caption is a shape rather than a widget — so without a
    // name the toolbar is invisible to a screen reader, and the snapshot test that reads that
    // tree would compare two empty strings and pass for ever.
    let label = match state.badge {
        Some(n) => format!("{caption} ({n} waiting)"),
        None => caption.to_owned(),
    };
    let (rect, response) = crate::drawn_button(ui, BUTTON, &label, Some(state.selected));

    if ui.is_rect_visible(rect) {
        let v = ui.style().interact_selectable(&response, state.selected);
        let painter = ui.painter();
        painter.rect(
            rect.expand(v.expansion),
            v.corner_radius,
            v.weak_bg_fill,
            v.bg_stroke,
            egui::StrokeKind::Inside,
        );
        let box_rect = egui::Rect::from_center_size(
            egui::pos2(rect.center().x, rect.top() + 3.0 + ICON_BOX / 2.0),
            egui::Vec2::splat(ICON_BOX),
        );
        painter.extend(icons::shapes(
            box_rect,
            v.fg_stroke.color,
            ui.visuals().window_fill,
            icon,
        ));
        // Clipped to its own button: a caption that a font lays out wider than the test
        // predicted is cut off rather than printed across its neighbour's icon.
        painter.with_clip_rect(rect).text(
            egui::pos2(rect.center().x, rect.bottom() - 2.0),
            egui::Align2::CENTER_BOTTOM,
            caption,
            egui::FontId::proportional(CAPTION),
            v.fg_stroke.color,
        );
        if let Some(n) = state.badge {
            badge(painter, egui::pos2(box_rect.right(), box_rect.top()), n);
        }
    }
    response
}

/// The count badge, centred on `at`: `n` in a warning-orange circle, "9+" past nine. Settings'
/// button wears it here, and Settings' own tabs for the changes waiting on each.
pub(crate) fn badge(painter: &egui::Painter, at: egui::Pos2, n: usize) {
    painter.circle_filled(at, BADGE_R, WARN);
    // ASCII, unlike the `•` this replaces — which shipped as a replacement box
    // in warning orange and was reported as "this red square".
    let text = if n > 9 {
        "9+".to_owned()
    } else {
        n.to_string()
    };
    painter.text(
        at,
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(BADGE_TEXT),
        egui::Color32::BLACK,
    );
}

/// What pressing a button asks for.
///
/// The bar hands one of these back rather than acting: the loop that draws the buttons
/// holds `ui` borrowed, and `self.session` cannot be touched from inside it — the same
/// reason `lamp_row` collects a tab and opens it afterwards.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Action {
    PauseResume,
    Reset,
    Power,
    SaveSlot,
    LoadSlot,
    WriteDisks,
    Screenshot,
    Settings,
    Editor,
    Fullscreen,
    Sidebar,
}

/// One button on the bar.
pub(crate) struct Item {
    pub(crate) icon: Icon,
    pub(crate) caption: &'static str,
    pub(crate) tip: &'static str,
    pub(crate) action: Action,
    pub(crate) state: State,
    /// Off when the action has nothing to act on; `tip` then explains what is missing.
    pub(crate) enabled: bool,
}

/// What sits on the bar, left to right.
pub(crate) enum Slot {
    /// A gap between groups.
    Gap(f32),
    /// The speed slider, its readout and the two speed buttons. Drawn by the window,
    /// because it is the one thing here made of ordinary egui widgets.
    Speed,
    /// Everything after this is pushed to the right-hand edge of the bar.
    Spring,
    Button(Item),
}

/// Everything the bar needs to know about the machine, and nothing else.
///
/// Deliberately not a `&MachineView`: that carries a kilobyte of video RAM and has no
/// `Default`, and a test about the order of the buttons should not have to build a
/// machine to ask. `lamps.rs` takes the same shape for the same reason.
#[derive(Clone, Copy, Default)]
pub(crate) struct Bar {
    pub(crate) paused: bool,
    pub(crate) fullscreen: bool,
    pub(crate) settings_open: bool,
    pub(crate) editor_open: bool,
    /// Whether the inspector shows beside the screen.
    pub(crate) sidebar_open: bool,
    /// Changes waiting on a restart, shown as a badge on Settings.
    pub(crate) pending: usize,
    /// Whether the Program pane's slot field holds a name. Without one, F6 and F7 do
    /// nothing, so the buttons that share their job must not pretend otherwise.
    pub(crate) slot_named: bool,
    /// Whether that slot holds a saved state. Load has nothing to put back without one.
    pub(crate) slot_exists: bool,
    /// Whether any mounted disk has changes that are not in its file yet.
    pub(crate) disks_dirty: bool,
}

/// The bar, in order.
///
/// The order is the point of this function, and the reason it is data rather than a run
/// of `ui.add` calls: `the_toolbar_is_in_its_documented_order` can then hold it still
/// without a window, a GL context or a machine.
///
/// It reads left to right as the machine does: **its switches** (Power, Reset, Pause),
/// **how fast it runs**, **what goes in and comes out**, **how the window is shown**, and
/// then, held against the right-hand edge, **the two windows you open beside it** — one to
/// write a program in, one to build the machine — and last **the sidebar**, where the media
/// folder, the storage, the program and the debugger are.
pub(crate) fn slots(bar: Bar) -> Vec<Slot> {
    let button = |icon, caption, tip, action, state, enabled| {
        Slot::Button(Item {
            icon,
            caption,
            tip,
            action,
            state,
            enabled,
        })
    };
    let plain = State::default();
    let held = |on| State {
        selected: on,
        badge: None,
    };

    vec![
        // The machine's own switches, in the order they sit on the hardware: the power
        // switch, the RESET button, and then stopping the thing where it stands.
        //
        // Neither Power nor Reset asks twice, and Pause is next to them. The bar this
        // replaced kept them apart on purpose — it recorded that Pause "sat directly
        // against Reset, which is a bad place for the boundary between 'carry on in a
        // moment' and 'lose everything'". They lead the bar here because that is how they
        // were asked for; the tooltips are what distinguish them at a glance.
        button(
            Icon::Power,
            "Power",
            "Power cycle: clears memory and restarts the ROM, unlike the RESET button",
            Action::Power,
            plain,
            true,
        ),
        button(
            Icon::Reset,
            "Reset",
            "F5 — the RESET button, a warm start",
            Action::Reset,
            plain,
            true,
        ),
        // Pause has no hotkey, so its tooltip must not invent one. A tip each: Resume kept
        // Pause's, which said what the other button did.
        button(
            if bar.paused { Icon::Play } else { Icon::Pause },
            if bar.paused { "Resume" } else { "Pause" },
            if bar.paused {
                "let the machine run again from where it stopped"
            } else {
                "stop the machine where it is; Resume picks it up in the same place"
            },
            Action::PauseResume,
            plain,
            true,
        ),
        Slot::Gap(GROUP_GAP),
        Slot::Speed,
        Slot::Gap(GROUP_GAP),
        // What goes in and comes out. The media folder is the sidebar's Media pane.
        button(
            Icon::StateSave,
            "Save",
            match bar.slot_named {
                true => {
                    "F6 — Save State into the slot named on the Program pane: kept in memory, \
                         and gone when the emulator closes"
                }
                false => crate::text::NAME_A_SLOT,
            },
            Action::SaveSlot,
            plain,
            bar.slot_named,
        ),
        button(
            Icon::StateLoad,
            "Load",
            match (bar.slot_named, bar.slot_exists) {
                (true, true) => "F7 — Load State: put back the state saved in that slot",
                (true, false) => "nothing saved in that slot yet: Save State first",
                (false, _) => crate::text::NAME_A_SLOT,
            },
            Action::LoadSlot,
            plain,
            bar.slot_named && bar.slot_exists,
        ),
        button(
            Icon::DiskWrite,
            "Write",
            match bar.disks_dirty {
                true => {
                    "save every disk with unsaved changes to the file it came from, without ejecting"
                }
                false => "nothing to write: every mounted disk matches its file",
            },
            Action::WriteDisks,
            plain,
            bar.disks_dirty,
        ),
        button(
            Icon::Camera,
            "Shot",
            "the machine's screen as a PNG, from video RAM rather than the window",
            Action::Screenshot,
            plain,
            true,
        ),
        Slot::Gap(GROUP_GAP),
        // How the window itself is shown, which is about neither the machine nor its
        // files, and so belongs with neither group.
        button(
            if bar.fullscreen {
                Icon::Contract
            } else {
                Icon::Expand
            },
            "Full",
            match bar.fullscreen {
                // Esc is BREAK on this machine, so the usual way out is not available.
                true => "leave full screen — Esc will not, because Esc is BREAK here",
                false => "fill the screen",
            },
            Action::Fullscreen,
            held(bar.fullscreen),
            true,
        ),
        // The windows, held against the right-hand edge with Settings last.
        Slot::Spring,
        button(
            Icon::Listing,
            // Not "Write": the disk button already has that caption, and
            // `every_button_reaches_the_accessibility_tree` compares the row by caption, so
            // two the same would make one of them unnameable to a screen reader.
            "Code",
            "F12 — the Assembler: write assembly, compile it, and run it here; Shift+F12 \
             opens its chat, where a model can read the machine and edit the source",
            Action::Editor,
            held(bar.editor_open),
            true,
        ),
        button(
            Icon::Gear,
            crate::text::SETTINGS,
            "F10 — Settings: the machine itself, its storage, its ROMs and how it is drawn",
            Action::Settings,
            State {
                selected: bar.settings_open,
                badge: (bar.pending > 0).then_some(bar.pending),
            },
            true,
        ),
        // Last: the inspector beside the screen, where the media folder, the storage, the
        // program and the debugger are.
        button(
            Icon::Sidebar,
            "Sidebar",
            "the inspector beside the screen: media, storage, the program and the debugger",
            Action::Sidebar,
            held(bar.sidebar_open),
            true,
        ),
    ]
}

/// The speed, in the six characters the bar has room for.
///
/// Neither `Speed::label` nor `Speed::spec` can be used here. `label` says
/// `"1x (authentic)"`, fourteen characters, which is what forced the bottom bar's
/// `{:<14}` padding and is most of the room this whole group has. Both fall back to
/// `format!("{r}x")` for any other ratio, and a slider drag produces `5.8333335x` — nine
/// characters and a different nine every frame. Two decimals is the widest this can get:
/// `20.00x` and `paused` are both six.
pub(crate) fn speed_caption(speed: trs80_host::Speed) -> String {
    use trs80_host::Speed;
    match speed {
        Speed::Paused => "paused".to_owned(),
        Speed::Unthrottled => "max".to_owned(),
        // The one ratio worth naming rather than measuring.
        Speed::Ratio(r) if (r - 1.0).abs() < 1e-9 => "1x".to_owned(),
        Speed::Ratio(r) => format!("{r:.2}x"),
    }
}

/// How wide a run of slots wants to be.
///
/// Test-only, like [`BUDGET`]: it predicts what egui will lay out so a test can object
/// to it, and decides nothing itself. The right-hand group is placed by a right-aligned
/// layout rather than by this arithmetic — measuring the gap by hand looked simpler and
/// was wrong by one item spacing, which wrapped the tail onto a clipped second row.
#[cfg(test)]
pub(crate) fn width(slots: &[Slot]) -> f32 {
    let items = slots.len() as f32;
    let widgets: f32 = slots
        .iter()
        .map(|s| match s {
            Slot::Gap(w) => *w,
            Slot::Speed => SPEED_W,
            Slot::Spring => 0.0,
            Slot::Button(_) => BUTTON.x,
        })
        .sum();
    // egui puts `item_spacing.x` between every pair, gaps included.
    widgets + ITEM_GAP * (items - 1.0)
}

impl App {
    /// What the bar, and the commands, know about the machine and the window this frame.
    pub(crate) fn bar(&self, view: &MachineView, ctx: &egui::Context) -> toolbar::Bar {
        toolbar::Bar {
            paused: view.paused,
            fullscreen: is_fullscreen(ctx),
            settings_open: self.show_settings,
            editor_open: self.show_editor,
            sidebar_open: self.window.sidebar,
            pending: self.model.changes().len(),
            // F6 and F7 do nothing without a name, so the buttons that share their job
            // must not look ready when they are not.
            slot_named: !self.program.slot_name.trim().is_empty(),
            slot_exists: {
                let slot = self.program.slot_name.trim().to_string();
                self.session
                    .try_with(move |ctx| ctx.checkpoints.contains_key(&slot))
                    .unwrap_or(false)
            },
            disks_dirty: view.disk.drives.iter().flatten().any(|d| d.dirty),
        }
    }

    /// Six lamps saying what this machine has and what is in it.
    ///
    /// In their own `horizontal` inside the bar's `horizontal_wrapped`, so the six wrap
    /// as one group. Six independent labels would happily break 4/2 at some window
    /// widths and stop reading as a row.
    ///
    /// `+EI` stays beside them. It answers a different question — whether there is an
    /// Expansion Interface at all — and a machine with one fitted but nothing on it
    /// would otherwise show four dim lamps and no way to tell that case from a bare
    /// keyboard unit.
    /// The bar of actions across the top of the window.
    ///
    /// The order lives in `toolbar::slots`, as data, so it can be held still by a test
    /// without a window. This walks it and draws it.
    ///
    /// Like `lamp_row` below, it collects what was pressed and acts *after* the loop: the
    /// closure holds `ui` borrowed, and `self.session` cannot be touched from inside it.
    pub(crate) fn toolbar_ui(
        &mut self,
        ui: &mut egui::Ui,
        view: &MachineView,
        facts: &commands::Facts,
    ) {
        let bar = facts.bar;

        let mut fired: Option<toolbar::Action> = None;
        // One button, drawn and asked whether it was pressed.
        let press = |ui: &mut egui::Ui, item: toolbar::Item, fired: &mut Option<_>| {
            let hit = ui
                .add_enabled_ui(item.enabled, |ui| {
                    toolbar::icon_button(ui, item.icon, item.caption, item.state)
                })
                .inner;
            // The same text either way: when the button is off, the tip is what is
            // missing, and that is exactly when it is worth reading. A shortcut is named in
            // front of it, as the function keys are.
            let said = commands::tip(commands::Command::from(item.action), item.tip);
            tip(ui, &hit, &said);
            if hit.clicked() {
                *fired = Some(item.action);
            }
        };

        // Wrapped, not a plain `horizontal`, for the reason the bottom bar records: a
        // plain one clips whatever runs past the right edge, silently, and a button you
        // cannot reach is worse than a row that wraps. `the_toolbar_fits_the_window_it_
        // opens_in` keeps it on one row at the size the window opens.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = toolbar::ITEM_GAP;
            // Everything after the spring is held against the right-hand edge. Collected
            // rather than drawn in place: a right-aligned run has to be laid out from its
            // own end, so it cannot be emitted button by button as the row is filled.
            let mut tail: Vec<toolbar::Item> = Vec::new();
            let mut past_spring = false;

            // A new row before anything that does not fit what is left of this one. The row
            // cannot wrap these itself: each is drawn in a child `Ui` (`add_enabled_ui`, the
            // speed group's own layout), placed where the cursor is, so below the one-row
            // width they ran past the edge of the window and over the group beside them.
            let fit = |ui: &mut egui::Ui, width: f32| {
                if ui.available_size_before_wrap().x < width {
                    ui.end_row();
                }
            };
            for slot in toolbar::slots(bar) {
                match slot {
                    toolbar::Slot::Spring => past_spring = true,
                    toolbar::Slot::Gap(w) => ui.add_space(w),
                    toolbar::Slot::Speed => {
                        fit(ui, toolbar::SPEED_W);
                        self.speed_group(ui, view);
                    }
                    toolbar::Slot::Button(item) if past_spring => tail.push(item),
                    toolbar::Slot::Button(item) => {
                        fit(ui, toolbar::BUTTON.x);
                        press(ui, item, &mut fired);
                    }
                }
            }

            if !tail.is_empty() {
                // On a row of its own when what is left of this one cannot hold it. Laid out
                // from the right in too little room, it ran back over Shot and Full: between
                // about 650 and 790 points the two groups were drawn over each other.
                fit(ui, toolbar::run_width(tail.len()) + toolbar::ITEM_GAP);
                // `right_to_left` claims what is left of the row and fills it from the
                // right, so the last button ends at the window's edge however wide the
                // window is. Measuring the gap by hand instead does not survive: the
                // spacing egui adds after the gap makes the tail a hair too wide for what
                // is left, and it wraps to a second row that the panel's height clips
                // away — which looks exactly like the buttons having been deleted.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = toolbar::ITEM_GAP;
                    // Reversed, because the first one added here is the rightmost.
                    for item in tail.into_iter().rev() {
                        press(ui, item, &mut fired);
                    }
                });
            }
        });

        if let Some(action) = fired {
            self.toolbar_action(action, view, ui.ctx());
        }
    }

    /// The speed slider, its readout and the two speed buttons.
    ///
    /// Stacked into two short rows rather than laid along the bar. In one row this group
    /// is about 250 points wide, and the bar has 782 for everything; stacked it is
    /// [`toolbar::SPEED_W`], and that difference is what lets the whole toolbar sit on one
    /// row at the size the window opens.
    ///
    /// The slider drops the `.text("speed")` it carried on the status bar: on a row of
    /// captioned buttons its position says what it is, and the label cost 40 points.
    pub(crate) fn speed_group(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        ui.allocate_ui_with_layout(
            egui::vec2(toolbar::SPEED_W, toolbar::BUTTON.y),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.spacing_mut().slider_width = toolbar::SPEED_W - 24.0;
                // The rail is painted in `widgets.inactive.bg_fill`, which is the colour
                // the bar itself is now filled with — so the slider lost its track and
                // became a handle floating on nothing. `extreme_bg_color` is what egui
                // uses for the inside of a text box: an inset groove, which is exactly
                // what a rail should look like against a raised bar.
                ui.visuals_mut().widgets.inactive.bg_fill = ui.visuals().extreme_bg_color;
                let mut ratio = match view.speed {
                    Speed::Ratio(r) => r,
                    // `max` and `paused` are not points on this scale. The handle parks at
                    // 1x, dimmed, and the Max button below is shown chosen: the handle alone
                    // said 1x while the machine ran flat out.
                    _ => 1.0,
                };
                let in_use = toolbar::slider_in_use(view.speed, view.paused);
                if ui
                    .scope(|ui| {
                        if !in_use {
                            ui.multiply_opacity(0.45);
                        }
                        ui.add(
                            egui::Slider::new(
                                &mut ratio,
                                trs80_host::Speed::SLIDER_LOW..=trs80_host::Speed::SLIDER_HIGH,
                            )
                            .logarithmic(true)
                            .show_value(false)
                            // Fill the rail up to the handle. Two cues rather than one:
                            // the groove says "there is a track here" and the fill says
                            // "and it is set this far along".
                            .trailing_fill(true),
                        )
                    })
                    .inner
                    .on_hover_text(if view.paused {
                        "paused: moving this resumes the machine at the speed it is set to"
                    } else if !in_use {
                        "running at Max, which is not on this scale: moving this sets a speed again"
                    } else {
                        "speed — F1 quarter · F2 authentic · F3 four times · F4 unthrottled"
                    })
                    .changed()
                {
                    self.speed_to(Speed::Ratio(ratio), None);
                }
                ui.horizontal(|ui| {
                    // Padded in a monospace font so the two buttons beside it hold still
                    // while the slider is being dragged.
                    ui.monospace(format!("{:<6}", toolbar::speed_caption(view.speed)))
                        .on_hover_text(format!(
                            "{} — the MHz on the status bar is what it is actually managing",
                            view.speed.label()
                        ));
                    // Shown chosen when they are the speed, so the three states read at a glance:
                    // a ratio on the slider, 1x, or Max.
                    // egui's Button draws `selected` but does not say it, so each says so itself.
                    let chosen = |r: &egui::Response, on: bool, name: &str| {
                        r.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::Button,
                                r.enabled(),
                                on,
                                name,
                            )
                        });
                    };
                    let authentic = matches!(view.speed, Speed::Ratio(r) if r == 1.0);
                    let one = ui.add(egui::Button::new("1x").small().selected(authentic));
                    chosen(&one, authentic, "1x");
                    if one
                        .on_hover_text("F2 — the authentic speed, 1.774 MHz")
                        .clicked()
                    {
                        self.speed_to(Speed::AUTHENTIC, speed_said(Speed::AUTHENTIC));
                    }
                    let max = matches!(view.speed, Speed::Unthrottled);
                    let flat_out = ui.add(egui::Button::new("Max").small().selected(max));
                    chosen(&flat_out, max, "Max");
                    if flat_out
                        .on_hover_text("F4 — as fast as this computer can run it")
                        .clicked()
                    {
                        self.speed_to(Speed::Unthrottled, speed_said(Speed::Unthrottled));
                    }
                });
            },
        );
    }

    /// Carry out what a toolbar button asked for: its command.
    pub(crate) fn toolbar_action(
        &mut self,
        action: toolbar::Action,
        view: &MachineView,
        ctx: &egui::Context,
    ) {
        self.run(commands::Command::from(action), view, ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{self, said};

    /// Media has a picture of its own and names the RetroStore it also holds; Pause and Resume
    /// each say what they do; Write with nothing to write says so plainly. Media borrowed the
    /// cassette lamp's picture, Resume kept Pause's tip, and Write's was a double negative.
    #[test]
    fn each_button_says_what_it_does() {
        let item = |bar: Bar, action: Action| {
            slots(bar)
                .into_iter()
                .find_map(|s| match s {
                    Slot::Button(i) if i.action == action => Some(i),
                    _ => None,
                })
                .unwrap()
        };
        let sidebar = item(Bar::default(), Action::Sidebar);
        assert_eq!(sidebar.icon, Icon::Sidebar);
        assert!(sidebar.tip.contains("media"), "{}", sidebar.tip);
        let pause = item(Bar::default(), Action::PauseResume);
        let paused = Bar {
            paused: true,
            ..Bar::default()
        };
        assert_ne!(pause.tip, item(paused, Action::PauseResume).tip);
        let write = item(Bar::default(), Action::WriteDisks);
        assert!(!write.tip.contains("not in"), "{}", write.tip);
    }

    /// Each window goes by one name in its button, its menu item and its tips: "Settings" and
    /// "Assembler". Settings' window is titled with the tab it shows, as a Mac's is. Setup was "Setup", "TRS-80 — machine setup" and "Machine
    /// setup", though it holds General, Display and Input; the assembler was "Code",
    /// "TRS-80 assembler" and "Assembler".
    #[test]
    fn each_window_goes_by_one_name() {
        let item = |action: Action| {
            slots(Bar::default())
                .into_iter()
                .find_map(|s| match s {
                    Slot::Button(i) if i.action == action => Some(i),
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!(item(Action::Settings).caption, crate::text::SETTINGS);
        assert!(item(Action::Editor).tip.contains(crate::text::ASSEMBLER));
        assert!(crate::commands::Command::Settings
            .spec()
            .title
            .starts_with(crate::text::SETTINGS));
        for tab in crate::settings::window::Tab::ALL {
            assert!(
                !tab.title().to_lowercase().contains("setup"),
                "{}",
                tab.title()
            );
        }
        let editor = crate::editor::Editor::default();
        assert!(
            editor.title().starts_with(crate::text::ASSEMBLER),
            "{}",
            editor.title()
        );
        assert!(!crate::text::SETTINGS_WAITING.contains("Setup"));
    }

    /// The pending badge is large enough to read: its text at least 10 points, and "9+" inside
    /// its circle. It was 8 points in a 12-point circle.
    #[test]
    fn the_pending_badge_can_be_read() {
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |_| {});
        let wide = ctx.fonts(|f| {
            "9+".chars()
                .map(|c| f.glyph_width(&egui::FontId::proportional(BADGE_TEXT), c))
                .sum::<f32>()
        });
        const { assert!(BADGE_TEXT >= 10.0) };
        assert!(
            wide <= 2.0 * BADGE_R - 2.0,
            "{wide} in a {} circle",
            2.0 * BADGE_R
        );
    }

    /// What the bar reads as, left to right, with `|` for a gap.
    fn reading(bar: Bar) -> String {
        slots(bar)
            .iter()
            .map(|s| match s {
                Slot::Gap(_) => "|".to_owned(),
                Slot::Speed => "speed".to_owned(),
                Slot::Spring => ">>".to_owned(),
                Slot::Button(i) => i.caption.to_owned(),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The band under a unified title bar moves the window when dragged and zooms it on a
    /// double-click, as a title bar does; in full screen there is none.
    #[test]
    fn the_title_band_drags_and_zooms_the_window() {
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(600.0, 80.0))
            .build_ui(|ui| {
                assert!(title_band(ui, false).is_none(), "full screen has no band");
                title_band(ui, true);
            });
        h.run();
        let at = egui::pos2(300.0, 10.0);
        let commands = |h: &egui_kittest::Harness<'_>| {
            let out = &h.output().viewport_output;
            out.get(&egui::ViewportId::ROOT)
                .map(|v| v.commands.clone())
                .unwrap_or_default()
        };
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut zoomed = false;
        for _ in 0..2 {
            h.input_mut().events.push(egui::Event::PointerMoved(at));
            h.input_mut().events.push(button(true));
            h.input_mut().events.push(button(false));
            h.step();
            zoomed |= commands(&h).contains(&egui::ViewportCommand::Maximized(true));
        }
        assert!(zoomed, "a double-click zooms the window");
        h.input_mut().events.push(button(true));
        h.step();
        h.input_mut()
            .events
            .push(egui::Event::PointerMoved(at + egui::vec2(40.0, 0.0)));
        h.step();
        let dragged = commands(&h).contains(&egui::ViewportCommand::StartDrag);
        assert!(dragged, "dragging the band moves the window");
    }

    /// The order the module doc argues for, held still.
    ///
    /// This is the whole point of the change — "arrange them in logical order" — and
    /// without it the arrangement is one careless edit from drifting back into the order
    /// things were added in, which is how the status bar got the way it was.
    #[test]
    fn the_toolbar_is_in_its_documented_order() {
        assert_eq!(
            reading(Bar::default()),
            "Power Reset Pause | speed | Save Load Write Shot | Full >> Code Settings Sidebar"
        );
    }

    /// The ends of the bar are where they were asked to be.
    ///
    /// The machine's own switches lead, in hardware order — Power, then RESET, then
    /// stopping it where it stands — and the two windows are held at the right-hand edge,
    /// with the sidebar's toggle after them, last. Both ends are a deliberate choice rather than a consequence of
    /// the order things were added, which is the whole reason this file exists.
    ///
    /// Worth knowing when changing it: neither Power nor Reset asks for confirmation, and
    /// Pause is now next to them. The bar this replaced kept them apart for exactly that
    /// reason.
    #[test]
    fn the_ends_of_the_bar_are_where_they_were_asked_to_be() {
        let read = reading(Bar::default());
        let words: Vec<&str> = read.split(' ').collect();
        assert_eq!(&words[..3], &["Power", "Reset", "Pause"], "in {read:?}");
        assert_eq!(
            words.last(),
            Some(&"Sidebar"),
            "the sidebar's toggle goes last in {read:?}"
        );
        assert_eq!(
            words[words.len() - 2],
            "Settings",
            "Settings sits just before it in {read:?}"
        );
        // And they are pushed there, not merely last in the list.
        assert!(
            words.contains(&">>"),
            "the two windows should be held to the right-hand edge: {read:?}"
        );
    }

    /// Pausing changes the word and the icon together.
    ///
    /// They are read as one control, and a Pause button that says "Pause" while showing a
    /// play triangle is worse than either half alone.
    #[test]
    fn pausing_changes_both_the_icon_and_the_word() {
        let running = slots(Bar::default());
        let paused = slots(Bar {
            paused: true,
            ..Bar::default()
        });
        // By action rather than by position: this test is about the button, not about
        // where in the bar it happens to sit.
        let pause = |s: Vec<Slot>| {
            s.into_iter()
                .find_map(|s| match s {
                    Slot::Button(i) if i.action == Action::PauseResume => Some((i.icon, i.caption)),
                    _ => None,
                })
                .expect("a pause button")
        };
        assert_eq!(pause(running), (Icon::Pause, "Pause"));
        assert_eq!(pause(paused), (Icon::Play, "Resume"));
    }

    /// Find a button by its action.
    fn find(bar: Bar, want: Action) -> Item {
        slots(bar)
            .into_iter()
            .find_map(|s| match s {
                Slot::Button(i) if i.action == want => Some(i),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no button for {want:?}"))
    }

    /// A button with nothing to act on is off, and its tooltip says what is missing.
    ///
    /// The Program pane disables Save when the slot field is empty, and the F6 and F7 keys
    /// do nothing in that state — so a toolbar button that looked ready and then failed
    /// would be the only thing in the window claiming otherwise. Write disks is the same
    /// argument with a sharper edge: with nothing mounted it used to report "disks written
    /// back" having written nothing.
    #[test]
    fn a_button_with_nothing_to_act_on_is_off_and_says_why() {
        let idle = Bar::default();
        for action in [Action::SaveSlot, Action::LoadSlot, Action::WriteDisks] {
            let item = find(idle, action);
            assert!(!item.enabled, "{action:?} should be off with nothing to do");
            assert!(
                !item.tip.is_empty(),
                "{action:?} should explain what is missing"
            );
        }

        let ready = Bar {
            slot_named: true,
            slot_exists: true,
            disks_dirty: true,
            ..Bar::default()
        };
        for action in [Action::SaveSlot, Action::LoadSlot, Action::WriteDisks] {
            assert!(
                find(ready, action).enabled,
                "{action:?} should be on once there is something to do"
            );
        }
        // The two tooltips differ, or the disabled one is not explaining anything.
        assert_ne!(
            find(idle, Action::WriteDisks).tip,
            find(ready, Action::WriteDisks).tip
        );
    }

    /// Load is off while the slot holds nothing, and says so: it was on whenever a slot was
    /// named, where Settings' button already wanted something saved there. Both tips say the
    /// state is kept in memory and gone when the emulator closes.
    #[test]
    fn load_waits_for_something_saved() {
        let named = Bar {
            slot_named: true,
            ..Bar::default()
        };
        let load = find(named, Action::LoadSlot);
        assert!(!load.enabled, "nothing is saved in the slot yet");
        assert!(load.tip.contains("nothing saved"), "{}", load.tip);
        let saved = Bar {
            slot_named: true,
            slot_exists: true,
            ..Bar::default()
        };
        assert!(find(saved, Action::LoadSlot).enabled);
        let save = find(saved, Action::SaveSlot).tip;
        assert!(save.contains("in memory"), "{save}");
        assert!(save.contains("Save State"), "{save}");
        assert!(find(saved, Action::LoadSlot).tip.contains("Load State"));
    }

    /// No tooltip promises a key that does not exist.
    ///
    /// Pause, Power, Write disks and Screenshot have no hotkey — `hotkeys` handles F1 to
    /// F10 and none of them is one of these. A tooltip naming an F-key for them would be
    /// documentation of a feature that is not there, which is worse than saying nothing.
    #[test]
    fn no_tooltip_invents_a_hotkey() {
        let bar = Bar {
            slot_named: true,
            slot_exists: true,
            disks_dirty: true,
            ..Bar::default()
        };
        for action in [
            Action::PauseResume,
            Action::Power,
            Action::WriteDisks,
            Action::Screenshot,
        ] {
            let tip = find(bar, action).tip;
            let invented = tip
                .as_bytes()
                .windows(2)
                .any(|w| w[0] == b'F' && w[1].is_ascii_digit());
            assert!(
                !invented,
                "{action:?} has no hotkey, but its tip says {tip:?}"
            );
        }
        // And the ones that do have a key say so, or the rule above is vacuous.
        for (action, key) in [
            (Action::Reset, "F5"),
            (Action::Settings, "F10"),
            (Action::SaveSlot, "F6"),
            (Action::LoadSlot, "F7"),
        ] {
            let tip = find(bar, action).tip;
            assert!(tip.contains(key), "{action:?} should name {key}: {tip:?}");
        }
    }

    /// The bar fits the window it opens in, on one row.
    ///
    /// Both halves are checked, because either one alone is a half-truth: that the
    /// buttons fit the budget, and that the budget fits the window the emulator actually
    /// opens. egui's defaults do not fit here — `item_spacing.x` alone is 8, which over
    /// this many widgets is more than the slack — so the bar sets its own spacing, and
    /// this is what stops a twelfth button or a wider one from silently wrapping the row.
    #[test]
    fn the_toolbar_fits_the_window_it_opens_in() {
        let wide = width(&slots(Bar {
            // The widest the bar ever gets: "Resume" is longer than "Pause", and a badge
            // costs nothing in layout.
            paused: true,
            ..Bar::default()
        }));
        assert!(
            wide <= BUDGET,
            "the toolbar wants {wide} points and the budget is {BUDGET}"
        );
        let window = trs80_core::video::SCREEN_W as f32 * crate::PIXEL_ASPECT * 4.0;
        // A top panel's frame takes 8 points at each side.
        assert!(
            BUDGET <= window - 16.0,
            "the budget is {BUDGET} but the window opens {window} wide"
        );
    }

    /// With the sidebar shown the bar spans the screen and the sidebar beside it, and it still
    /// fits on one row in the window the emulator opens, at every scale it opens at.
    #[test]
    fn the_toolbar_fits_with_the_sidebar_shown_and_hidden() {
        let wide = width(&slots(Bar {
            paused: true,
            sidebar_open: true,
            ..Bar::default()
        }));
        for beside in [0.0, crate::window_state::SIDEBAR_WIDTH] {
            let window = crate::window_at(4.0, beside).x;
            assert!(
                wide <= window - 16.0,
                "the toolbar wants {wide} points in a window {window} wide"
            );
        }
    }

    /// The speed readout never outgrows the space the bar measured for it.
    ///
    /// It is a monospace field in a fixed-width group, so a seventh character does not
    /// wrap — it shoves the two buttons beside it sideways, every frame, for as long as
    /// the slider is moving. That is the fault the bottom bar's padding existed to stop.
    #[test]
    fn the_speed_readout_stays_six_characters() {
        use trs80_host::Speed;
        let mut widest = String::new();
        for speed in [
            Speed::Paused,
            Speed::Unthrottled,
            Speed::AUTHENTIC,
            Speed::Ratio(0.1),
            Speed::Ratio(0.25),
            Speed::Ratio(4.0),
            // The extremes of the slider, and the kind of value a drag lands on.
            Speed::Ratio(20.0),
            Speed::Ratio(5.833_333_5),
            Speed::Ratio(19.999_999),
        ] {
            let text = speed_caption(speed);
            assert!(
                text.chars().count() <= 6,
                "{speed:?} renders as {text:?}, which is {} characters",
                text.chars().count()
            );
            if text.len() > widest.len() {
                widest = text;
            }
        }
        // And it really does use the room, or the field is padded wider than it needs.
        assert_eq!(widest.chars().count(), 6, "widest was {widest:?}");
    }

    /// Every caption fits on its button, measured with the fonts that will draw it: egui's own,
    /// and on a Mac the system's, which the window draws with there.
    ///
    /// The caption is painted rather than laid out as a widget, so egui will not shrink
    /// or wrap it — an over-long one would print across the next button's icon. It is
    /// clipped as a backstop; this is what turns the mistake into a failing test instead.
    #[test]
    fn every_caption_fits_its_button() {
        use crate::theme::{font_definitions, Fonts};
        for fonts in [Fonts::Builtin, Fonts::System] {
            captions_fit(fonts, font_definitions(fonts));
        }
    }

    fn captions_fit(fonts: crate::theme::Fonts, defs: egui::FontDefinitions) {
        let ctx = egui::Context::default();
        ctx.set_fonts(defs);
        // One empty pass builds the font atlas; `Context::fonts` panics before it, and
        // `run` is `#[must_use]`, so the result has to be bound for CI's `-D warnings`.
        let _ = ctx.run(Default::default(), |_| {});
        // Both states, so "Resume" is measured as well as "Pause".
        for paused in [false, true] {
            for slot in slots(Bar {
                paused,
                ..Bar::default()
            }) {
                let Slot::Button(item) = slot else { continue };
                let w = ctx.fonts(|f| {
                    f.layout_no_wrap(
                        item.caption.to_owned(),
                        egui::FontId::proportional(CAPTION),
                        egui::Color32::WHITE,
                    )
                    .size()
                    .x
                });
                assert!(
                    w <= BUTTON.x - 4.0,
                    "{fonts:?}: the caption {:?} is {w} points wide and the button is {}",
                    item.caption,
                    BUTTON.x
                );
            }
        }
    }

    /// Every button reaches the accessibility tree, with its caption on it.
    ///
    /// This is the one that makes `widget_info` in `icon_button` load-bearing rather than
    /// decorative. A `Sense::CLICK` widget builds no node by itself and a painted caption
    /// is a shape, not a widget — so without that call a screen reader finds an empty
    /// toolbar, and so would the snapshot test that reads the same tree.
    #[test]
    fn every_button_reaches_the_accessibility_tree() {
        let bar = Bar {
            pending: 3,
            slot_named: true,
            disks_dirty: true,
            ..Bar::default()
        };
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(900.0, 80.0))
            .build_ui(|ui| {
                ui.horizontal(|ui| {
                    for slot in slots(bar) {
                        if let Slot::Button(item) = slot {
                            icon_button(ui, item.icon, item.caption, item.state);
                        }
                    }
                });
            });
        harness.run();

        let found = crate::testkit::labels(&harness, crate::testkit::button);
        assert_eq!(
            found,
            vec![
                "Power",
                "Reset",
                "Pause",
                "Save",
                "Load",
                "Write",
                "Shot",
                "Full",
                "Code",
                "Settings (3 waiting)",
                "Sidebar",
            ],
            "the buttons should be in the tree, in order, with their captions"
        );
    }
    /// Running at Max, the Max button is shown chosen and the slider is not in use; at 1x, the
    /// 1x button is. The slider's handle sat at 1x whatever the speed, and nothing was chosen.
    #[test]
    fn the_speed_control_shows_which_speed_is_chosen() {
        use egui_kittest::kittest::{NodeT as _, Queryable};
        let mut app = crate::testkit::app(
            trs80_core::MachineConfig::base_16k(),
            trs80_host::Speed::Paused,
        );
        let mut view = (**app.session.view()).clone();
        view.paused = false;
        for (speed, chosen, other) in [
            (Speed::Unthrottled, "Max", "1x"),
            (Speed::AUTHENTIC, "1x", "Max"),
        ] {
            view.speed = speed;
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(300.0, 80.0))
                .build_ui(|ui| app.speed_group(ui, &view));
            harness.run();
            let is = |label: &str| harness.get_by_label(label).accesskit_node().toggled();
            use egui::accesskit::Toggled;
            assert_eq!(is(chosen), Some(Toggled::True), "{speed:?}: {chosen}");
            assert_eq!(is(other), Some(Toggled::False), "{speed:?}: {other}");
        }
        assert!(!toolbar::slider_in_use(Speed::Unthrottled, false));
        assert!(!toolbar::slider_in_use(Speed::AUTHENTIC, true));
        assert!(toolbar::slider_in_use(Speed::AUTHENTIC, false));
        app.session.shutdown();
    }

    /// The rectangle of every button a harness drew, by its label.
    fn button_rects<S>(harness: &egui_kittest::Harness<'_, S>) -> Vec<(String, egui::Rect)> {
        use egui_kittest::kittest::NodeT as _;
        harness
            .root()
            .children_recursive()
            .filter(|n| testkit::button(&n.accesskit_node()))
            .map(|n| (n.accesskit_node().label().unwrap_or_default(), n.rect()))
            .collect()
    }

    /// Every button inside `width`, and no two drawn over each other.
    fn assert_laid_out(rects: &[(String, egui::Rect)], width: f32, what: &str) {
        assert!(!rects.is_empty(), "{what}: no buttons drawn");
        for (i, (a, ra)) in rects.iter().enumerate() {
            assert!(
                ra.left() >= -0.5 && ra.right() <= width + 0.5,
                "{what} at {width}: {a} at {ra:?} is outside the window"
            );
            for (b, rb) in &rects[i + 1..] {
                assert!(
                    !ra.shrink(0.5).intersects(rb.shrink(0.5)),
                    "{what} at {width}: {a} {ra:?} is drawn over {b} {rb:?}"
                );
            }
        }
    }

    /// The toolbar never draws one button over another, however wide the window. Its
    /// right-hand group was laid out from the right in whatever room the row had left, and
    /// between about 650 and 790 points that ran it back over Shot and Full.
    #[test]
    fn the_toolbar_never_draws_one_button_over_another() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        let view = (**app.session.view()).clone();
        for width in [MIN_WINDOW.x, 600.0, 660.0, 720.0, 780.0, 800.0] {
            let rects = {
                let mut harness = egui_kittest::Harness::builder()
                    .with_size(egui::vec2(width, 200.0))
                    .build_ui(|ui| {
                        let facts = app.facts(&view, ui.ctx());
                        app.toolbar_ui(ui, &view, &facts)
                    });
                harness.run();
                button_rects(&harness)
            };
            assert_laid_out(&rects, width, "toolbar");
        }
        app.session.shutdown();
    }

    /// A speed control that resumes a paused machine says so. Every one of them resumes it (the
    /// slider, 1x, Max and F1 to F4), and only the F-keys said anything, never that the machine
    /// was running again.
    #[test]
    fn a_speed_control_that_resumes_the_machine_says_so() {
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Paused);
        assert!(app.session.view().paused);
        app.speed_to(Speed::Ratio(4.0), Some("four times speed"));
        assert_eq!(said(&app), "resumed at 4x");
        for _ in 0..500 {
            if !app.session.view().paused {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        // Running already, each says what it always said: the F-keys their speed, the slider
        // and the two buttons nothing.
        app.speed_to(Speed::AUTHENTIC, Some("authentic 1.774 MHz"));
        assert_eq!(said(&app), "authentic 1.774 MHz");
        app.status = None;
        app.speed_to(Speed::Unthrottled, None);
        assert!(app.status.is_none(), "{}", said(&app));
        app.session.shutdown();
    }

    /// The toolbar's 1x and Max say what F2 and F4 say: they changed the speed without a word.
    #[test]
    fn the_speed_buttons_say_what_the_keys_say() {
        use egui_kittest::kittest::Queryable;
        let mut app = testkit::app(trs80_core::MachineConfig::base_16k(), Speed::Ratio(0.25));
        let press = |app: &mut App, label: &str| {
            let view = (**app.session.view()).clone();
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(300.0, 80.0))
                .build_ui(|ui| app.speed_group(ui, &view));
            harness.run();
            harness.get_by_label(label).click();
            harness.run();
        };
        press(&mut app, "1x");
        assert_eq!(said(&app), "authentic 1.774 MHz");
        press(&mut app, "Max");
        assert_eq!(said(&app), "unthrottled");
        app.session.shutdown();
    }
}
