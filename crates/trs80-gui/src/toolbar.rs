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
/// It reads left to right as one sentence — **how it runs now**, **what goes in and comes
/// out**, **what you inspect and configure it with**, **what throws it away** — and
/// everything reversible is left of everything irreversible. Reset and Power sit alone at
/// the far end behind a double gap, because the bottom bar had already learned that
/// lesson: Pause "sat directly against Reset, which is a bad place for the boundary
/// between 'carry on in a moment' and 'lose everything'". Bigger buttons make a misclick
/// cost more, so this puts the whole bar between them. Write disks is kept well clear of
/// them too — it overwrites the files the images came from.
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
        // How it runs now. Pause has no hotkey, so its tooltip must not invent one.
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
        // What you inspect and configure it with.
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
        button(
            Icon::Chip,
            "Debug",
            "F9 - registers, disassembly and memory",
            Action::Debugger,
            held(bar.debugger_open),
            true,
        ),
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
        // And what throws it away, alone at the end behind a double gap.
        Slot::Gap(GROUP_GAP * 2.0),
        button(
            Icon::Reset,
            "Reset",
            "F5 - the RESET button, a warm start",
            Action::Reset,
            plain,
            true,
        ),
        button(
            Icon::Power,
            "Power",
            "a power cycle, which is not the same as the RESET button",
            Action::Power,
            plain,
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
