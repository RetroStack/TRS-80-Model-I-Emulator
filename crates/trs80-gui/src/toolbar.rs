//! The row of buttons across the top of the window, and the icons on them.
//!
//! Every active control used to live in the bottom status bar, interleaved with the
//! readouts: twelve things you press and ten things you read, in one strip of small text
//! at the bottom edge. Nothing about the arrangement said which was which. The actions
//! are up here now and the bottom is a readout.
//!
//! # Why the icons are drawn and not typed
//!
//! egui reaches four bundled fonts, and the icon-like characters in them are split
//! between `NotoEmoji` (colourless pictographs, drawn 19% smaller than everything else)
//! and `emoji-icon-font`. Both are a hazard here. `lamps.rs:73-80` records the field
//! report: a glyph that exists only in `emoji-icon-font` "did not render at all for the
//! person who asked for these" — and `has_glyph` said it was present, so the crate's own
//! gate could not catch it. A drawn icon has no font to be missing from, scales with the
//! button rather than with a font's metrics, and takes the widget's colour so it follows
//! the theme and the hover state for nothing.
//!
//! # Why `shapes` returns a `Vec` instead of painting
//!
//! `egui::Painter` is write-only — there is no way to ask it what was added. Returning
//! the shapes means a test can assert that an icon drew something and that it stayed
//! inside its box, with no context, no frame and no GL. `paint` is then one line.

use crate::WARN;

/// A drawn icon.
///
/// Three are drawn as hardware rather than as symbols, because this is a machine with
/// that hardware on the desk beside it: [`Icon::Cassette`] is a tape shell with two
/// reels, [`Icon::DiskWrite`] a floppy, and [`Icon::Chip`] a 14-pin IC.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Icon {
    Pause,
    Play,
    Reset,
    Power,
    Cassette,
    StateSave,
    StateLoad,
    DiskWrite,
    Camera,
    Gear,
    Chip,
    Expand,
    Contract,
}

impl Icon {
    /// Every icon, so a test can walk them and the `match` in [`shapes`] cannot rot.
    #[cfg(test)]
    pub(crate) const ALL: [Icon; 13] = [
        Icon::Pause,
        Icon::Play,
        Icon::Reset,
        Icon::Power,
        Icon::Cassette,
        Icon::StateSave,
        Icon::StateLoad,
        Icon::DiskWrite,
        Icon::Camera,
        Icon::Gear,
        Icon::Chip,
        Icon::Expand,
        Icon::Contract,
    ];
}

/// The size of one button. Wide enough for a five-character caption at [`CAPTION`],
/// which `every_caption_fits_its_button` holds us to.
pub(crate) const BUTTON: egui::Vec2 = egui::vec2(40.0, 46.0);
/// The square the icon is drawn in, at the top of the button.
pub(crate) const ICON_BOX: f32 = 22.0;
/// The caption, under the icon. Small on purpose: it names a button whose icon has
/// already said what it is, and the tooltip carries the sentence.
pub(crate) const CAPTION: f32 = 9.0;
/// How thick every line in every icon is. One value, so the set looks like a set.
pub(crate) const STROKE: f32 = 1.5;
/// Between buttons. egui's default is 8, which this bar cannot afford — see [`BUDGET`].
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

/// A point inside an icon's box, in fractions of it, y downwards.
///
/// Every icon below is written in these fractions and carries no pixel size, so the set
/// scales together if [`ICON_BOX`] ever changes.
fn u(r: egui::Rect, x: f32, y: f32) -> egui::Pos2 {
    egui::pos2(r.min.x + r.width() * x, r.min.y + r.height() * y)
}

/// Points along a circle, for the icons that need an arc.
///
/// epaint has no arc primitive — `circle_stroke` is closed and there is nothing between.
/// Angles in degrees, zero at three o'clock, increasing clockwise because y points down.
fn arc(centre: egui::Pos2, radius: f32, from: f32, to: f32, steps: usize) -> Vec<egui::Pos2> {
    (0..=steps)
        .map(|i| {
            let t = from + (to - from) * i as f32 / steps as f32;
            let a = t.to_radians();
            egui::pos2(centre.x + radius * a.cos(), centre.y + radius * a.sin())
        })
        .collect()
}

/// A two-segment arrowhead at `tip`, opening back along `angle` (degrees).
fn head(tip: egui::Pos2, angle: f32, len: f32, stroke: egui::Stroke) -> Vec<egui::Shape> {
    [angle - 140.0, angle + 140.0]
        .iter()
        .map(|a| {
            let r = a.to_radians();
            egui::Shape::line_segment(
                [
                    tip,
                    egui::pos2(tip.x + len * r.cos(), tip.y + len * r.sin()),
                ],
                stroke,
            )
        })
        .collect()
}

/// A floppy disk, used by two icons that differ only in what is drawn over it.
fn floppy(r: egui::Rect, stroke: egui::Stroke) -> Vec<egui::Shape> {
    vec![
        egui::Shape::rect_stroke(
            egui::Rect::from_min_max(u(r, 0.14, 0.14), u(r, 0.86, 0.86)),
            egui::CornerRadius::same(1),
            stroke,
            egui::StrokeKind::Inside,
        ),
        // The shutter, at the top, which is the half of a 3.5" disk everyone pictures.
        egui::Shape::rect_filled(
            egui::Rect::from_min_max(u(r, 0.38, 0.14), u(r, 0.62, 0.36)),
            egui::CornerRadius::ZERO,
            stroke.color,
        ),
    ]
}

/// What one icon is made of.
///
/// `bg` is only ever used to knock a hole in something — the gear's hub, the tray's
/// mouth — so a line does not show through a shape that should cover it.
pub(crate) fn shapes(
    r: egui::Rect,
    colour: egui::Color32,
    bg: egui::Color32,
    icon: Icon,
) -> Vec<egui::Shape> {
    let stroke = egui::Stroke::new(STROKE, colour);
    let line = |a: egui::Pos2, b: egui::Pos2| egui::Shape::line_segment([a, b], stroke);
    let centre = r.center();

    match icon {
        // Two bars. Filled rather than stroked: at this size a stroked bar is a hollow
        // sliver and reads as nothing.
        Icon::Pause => vec![
            egui::Shape::rect_filled(
                egui::Rect::from_min_max(u(r, 0.28, 0.16), u(r, 0.42, 0.84)),
                egui::CornerRadius::same(1),
                colour,
            ),
            egui::Shape::rect_filled(
                egui::Rect::from_min_max(u(r, 0.58, 0.16), u(r, 0.72, 0.84)),
                egui::CornerRadius::same(1),
                colour,
            ),
        ],
        Icon::Play => vec![egui::Shape::convex_polygon(
            vec![u(r, 0.30, 0.14), u(r, 0.30, 0.86), u(r, 0.80, 0.50)],
            colour,
            egui::Stroke::NONE,
        )],
        // Most of a circle, with an arrowhead where it stops: the RESET button is a warm
        // start, which is a machine going round again rather than a machine turned off.
        Icon::Reset => {
            let radius = r.width() * 0.34;
            let mut v = vec![egui::Shape::line(
                arc(centre, radius, 35.0, 330.0, 26),
                stroke,
            )];
            // The tangent at 330 degrees, which is where the head points.
            v.extend(head(
                egui::pos2(
                    centre.x + radius * 330f32.to_radians().cos(),
                    centre.y + radius * 330f32.to_radians().sin(),
                ),
                330.0 - 90.0,
                r.width() * 0.22,
                stroke,
            ));
            v
        }
        // The IEC power symbol: a broken ring with a stem through the gap.
        Icon::Power => vec![
            egui::Shape::line(arc(centre, r.width() * 0.34, -60.0, 240.0, 24), stroke),
            line(u(r, 0.5, 0.06), u(r, 0.5, 0.42)),
        ],
        // A cassette: shell, two reels, and the tape between them.
        Icon::Cassette => vec![
            egui::Shape::rect_stroke(
                egui::Rect::from_min_max(u(r, 0.08, 0.24), u(r, 0.92, 0.76)),
                egui::CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            ),
            egui::Shape::circle_stroke(u(r, 0.33, 0.50), r.width() * 0.10, stroke),
            egui::Shape::circle_stroke(u(r, 0.67, 0.50), r.width() * 0.10, stroke),
            line(u(r, 0.33, 0.40), u(r, 0.67, 0.40)),
        ],
        // A tray with an arrow going into it, and the same tray with the arrow coming
        // out. The tray is drawn as three sides so it reads as open at the top.
        Icon::StateSave | Icon::StateLoad => {
            let down = icon == Icon::StateSave;
            let tip = if down {
                u(r, 0.5, 0.60)
            } else {
                u(r, 0.5, 0.10)
            };
            let mut v = vec![
                egui::Shape::line(
                    vec![
                        u(r, 0.16, 0.68),
                        u(r, 0.16, 0.88),
                        u(r, 0.84, 0.88),
                        u(r, 0.84, 0.68),
                    ],
                    stroke,
                ),
                line(u(r, 0.5, 0.10), u(r, 0.5, 0.60)),
            ];
            v.extend(head(
                tip,
                if down { 90.0 } else { -90.0 },
                r.width() * 0.20,
                stroke,
            ));
            v
        }
        // A floppy with a chevron pressed into it: writing back, to the file it came from.
        Icon::DiskWrite => {
            let mut v = floppy(r, stroke);
            v.push(egui::Shape::convex_polygon(
                vec![u(r, 0.36, 0.52), u(r, 0.64, 0.52), u(r, 0.50, 0.74)],
                colour,
                egui::Stroke::NONE,
            ));
            v
        }
        // A camera: body, the bump on top, and a lens.
        Icon::Camera => vec![
            egui::Shape::rect_stroke(
                egui::Rect::from_min_max(u(r, 0.08, 0.28), u(r, 0.92, 0.82)),
                egui::CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            ),
            egui::Shape::rect_filled(
                egui::Rect::from_min_max(u(r, 0.34, 0.16), u(r, 0.58, 0.28)),
                egui::CornerRadius::same(1),
                colour,
            ),
            egui::Shape::circle_stroke(u(r, 0.50, 0.55), r.width() * 0.15, stroke),
        ],
        // A gear: a ring, eight teeth, and a hub filled with the background so the ring
        // does not show through the middle.
        Icon::Gear => {
            let ring = r.width() * 0.26;
            let mut v = vec![egui::Shape::circle_stroke(centre, ring, stroke)];
            for i in 0..8 {
                let a = (i as f32 * 45.0).to_radians();
                let (c, s) = (a.cos(), a.sin());
                v.push(egui::Shape::line_segment(
                    [
                        egui::pos2(centre.x + ring * c, centre.y + ring * s),
                        egui::pos2(
                            centre.x + (ring + r.width() * 0.12) * c,
                            centre.y + (ring + r.width() * 0.12) * s,
                        ),
                    ],
                    stroke,
                ));
            }
            v.push(egui::Shape::circle_filled(centre, r.width() * 0.09, bg));
            v.push(egui::Shape::circle_stroke(
                centre,
                r.width() * 0.09,
                egui::Stroke::new(STROKE, colour),
            ));
            v
        }
        // A 14-pin DIP, for the debugger: this window's view of the machine is registers
        // and memory, which is what the chip holds.
        Icon::Chip => {
            let body = egui::Rect::from_min_max(u(r, 0.26, 0.18), u(r, 0.74, 0.82));
            let mut v = vec![egui::Shape::rect_stroke(
                body,
                egui::CornerRadius::same(1),
                stroke,
                egui::StrokeKind::Inside,
            )];
            for i in 0..3 {
                let y = 0.32 + i as f32 * 0.18;
                v.push(line(u(r, 0.08, y), u(r, 0.26, y)));
                v.push(line(u(r, 0.74, y), u(r, 0.92, y)));
            }
            v
        }
        // Four corner brackets, arms out to fill the screen and in to leave it.
        Icon::Expand | Icon::Contract => {
            let out = icon == Icon::Expand;
            let (near, far) = if out { (0.10, 0.34) } else { (0.34, 0.10) };
            let mut v = Vec::new();
            for (cx, cy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                // Mirror the arm into each corner: `at` maps "how far in from this
                // corner" to a fraction of the box.
                let at = |x: f32, y: f32| {
                    u(
                        r,
                        if cx == 0.0 { x } else { 1.0 - x },
                        if cy == 0.0 { y } else { 1.0 - y },
                    )
                };
                v.push(egui::Shape::line_segment(
                    [at(near, near), at(far, near)],
                    stroke,
                ));
                v.push(egui::Shape::line_segment(
                    [at(near, near), at(near, far)],
                    stroke,
                ));
            }
            v
        }
    }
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
    let (rect, response) = ui.allocate_exact_size(BUTTON, egui::Sense::CLICK);

    // Load-bearing, not politeness. A non-focusable widget builds no AccessKit node of
    // its own, and a painted caption is a shape rather than a widget — so without this
    // the toolbar is invisible to a screen reader, and the snapshot test that reads that
    // tree would compare two empty strings and pass for ever.
    let label = match state.badge {
        Some(n) => format!("{caption} ({n} waiting)"),
        None => caption.to_owned(),
    };
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            ui.is_enabled(),
            state.selected,
            &label,
        )
    });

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
        painter.extend(shapes(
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
            let at = egui::pos2(box_rect.right(), box_rect.top());
            painter.circle_filled(at, 6.0, WARN);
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
                egui::FontId::proportional(8.0),
                egui::Color32::BLACK,
            );
        }
    }
    response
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
    Media,
    WriteDisks,
    Screenshot,
    Setup,
    Debugger,
    Fullscreen,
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
    pub(crate) setup_open: bool,
    pub(crate) debugger_open: bool,
    pub(crate) media_open: bool,
    /// Changes waiting on a restart, shown as a badge on Setup.
    pub(crate) pending: usize,
    /// Whether the Program tab's slot field holds a name. Without one, F6 and F7 do
    /// nothing, so the buttons that share their job must not pretend otherwise.
    pub(crate) slot_named: bool,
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
/// then, held against the right-hand edge, **the two windows you open to look inside it**,
/// with Setup last.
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
            "a power cycle, which is not the same as the RESET button",
            Action::Power,
            plain,
            true,
        ),
        button(
            Icon::Reset,
            "Reset",
            "F5 - the RESET button, a warm start",
            Action::Reset,
            plain,
            true,
        ),
        // Pause has no hotkey, so its tooltip must not invent one.
        button(
            if bar.paused { Icon::Play } else { Icon::Pause },
            if bar.paused { "Resume" } else { "Pause" },
            "stop the machine where it is; resuming picks it up in the same place",
            Action::PauseResume,
            plain,
            true,
        ),
        Slot::Gap(GROUP_GAP),
        Slot::Speed,
        Slot::Gap(GROUP_GAP),
        // What goes in and comes out.
        button(
            Icon::Cassette,
            "Media",
            "F8 - the media folder, with a filter",
            Action::Media,
            held(bar.media_open),
            true,
        ),
        button(
            Icon::StateSave,
            "Save",
            match bar.slot_named {
                true => "F6 - save the state slot named on the Program tab",
                false => "name a state slot on the Program tab first",
            },
            Action::SaveSlot,
            plain,
            bar.slot_named,
        ),
        button(
            Icon::StateLoad,
            "Load",
            match bar.slot_named {
                true => "F7 - put that saved state back",
                false => "name a state slot on the Program tab first",
            },
            Action::LoadSlot,
            plain,
            bar.slot_named,
        ),
        button(
            Icon::DiskWrite,
            "Write",
            match bar.disks_dirty {
                true => "save every modified disk to the file it came from, without ejecting",
                false => "no mounted disk has changes that are not in its file already",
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
                true => "leave full screen - Esc will not, because Esc is BREAK here",
                false => "fill the screen",
            },
            Action::Fullscreen,
            held(bar.fullscreen),
            true,
        ),
        // The two windows, held against the right-hand edge with Setup last.
        Slot::Spring,
        button(
            Icon::Chip,
            "Debug",
            "F9 - registers, disassembly and memory",
            Action::Debugger,
            held(bar.debugger_open),
            true,
        ),
        button(
            Icon::Gear,
            "Setup",
            "F10 - the machine itself, its storage, its ROMs and how it is drawn",
            Action::Setup,
            State {
                selected: bar.setup_open,
                badge: (bar.pending > 0).then_some(bar.pending),
            },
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Every icon draws something, and stays inside the box it was given.
    ///
    /// Both halves matter. An empty `Vec` is what a half-written `match` arm returns, and
    /// an icon that overruns its box paints across the button beside it — which, on a bar
    /// of identical frames, looks like a rendering fault rather than a layout one.
    #[test]
    fn every_icon_draws_inside_its_box() {
        let r = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::Vec2::splat(ICON_BOX));
        for icon in Icon::ALL {
            let shapes = shapes(r, egui::Color32::WHITE, egui::Color32::BLACK, icon);
            assert!(!shapes.is_empty(), "{icon:?} drew nothing");
            for shape in &shapes {
                let b = shape.visual_bounding_rect();
                // A stroke straddles the path it follows, so the ink reaches half a
                // stroke past the geometry. Testing against the bare rect would fail
                // every icon that touches its own edge.
                let room = r.expand(STROKE);
                assert!(
                    room.contains_rect(b),
                    "{icon:?} draws outside its box: {b:?} is not inside {room:?}"
                );
            }
        }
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

    /// The order the module doc argues for, held still.
    ///
    /// This is the whole point of the change — "arrange them in logical order" — and
    /// without it the arrangement is one careless edit from drifting back into the order
    /// things were added in, which is how the status bar got the way it was.
    #[test]
    fn the_toolbar_is_in_its_documented_order() {
        assert_eq!(
            reading(Bar::default()),
            "Power Reset Pause | speed | Media Save Load Write Shot | Full >> Debug Setup"
        );
    }

    /// The ends of the bar are where they were asked to be.
    ///
    /// The machine's own switches lead, in hardware order — Power, then RESET, then
    /// stopping it where it stands — and the two windows are held at the right-hand edge
    /// with Setup last. Both ends are a deliberate choice rather than a consequence of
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
        assert_eq!(words.last(), Some(&"Setup"), "Setup goes last in {read:?}");
        assert_eq!(
            words[words.len() - 2],
            "Debug",
            "Debug sits just before it in {read:?}"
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
    /// The Program tab disables Save when the slot field is empty, and the F6 and F7 keys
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

    /// No tooltip promises a key that does not exist.
    ///
    /// Pause, Power, Write disks and Screenshot have no hotkey — `hotkeys` handles F1 to
    /// F10 and none of them is one of these. A tooltip naming an F-key for them would be
    /// documentation of a feature that is not there, which is worse than saying nothing.
    #[test]
    fn no_tooltip_invents_a_hotkey() {
        let bar = Bar {
            slot_named: true,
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
            (Action::Media, "F8"),
            (Action::Debugger, "F9"),
            (Action::Setup, "F10"),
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

    /// Every caption fits on its button, measured with the font that will draw it.
    ///
    /// The caption is painted rather than laid out as a widget, so egui will not shrink
    /// or wrap it — an over-long one would print across the next button's icon. It is
    /// clipped as a backstop; this is what turns the mistake into a failing test instead.
    #[test]
    fn every_caption_fits_its_button() {
        let ctx = egui::Context::default();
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
                    "the caption {:?} is {w} points wide and the button is {}",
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
        use egui_kittest::kittest::NodeT;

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

        let found: Vec<String> = harness
            .root()
            .children_recursive()
            .map(|n| n.accesskit_node())
            .filter(|n| n.role() == egui::accesskit::Role::Button)
            .filter_map(|n| n.label())
            .collect();
        assert_eq!(
            found,
            vec![
                "Power",
                "Reset",
                "Pause",
                "Media",
                "Save",
                "Load",
                "Write",
                "Shot",
                "Full",
                "Debug",
                // The badge count rides along on the label, so the number of changes
                // waiting on a restart is readable and testable rather than only painted.
                "Setup (3 waiting)",
            ],
            "the buttons should be in the tree, in order, with their captions"
        );
    }

    /// The icons are drawn, so nothing in this module can put a glyph on the bar.
    ///
    /// The whole reason for drawing them is that two of the fonts egui reaches are
    /// unreliable on at least one machine. A `RichText` icon sneaked in later would look
    /// fine here and render as an empty box there, and `every_glyph_the_window_draws…`
    /// only proves a character is in a font, not that the font works.
    #[test]
    fn no_icon_is_a_character() {
        let src = include_str!("toolbar.rs");
        // Skip the prose: the module doc has to be able to talk about the fonts.
        for (n, line) in src.lines().enumerate() {
            let code = line.trim_start();
            if code.starts_with("//") {
                continue;
            }
            assert!(
                code.is_ascii(),
                "toolbar.rs:{} has a non-ASCII character in code: {code:?}",
                n + 1
            );
        }
    }
}
