//! The icons, drawn from primitives rather than typed as characters.
//!
//! egui reaches four bundled fonts, and the icon-like characters in them are split
//! between `NotoEmoji` (colourless pictographs, drawn 19% smaller than everything else)
//! and `emoji-icon-font`. Both are a hazard. This crate's own field report is in
//! `lamps.rs`: a glyph present only in `emoji-icon-font` "did not render at all for the
//! person who asked for these" — and `has_glyph` reported it as present, so the font gate
//! could not catch it. The same file records giving up on a printer altogether, because
//! `U+1F5A8` is in none of the four, and settling for a sheet of paper instead.
//!
//! A drawn icon has no font to be missing from, scales with the box it is given rather
//! than with a font's metrics, takes the widget's colour so it follows the theme and the
//! hover state for nothing — and can be a printer.
//!
//! # Why `shapes` returns a `Vec` instead of painting
//!
//! `egui::Painter` is write-only: there is no way to ask it what was added. Returning the
//! shapes means a test can assert that an icon drew something and that it stayed inside
//! its box, with no context, no frame and no GL.

/// How thick every line in every icon is. One value, so the set looks like a set.
pub(crate) const STROKE: f32 = 1.5;

/// A drawn icon.
///
/// Several are drawn as the hardware itself, because this is a machine with that hardware
/// on the desk beside it: [`Icon::Cassette`] is a tape shell with two reels,
/// [`Icon::Floppy`] a 3.5-inch disk, [`Icon::Chip`] a 14-pin IC and [`Icon::Serial`] the
/// D-shell of an RS-232 plug.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
// The icons from `Sidebar` on are drawn ahead of the inspector and the Settings window, which put
// them on the toolbar, the pane switcher and the tab strip. `expect` rather than `allow`, so the
// build fails once all of them are used and this line is due to go.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the sidebar's, panes' and Settings tabs' icons arrive with them"
    )
)]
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
    // The lamps along the status bar.
    Floppy,
    Printer,
    Serial,
    Clock,
    Speaker,
    // The debugger.
    Step,
    Over,
    AtPc,
    // The assembler.
    Listing,
    // The media folder and the RetroStore: a folder, not the cassette lamp's picture.
    Media,
    // The editor's panel: which way it will go when pressed.
    ChevronDown,
    ChevronUp,
    // The toolbar's sidebar switch, and the "i" beside a setting.
    Sidebar,
    Info,
    // The Settings window's tabs: General, Machine, Video, Display, Input, Chat and Search.
    Sliders,
    Computer,
    Glyph,
    Monitor,
    Keyboard,
    Bubble,
    Magnifier,
    // The inspector's Storage and Program panes. Media keeps the folder, and the Debugger the
    // chip.
    Drives,
    Program,
}

impl Icon {
    /// Every icon, so a test can walk them and the `match` in [`shapes`] cannot rot.
    #[cfg(test)]
    pub(crate) const ALL: [Icon; 36] = [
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
        Icon::Floppy,
        Icon::Printer,
        Icon::Serial,
        Icon::Clock,
        Icon::Speaker,
        Icon::Step,
        Icon::Over,
        Icon::AtPc,
        Icon::Listing,
        Icon::Media,
        Icon::ChevronDown,
        Icon::ChevronUp,
        Icon::Sidebar,
        Icon::Info,
        Icon::Sliders,
        Icon::Computer,
        Icon::Glyph,
        Icon::Monitor,
        Icon::Keyboard,
        Icon::Bubble,
        Icon::Magnifier,
        Icon::Drives,
        Icon::Program,
    ];
}

/// A point inside an icon's box, in fractions of it, y downwards.
///
/// Every icon below is written in these fractions and carries no pixel size, so the set
/// scales together if [`ICON_BOX`](crate::toolbar::ICON_BOX) ever changes.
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
            // The head sits at the end of the arc, opening back along the way the arc
            // came. `arc` runs clockwise as the angle increases, so the direction of
            // travel at the end is the angle plus ninety degrees — `head` then lays the
            // barbs 140 degrees either side of that, which puts them behind the tip.
            //
            // Minus ninety here first, which is the tangent pointing the other way: the
            // barbs came out in front of the tip and the arrow read as though it were
            // flying backwards.
            let end = 330f32;
            v.extend(head(
                egui::pos2(
                    centre.x + radius * end.to_radians().cos(),
                    centre.y + radius * end.to_radians().sin(),
                ),
                end + 90.0,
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
        // A 3.5-inch disk, with no chevron on it: the lamp says a disk is *there*, and
        // the toolbar's `DiskWrite` is the same body with an arrow pressed into it.
        Icon::Floppy => {
            let mut v = floppy(r, stroke);
            // The label, which is what tells the two apart at a glance.
            v.push(egui::Shape::rect_stroke(
                egui::Rect::from_min_max(u(r, 0.30, 0.52), u(r, 0.70, 0.86)),
                egui::CornerRadius::ZERO,
                stroke,
                egui::StrokeKind::Inside,
            ));
            v
        }
        // A printer, at last. The lamp used to be a sheet of paper because the obvious
        // character is in none of the fonts egui bundles; drawing it settles that.
        Icon::Printer => vec![
            // The paper going in, behind the body.
            egui::Shape::rect_stroke(
                egui::Rect::from_min_max(u(r, 0.26, 0.08), u(r, 0.74, 0.32)),
                egui::CornerRadius::ZERO,
                stroke,
                egui::StrokeKind::Inside,
            ),
            egui::Shape::rect_stroke(
                egui::Rect::from_min_max(u(r, 0.10, 0.32), u(r, 0.90, 0.66)),
                egui::CornerRadius::same(1),
                stroke,
                egui::StrokeKind::Inside,
            ),
            // And the page coming out of the front.
            egui::Shape::rect_filled(
                egui::Rect::from_min_max(u(r, 0.26, 0.66), u(r, 0.74, 0.92)),
                egui::CornerRadius::ZERO,
                bg,
            ),
            egui::Shape::rect_stroke(
                egui::Rect::from_min_max(u(r, 0.26, 0.66), u(r, 0.74, 0.92)),
                egui::CornerRadius::ZERO,
                stroke,
                egui::StrokeKind::Inside,
            ),
        ],
        // The D-shell of an RS-232 plug, seen end on.
        //
        // Three pins, not the nine a DE-9 really has: at 22 points nine dots inside a
        // trapezium stop being a connector and become a waffle. Three reads as "pins"
        // and leaves the shell its shape.
        Icon::Serial => {
            let mut v = vec![egui::Shape::line(
                vec![
                    u(r, 0.08, 0.30),
                    u(r, 0.92, 0.30),
                    u(r, 0.78, 0.70),
                    u(r, 0.22, 0.70),
                    u(r, 0.08, 0.30),
                ],
                stroke,
            )];
            for i in 0..3 {
                v.push(egui::Shape::circle_filled(
                    u(r, 0.30 + i as f32 * 0.20, 0.50),
                    r.width() * 0.055,
                    colour,
                ));
            }
            v
        }
        // A clock face with its hands at ten past ten, which is where every clock in a
        // catalogue points: the two hands are furthest apart and neither hides the other.
        Icon::Clock => vec![
            egui::Shape::circle_stroke(centre, r.width() * 0.38, stroke),
            line(centre, u(r, 0.32, 0.30)),
            line(centre, u(r, 0.70, 0.26)),
        ],
        // A speaker: the cone, and two arcs of sound leaving it.
        Icon::Speaker => vec![
            egui::Shape::convex_polygon(
                vec![
                    u(r, 0.10, 0.38),
                    u(r, 0.26, 0.38),
                    u(r, 0.44, 0.18),
                    u(r, 0.44, 0.82),
                    u(r, 0.26, 0.62),
                    u(r, 0.10, 0.62),
                ],
                colour,
                egui::Stroke::NONE,
            ),
            egui::Shape::line(
                arc(u(r, 0.44, 0.50), r.width() * 0.22, -55.0, 55.0, 12),
                stroke,
            ),
            egui::Shape::line(
                arc(u(r, 0.44, 0.50), r.width() * 0.40, -55.0, 55.0, 14),
                stroke,
            ),
        ],
        // One instruction: an arrow that stops at a bar.
        Icon::Step => {
            let mut v = vec![
                line(u(r, 0.12, 0.50), u(r, 0.62, 0.50)),
                egui::Shape::rect_filled(
                    egui::Rect::from_min_max(u(r, 0.76, 0.18), u(r, 0.88, 0.82)),
                    egui::CornerRadius::same(1),
                    colour,
                ),
            ];
            v.extend(head(u(r, 0.62, 0.50), 0.0, r.width() * 0.20, stroke));
            v
        }
        // An arrow arcing over a dot and landing beyond it: the call that is jumped rather than
        // gone into. Step's arrow runs *to* a bar; this one goes over the thing in the way, which
        // is the whole difference between the two buttons and the only thing worth drawing.
        Icon::Over => {
            let centre = u(r, 0.50, 0.62);
            let radius = r.width() * 0.34;
            let path = arc(centre, radius, 180.0, 360.0, 12);
            let tip = *path.last().unwrap_or(&centre);
            let mut v = vec![
                egui::Shape::line(path, stroke),
                egui::Shape::circle_filled(u(r, 0.50, 0.80), r.width() * 0.08, colour),
            ];
            v.extend(head(tip, 90.0, r.width() * 0.18, stroke));
            v
        }
        // A V, pointing the way the panel will go: down to fold it away, up to bring it back.
        // A folder with its tab, and the lip of the front where the files sit.
        Icon::Media => vec![
            egui::Shape::closed_line(
                vec![
                    u(r, 0.08, 0.22),
                    u(r, 0.40, 0.22),
                    u(r, 0.48, 0.32),
                    u(r, 0.92, 0.32),
                    u(r, 0.92, 0.80),
                    u(r, 0.08, 0.80),
                ],
                stroke,
            ),
            line(u(r, 0.08, 0.42), u(r, 0.92, 0.42)),
        ],
        Icon::ChevronDown => vec![egui::Shape::line(
            vec![u(r, 0.20, 0.36), u(r, 0.50, 0.66), u(r, 0.80, 0.36)],
            stroke,
        )],
        Icon::ChevronUp => vec![egui::Shape::line(
            vec![u(r, 0.20, 0.64), u(r, 0.50, 0.34), u(r, 0.80, 0.64)],
            stroke,
        )],
        // A page of source with a caret on it. Not a pencil over a sheet: at 22 points the
        // pencil is four pixels of diagonal and the whole thing reads as a smudge.
        Icon::Listing => {
            let page = egui::Rect::from_min_max(u(r, 0.22, 0.06), u(r, 0.78, 0.94));
            let mut v = vec![egui::Shape::rect_stroke(
                page,
                egui::CornerRadius::same(1),
                stroke,
                egui::StrokeKind::Inside,
            )];
            // Three lines of text, ragged on the right as real source is.
            for (y, to) in [(0.26, 0.68), (0.42, 0.58), (0.58, 0.66)] {
                v.push(line(u(r, 0.32, y), u(r, to, y)));
            }
            // And the caret, which is what says this one can be typed in.
            v.push(egui::Shape::rect_filled(
                egui::Rect::from_min_max(u(r, 0.32, 0.70), u(r, 0.40, 0.84)),
                egui::CornerRadius::ZERO,
                colour,
            ));
            v
        }
        // Where the machine is about to execute: a crosshair on the listing.
        Icon::AtPc => vec![
            egui::Shape::circle_stroke(centre, r.width() * 0.26, stroke),
            line(u(r, 0.50, 0.04), u(r, 0.50, 0.20)),
            line(u(r, 0.50, 0.80), u(r, 0.50, 0.96)),
            line(u(r, 0.04, 0.50), u(r, 0.20, 0.50)),
            line(u(r, 0.80, 0.50), u(r, 0.96, 0.50)),
        ],
        // A window with a column down its right side: the sidebar, which is what the button
        // shows or hides. The column carries three short lines, a pane's rows.
        Icon::Sidebar => {
            let frame = egui::Rect::from_min_max(u(r, 0.06, 0.16), u(r, 0.94, 0.84));
            let mut v = vec![
                egui::Shape::rect_stroke(
                    frame,
                    egui::CornerRadius::same(2),
                    stroke,
                    egui::StrokeKind::Inside,
                ),
                line(u(r, 0.62, 0.16), u(r, 0.62, 0.84)),
            ];
            for y in [0.34, 0.50, 0.66] {
                v.push(line(u(r, 0.70, y), u(r, 0.86, y)));
            }
            v
        }
        // A ring with an "i" in it: drawn, so no font has to carry a circled letter.
        Icon::Info => vec![
            egui::Shape::circle_stroke(centre, r.width() * 0.40, stroke),
            egui::Shape::circle_filled(u(r, 0.50, 0.30), r.width() * 0.06, colour),
            line(u(r, 0.50, 0.44), u(r, 0.50, 0.74)),
        ],
        // Three sliders at different settings: how the emulator behaves, which is what General
        // holds. Not the gear, which is the Settings window itself.
        Icon::Sliders => {
            let mut v = Vec::new();
            for (y, knob) in [(0.26, 0.66), (0.50, 0.34), (0.74, 0.56)] {
                v.push(line(u(r, 0.10, y), u(r, 0.90, y)));
                v.push(egui::Shape::circle_filled(
                    u(r, knob, y),
                    r.width() * 0.10,
                    bg,
                ));
                v.push(egui::Shape::circle_stroke(
                    u(r, knob, y),
                    r.width() * 0.10,
                    stroke,
                ));
            }
            v
        }
        // The Model I as it sat on a desk: the monitor on top of the keyboard unit's wedge.
        Icon::Computer => {
            let screen = egui::Rect::from_min_max(u(r, 0.22, 0.08), u(r, 0.78, 0.50));
            vec![
                egui::Shape::rect_stroke(
                    screen,
                    egui::CornerRadius::same(1),
                    stroke,
                    egui::StrokeKind::Inside,
                ),
                egui::Shape::closed_line(
                    vec![
                        u(r, 0.18, 0.64),
                        u(r, 0.82, 0.64),
                        u(r, 0.94, 0.90),
                        u(r, 0.06, 0.90),
                    ],
                    stroke,
                ),
                line(u(r, 0.28, 0.77), u(r, 0.72, 0.77)),
            ]
        }
        // A character cell with an A in it: the ROMs and the character generators, which is what
        // a letter on the screen is made from.
        Icon::Glyph => vec![
            egui::Shape::rect_stroke(
                egui::Rect::from_min_max(u(r, 0.14, 0.08), u(r, 0.86, 0.92)),
                egui::CornerRadius::same(1),
                stroke,
                egui::StrokeKind::Inside,
            ),
            egui::Shape::line(
                vec![u(r, 0.32, 0.76), u(r, 0.50, 0.24), u(r, 0.68, 0.76)],
                stroke,
            ),
            line(u(r, 0.39, 0.56), u(r, 0.61, 0.56)),
        ],
        // A screen on a stand, with two of its scanlines: how the picture is drawn.
        Icon::Monitor => vec![
            egui::Shape::rect_stroke(
                egui::Rect::from_min_max(u(r, 0.08, 0.14), u(r, 0.92, 0.70)),
                egui::CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            ),
            line(u(r, 0.24, 0.36), u(r, 0.76, 0.36)),
            line(u(r, 0.24, 0.50), u(r, 0.60, 0.50)),
            line(u(r, 0.50, 0.70), u(r, 0.50, 0.84)),
            line(u(r, 0.30, 0.86), u(r, 0.70, 0.86)),
        ],
        // A keyboard: two rows of keys and the space bar.
        Icon::Keyboard => {
            let mut v = vec![egui::Shape::rect_stroke(
                egui::Rect::from_min_max(u(r, 0.04, 0.24), u(r, 0.96, 0.78)),
                egui::CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            )];
            for y in [0.38, 0.52] {
                for i in 0..5 {
                    let x = 0.18 + i as f32 * 0.16;
                    v.push(egui::Shape::circle_filled(
                        u(r, x, y),
                        r.width() * 0.04,
                        colour,
                    ));
                }
            }
            v.push(line(u(r, 0.28, 0.66), u(r, 0.72, 0.66)));
            v
        }
        // A speech bubble with its tail at the lower left.
        Icon::Bubble => vec![
            egui::Shape::closed_line(
                vec![
                    u(r, 0.10, 0.16),
                    u(r, 0.90, 0.16),
                    u(r, 0.90, 0.66),
                    u(r, 0.42, 0.66),
                    u(r, 0.22, 0.86),
                    u(r, 0.26, 0.66),
                    u(r, 0.10, 0.66),
                ],
                stroke,
            ),
            line(u(r, 0.26, 0.34), u(r, 0.74, 0.34)),
            line(u(r, 0.26, 0.48), u(r, 0.58, 0.48)),
        ],
        // A magnifier: a lens and its handle.
        Icon::Magnifier => vec![
            egui::Shape::circle_stroke(u(r, 0.42, 0.42), r.width() * 0.28, stroke),
            line(u(r, 0.62, 0.62), u(r, 0.88, 0.88)),
        ],
        // Two drives stacked, each with its light: the drives and the decks, which is what
        // Storage holds.
        Icon::Drives => {
            let mut v = Vec::new();
            for (top, bottom) in [(0.14, 0.44), (0.56, 0.86)] {
                v.push(egui::Shape::rect_stroke(
                    egui::Rect::from_min_max(u(r, 0.08, top), u(r, 0.92, bottom)),
                    egui::CornerRadius::same(2),
                    stroke,
                    egui::StrokeKind::Inside,
                ));
                let mid = (top + bottom) / 2.0;
                v.push(egui::Shape::circle_filled(
                    u(r, 0.76, mid),
                    r.width() * 0.05,
                    colour,
                ));
                v.push(line(u(r, 0.20, mid), u(r, 0.52, mid)));
            }
            v
        }
        // A page with a run arrow on it: a program to load and start.
        Icon::Program => vec![
            egui::Shape::rect_stroke(
                egui::Rect::from_min_max(u(r, 0.18, 0.06), u(r, 0.82, 0.94)),
                egui::CornerRadius::same(1),
                stroke,
                egui::StrokeKind::Inside,
            ),
            egui::Shape::convex_polygon(
                vec![u(r, 0.40, 0.34), u(r, 0.66, 0.50), u(r, 0.40, 0.66)],
                colour,
                egui::Stroke::NONE,
            ),
        ],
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

/// The icon the window, the Dock and the taskbar show: the machine on a desk, from
/// `trs80-icon`, on a tile with rounded corners.
///
/// 512 pixels a side, which stays sharp where a dock magnifies it. The tile is laid out as
/// desktop icons are, inset 100/1024 of the side all round with corners of 184/1024, and the
/// drawing covers the whole of it, since the drawing's square is its visible tile.
pub(crate) fn app_icon() -> egui::IconData {
    use trs80_icon::{Fill, Image, Layer, Outline, GRID, TILE};

    const SIDE: u32 = 512;
    const INSET: i32 = 100;
    let tile = Layer {
        colour: TILE,
        fill: Fill::NonZero,
        outlines: vec![Outline {
            x: INSET,
            y: INSET,
            w: GRID - 2 * INSET,
            h: GRID - 2 * INSET,
            radii: [184; 4],
        }],
    };
    let side = SIDE as f32;
    let inset = side * INSET as f32 / GRID as f32;
    let mut image = Image::new(SIDE);
    image.paint(&[tile], 0.0, 0.0, side);
    image.paint(&trs80_icon::picture(), inset, inset, side - 2.0 * inset);
    egui::IconData {
        rgba: image.rgba(),
        width: SIDE,
        height: SIDE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;
    use trs80_core::video::PIXEL_ASPECT;

    /// Every icon draws something, and stays inside the box it was given.
    ///
    /// Both halves matter. An empty `Vec` is what a half-written `match` arm returns, and
    /// an icon that overruns its box paints across the button beside it — which, on a bar
    /// of identical frames, looks like a rendering fault rather than a layout one.
    #[test]
    fn every_icon_draws_inside_its_box() {
        // The size the toolbar and the lamps both draw at, give or take; the icons are
        // written in fractions of their box, so any square would do.
        let r = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::Vec2::splat(22.0));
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

    /// The reset arrow's head is at the front, pointing the way the arc travels.
    ///
    /// It shipped pointing the other way: the barbs were laid 140 degrees either side of
    /// the *reversed* tangent, which put them in front of the tip and made the arrow read
    /// as though it were flying backwards. Checked by arithmetic rather than by eye,
    /// because the two versions differ by one sign and look equally deliberate in a
    /// screenshot.
    #[test]
    fn the_reset_arrow_points_the_way_it_travels() {
        let r = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::Vec2::splat(22.0));
        let shapes = shapes(r, egui::Color32::WHITE, egui::Color32::BLACK, Icon::Reset);

        // The arc is the first shape; the last two are the barbs.
        let egui::Shape::Path(arc) = &shapes[0] else {
            panic!("the arc should come first");
        };
        let tip = *arc.points.last().expect("the arc has an end");
        // Where the arc was heading when it got there.
        let before = arc.points[arc.points.len() - 2];
        let travel = tip - before;

        for shape in &shapes[shapes.len() - 2..] {
            let egui::Shape::LineSegment { points, .. } = shape else {
                panic!("the head should be two line segments");
            };
            assert!(
                (points[0] - tip).length() < 0.01,
                "a barb should start at the tip"
            );
            // Behind the tip: a barb that leans forward is the bug this test exists for.
            let barb = points[1] - tip;
            assert!(
                barb.dot(travel) < 0.0,
                "the barb {barb:?} leans along the travel {travel:?} instead of against it"
            );
        }
    }

    /// The icons are drawn, so nothing in this module can put a glyph on the bar.
    ///
    /// The whole reason for drawing them is that two of the fonts egui reaches are
    /// unreliable on at least one machine. A `RichText` icon sneaked in later would look
    /// fine here and render as an empty box there, and `every_glyph_the_window_draws…`
    /// only proves a character is in a font, not that the font works.
    #[test]
    fn no_icon_is_a_character() {
        let src = include_str!("icons.rs");
        // Skip the prose: the module doc has to be able to talk about the fonts.
        for (n, line) in src.lines().enumerate() {
            let code = line.trim_start();
            if code.starts_with("//") {
                continue;
            }
            assert!(
                code.is_ascii(),
                "icons.rs:{} has a non-ASCII character in code: {code:?}",
                n + 1
            );
        }
    }
    /// The app icon's text is drawn in the screen's phosphor, so a change to one has to be a
    /// change to both: `trs80-icon` is `no_std` and cannot ask the host.
    #[test]
    fn the_icon_is_drawn_in_the_screens_phosphor() {
        let trs80_icon::Rgb(r, g, b) = trs80_icon::PHOSPHOR;
        assert_eq!([r, g, b], trs80_host::screen::PHOSPHOR);
    }

    /// The icon is the machine on a tile with rounded corners, and nothing outside the tile
    /// shows: those pixels are zero, colour included, since a dock may read them premultiplied.
    #[test]
    fn the_icon_is_the_machine_on_a_rounded_tile() {
        let icon = app_icon();
        assert_eq!((icon.width, icon.height), (512, 512));
        assert_eq!(icon.rgba.len(), 512 * 512 * 4);
        let pixel = |x: usize, y: usize| {
            let at = (y * 512 + x) * 4;
            [
                icon.rgba[at],
                icon.rgba[at + 1],
                icon.rgba[at + 2],
                icon.rgba[at + 3],
            ]
        };
        let tile = [
            trs80_icon::TILE.0,
            trs80_icon::TILE.1,
            trs80_icon::TILE.2,
            255,
        ];

        // The corners are cut away, out to well inside the square.
        for (x, y) in [(0, 0), (511, 0), (0, 511), (511, 511), (60, 60), (451, 451)] {
            assert_eq!(pixel(x, y), [0; 4], "({x}, {y}) is off the tile");
        }
        // The tile starts 50 pixels in on every side, on a pixel's edge, so sharply.
        for (outside, inside) in [
            ((49, 256), (50, 256)),
            ((256, 49), (256, 50)),
            ((462, 256), (461, 256)),
            ((256, 462), (256, 461)),
        ] {
            assert_eq!(pixel(outside.0, outside.1), [0; 4], "{outside:?} is off it");
            assert_eq!(pixel(inside.0, inside.1), tile, "{inside:?} is on it");
        }
        // And the machine is on it, with its screen in the middle.
        assert_eq!(pixel(256, 256), [0, 0, 0, 255]);
    }

    /// The icon's text is the window's: the same phosphor, in dots of nearly the shape the
    /// screen draws them.
    #[test]
    fn the_icons_text_is_the_screens() {
        let ink = trs80_icon::PHOSPHOR;
        assert_eq!(
            (ink.0, ink.1, ink.2),
            (
                theme::PHOSPHOR.r(),
                theme::PHOSPHOR.g(),
                theme::PHOSPHOR.b()
            )
        );

        let runs: Vec<_> = trs80_icon::picture()
            .into_iter()
            .filter(|l| l.colour == ink)
            .flat_map(|l| l.outlines)
            .collect();
        // A run is a row of dots, so the narrowest is one dot.
        let dot_w = runs.iter().map(|r| r.w).min().expect("the icon has text");
        let dot_h = runs[0].h;
        assert!(runs.iter().all(|r| r.h == dot_h && r.w % dot_w == 0));
        let aspect = dot_w as f32 / dot_h as f32;
        assert!(
            (aspect - PIXEL_ASPECT).abs() < 0.03,
            "the icon's dots are {aspect} as wide as tall, the screen's {PIXEL_ASPECT}"
        );
    }
}
