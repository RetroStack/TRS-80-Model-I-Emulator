//! The application's icon: a TRS-80 Model I as it sat on a desk.
//!
//! The monitor shows the Level II prompt, `READY` with `>` and the cursor under it, in the
//! machine's own glyphs: they are read through the very function the emulated screen is drawn
//! with. In front of it is the keyboard unit, a silver-grey plate on a charcoal base carrying the
//! machine's 53 keys in its five rows.
//!
//! The drawing is data rather than pixels: rounded rectangles on a square [`GRID`] units a side,
//! gathered into [`Layer`]s of one colour each. [`Image`] paints it into pixels at any size, and
//! anything that wants vector paths can write them from the same list. The square is the visible
//! tile, what an icon mask leaves standing, and the machine stays inside a circle 66/72 of the
//! square's side across, the part that survives the most cautious mask.

mod paint;

pub use paint::Image;

use trs80_core::video::{cell_pixel, CELL_H, CELL_W};
use trs80_core::CharRom;
use trs80_core::{CharSet, VideoConfig};

/// The side of the square the drawing is laid out on, in grid units.
pub const GRID: i32 = 1024;

/// A colour.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rgb(pub u8, pub u8, pub u8);

/// The tile the machine sits on.
pub const TILE: Rgb = Rgb(0x1B, 0x1B, 0x1B);
/// The case: the Model I's light silver-grey.
pub const CASE: Rgb = Rgb(0xC9, 0xC6, 0xBC);
/// The keys, and the charcoal base the keyboard's plate sits on.
pub const KEY: Rgb = Rgb(0x3A, 0x3A, 0x3C);
/// The screen.
pub const TUBE: Rgb = Rgb(0x00, 0x00, 0x00);
/// The text: a white tube, warmed very slightly.
pub const PHOSPHOR: Rgb = Rgb(0xE8, 0xEC, 0xE4);
/// What [`silhouette`] is drawn in. Only where it covers means anything.
pub const INK: Rgb = Rgb(0xFF, 0xFF, 0xFF);

/// A rectangle on the grid, `w` by `h` from its top-left corner at `x`, `y`, with a radius for
/// each corner: top-left, top-right, bottom-right, bottom-left.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Outline {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub radii: [i32; 4],
}

impl Outline {
    /// A rectangle with square corners.
    pub const fn rect(x: i32, y: i32, w: i32, h: i32) -> Outline {
        Outline {
            x,
            y,
            w,
            h,
            radii: [0; 4],
        }
    }
}

/// How a layer's outlines combine.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fill {
    /// Inside any outline is painted. A layer's outlines never overlap, so this is their union.
    NonZero,
    /// Inside an odd number of outlines is painted, so an outline inside another cuts a hole.
    EvenOdd,
}

/// One colour's worth of the drawing, painted over whatever is under it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Layer {
    pub colour: Rgb,
    pub fill: Fill,
    pub outlines: Vec<Outline>,
}

/// The monitor's front, square at the foot where it stands behind the keyboard.
const MONITOR: Outline = Outline {
    x: 236,
    y: 152,
    w: 552,
    h: 432,
    radii: [44, 44, 0, 0],
};

/// The screen: 4:3, with a bezel 36 units wide all round.
const SCREEN: Outline = Outline {
    x: 272,
    y: 188,
    w: 480,
    h: 360,
    radii: [28; 4],
};

/// The keyboard unit's charcoal base, which shows as its front edge under the plate.
const BASE: Outline = Outline {
    x: 172,
    y: 608,
    w: 680,
    h: 232,
    radii: [28; 4],
};

/// The silver-grey plate the keys sit in.
const PLATE: Outline = Outline {
    x: 172,
    y: 608,
    w: 680,
    h: 208,
    radii: [28; 4],
};

/// Where the text's first dot is, and how big a dot is: twice as tall as it is wide, as the
/// machine's are, and in whole units, so the dots land on whole pixels at full size.
const TEXT_X: i32 = 314;
const TEXT_Y: i32 = 228;
const DOT_W: i32 = 7;
const DOT_H: i32 = 14;

/// What the screen says, a line at a time: the Level II prompt and its cursor. The cursor is
/// `_`, which is what the ROM writes (`LD (HL),5FH` at `048D`), not a block.
const LINES: [&[u8]; 2] = [b"READY", &[b'>', 0x5F]];

/// The pitch of a quarter of a key, which is what the machine's rows are measured in.
const QUARTER: i32 = 10;
/// The gap between two keys in a row. Rows are further apart, so they still read as rows small.
const KEY_GAP: i32 = 6;
const KEY_H: i32 = 26;

/// The machine's five rows of keys: where each row starts, its top, and each key's width in
/// quarters.
const ROWS: [(i32, i32, &[i32]); 5] = [
    // 1 to 0, `:`, `-`, then BREAK.
    (217, 631, &[4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 6]),
    // Q to P, `@`, the up arrow, then CLEAR.
    (237, 666, &[4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 6]),
    // A to L, `;`, ENTER, then the left and right arrows.
    (247, 701, &[4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 8, 4, 4]),
    // SHIFT, Z to `/`, the second SHIFT, then the down arrow.
    (217, 736, &[6, 4, 4, 4, 4, 4, 4, 4, 4, 4, 4, 6, 4]),
    // The space bar, centred under the letters.
    (297, 771, &[40]),
];

/// The icon in colour, bottom layer first.
///
/// Nothing in one layer overlaps anything else in it, and each glyph and each row of keys is a
/// layer of its own, which keeps any one vector path short.
pub fn picture() -> Vec<Layer> {
    let mut layers = vec![
        layer(CASE, Fill::NonZero, vec![MONITOR]),
        layer(TUBE, Fill::NonZero, vec![SCREEN]),
    ];
    layers.extend(
        glyphs()
            .into_iter()
            .map(|g| layer(PHOSPHOR, Fill::NonZero, g)),
    );
    layers.push(layer(KEY, Fill::NonZero, vec![BASE]));
    layers.push(layer(CASE, Fill::NonZero, vec![PLATE]));
    layers.extend(keys().into_iter().map(|row| layer(KEY, Fill::NonZero, row)));
    layers
}

/// The icon in one colour, [`INK`], for anything that tints a shape of its own: the monitor's
/// front with the screen cut out of it, the text, and the keyboard with its keys cut out.
pub fn silhouette() -> Vec<Layer> {
    let mut layers = vec![layer(INK, Fill::EvenOdd, vec![MONITOR, SCREEN])];
    layers.extend(glyphs().into_iter().map(|g| layer(INK, Fill::NonZero, g)));
    let mut keyboard = vec![BASE];
    keyboard.extend(keys().into_iter().flatten());
    layers.push(layer(INK, Fill::EvenOdd, keyboard));
    layers
}

fn layer(colour: Rgb, fill: Fill, outlines: Vec<Outline>) -> Layer {
    Layer {
        colour,
        fill,
        outlines,
    }
}

/// Each character of [`LINES`], as the runs of lit dots the screen would show in its cell.
fn glyphs() -> Vec<Vec<Outline>> {
    let rom = CharRom::new(CharSet::default().bytes()).expect("the built-in generator is 1K");
    let video = VideoConfig::default();
    let mut out = Vec::new();
    for (line, codes) in LINES.iter().enumerate() {
        for (col, &code) in codes.iter().enumerate() {
            let mut runs = Vec::new();
            for sy in 0..CELL_H {
                let mut sx = 0;
                while sx < CELL_W {
                    if !cell_pixel(&video, &rom, code, sx, sy) {
                        sx += 1;
                        continue;
                    }
                    let start = sx;
                    while sx < CELL_W && cell_pixel(&video, &rom, code, sx, sy) {
                        sx += 1;
                    }
                    runs.push(Outline::rect(
                        TEXT_X + (col * CELL_W + start) as i32 * DOT_W,
                        TEXT_Y + (line * CELL_H + sy) as i32 * DOT_H,
                        (sx - start) as i32 * DOT_W,
                        DOT_H,
                    ));
                }
            }
            out.push(runs);
        }
    }
    out
}

/// The keys, a row at a time.
fn keys() -> Vec<Vec<Outline>> {
    ROWS.iter()
        .map(|&(start, top, widths)| {
            let mut x = start;
            widths
                .iter()
                .map(|&quarters| {
                    let key = Outline::rect(x, top, quarters * QUARTER - KEY_GAP, KEY_H);
                    x += quarters * QUARTER;
                    key
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use trs80_core::{
        CellRect, InputSource, Machine, MachineConfig, Roms, Stop, StopReason, StopSet,
        TypingTiming, COLS, VRAM_BASE,
    };

    /// Every outline of both drawings.
    fn every_outline() -> Vec<Outline> {
        picture()
            .into_iter()
            .chain(silhouette())
            .flat_map(|l| l.outlines)
            .collect()
    }

    fn contains(outer: &Outline, inner: &Outline) -> bool {
        inner.x >= outer.x
            && inner.y >= outer.y
            && inner.x + inner.w <= outer.x + outer.w
            && inner.y + inner.h <= outer.y + outer.h
    }

    /// Run the machine until `needle` is on screen.
    fn run_until_shown(m: &mut Machine, needle: &str) {
        let stops = StopSet::new().with(Stop::ScreenContains {
            rect: CellRect::FULL,
            needle: needle.into(),
        });
        let out = m.run_until(&stops, m.cycles() + Machine::ms_to_cycles(2000.0));
        assert!(
            matches!(out.reason, StopReason::Condition(_)),
            "never saw {needle:?}"
        );
    }

    /// The dots a drawing's text lights, one grid square per dot.
    fn dots(runs: &[Outline]) -> Vec<(i32, i32)> {
        let mut out: Vec<(i32, i32)> = runs
            .iter()
            .flat_map(|r| {
                (0..r.w / DOT_W).map(move |i| ((r.x - TEXT_X) / DOT_W + i, (r.y - TEXT_Y) / DOT_H))
            })
            .collect();
        out.sort_unstable();
        out
    }

    /// The screen is the machine's own at the prompt: the codes are the ones video RAM holds
    /// at READY, and every dot is one the screen's renderer lights for them.
    #[test]
    fn the_screen_is_the_machines_at_ready() {
        let mut m = Machine::new(MachineConfig::base_16k(), Roms::embedded()).expect("16K");
        run_until_shown(&mut m, "MEM SIZE");
        let until = m.type_text("\n", &TypingTiming::SAFE, InputSource::Agent);
        m.run_to_cycle(until);
        run_until_shown(&mut m, "READY");

        let (col, row) = m.cursor();
        assert_eq!(col, 1, "the cursor sits just after the prompt");
        let line = |r: u8, n: usize| m.read_bytes(VRAM_BASE + u16::from(r) * COLS as u16, n);
        assert_eq!(line(row - 1, 5), LINES[0], "READY, on the line above");
        assert_eq!(
            line(row, 2),
            LINES[1],
            "the prompt and the cursor the ROM writes"
        );

        // Every dot the screen lights for those codes is lit in the drawing, and no other.
        let rom = CharRom::new(CharSet::default().bytes()).unwrap();
        let video = VideoConfig::default();
        let mut lit = Vec::new();
        for (l, r) in [(0, row - 1), (1, row)] {
            for (c, code) in line(r, LINES[l].len()).into_iter().enumerate() {
                for sy in 0..CELL_H {
                    for sx in 0..CELL_W {
                        if cell_pixel(&video, &rom, code, sx, sy) {
                            lit.push(((c * CELL_W + sx) as i32, (l * CELL_H + sy) as i32));
                        }
                    }
                }
            }
        }
        lit.sort_unstable();
        let drawn: Vec<Outline> = glyphs().into_iter().flatten().collect();
        assert_eq!(dots(&drawn), lit);
    }

    /// The machine stays inside the circle the most cautious mask leaves: 66/72 of the side
    /// across, centred on the square.
    #[test]
    fn the_machine_stays_inside_the_circle_any_mask_keeps() {
        let centre = GRID as f32 / 2.0;
        let limit = GRID as f32 * 33.0 / 72.0;
        for o in every_outline() {
            let corners = [
                (o.x, o.y, 1, 1),
                (o.x + o.w, o.y, -1, 1),
                (o.x + o.w, o.y + o.h, -1, -1),
                (o.x, o.y + o.h, 1, -1),
            ];
            for (&(cx, cy, sx, sy), &r) in corners.iter().zip(o.radii.iter()) {
                // The farthest point of a rounded corner is on its arc, out from the arc's
                // centre; a square corner is its own farthest point.
                let (ax, ay) = ((cx + sx * r) as f32, (cy + sy * r) as f32);
                let reach = ((ax - centre).powi(2) + (ay - centre).powi(2)).sqrt() + r as f32;
                assert!(reach <= limit, "{o:?} reaches {reach} of {limit}");
            }
        }
    }

    #[test]
    fn the_parts_sit_where_they_belong() {
        assert!(contains(&MONITOR, &SCREEN), "the screen is in the monitor");
        const {
            assert!(
                MONITOR.y + MONITOR.h + 24 <= BASE.y,
                "the tile shows between the monitor and the keyboard"
            )
        };
        assert!(contains(&BASE, &PLATE), "the plate sits on the base");

        // The text keeps clear of the screen's rounded corners.
        let r = SCREEN.radii[0];
        let inner = Outline::rect(
            SCREEN.x + r,
            SCREEN.y + r,
            SCREEN.w - 2 * r,
            SCREEN.h - 2 * r,
        );
        for run in glyphs().into_iter().flatten() {
            assert!(
                contains(&inner, &run),
                "{run:?} is clear of the screen's edge"
            );
        }

        // The machine's 53 keys, inside the plate and clear of its rounded corners, none of
        // them touching another.
        let rows = keys();
        assert_eq!(rows.iter().map(Vec::len).sum::<usize>(), 53);
        let r = PLATE.radii[0];
        let inner = Outline::rect(PLATE.x + r, PLATE.y, PLATE.w - 2 * r, PLATE.h);
        for row in &rows {
            for pair in row.windows(2) {
                assert!(pair[0].x + pair[0].w < pair[1].x, "{pair:?} touch");
            }
            for key in row {
                assert!(contains(&inner, key), "{key:?} is on the plate");
            }
        }
        for pair in rows.windows(2) {
            assert!(pair[0][0].y + KEY_H < pair[1][0].y, "the rows are apart");
        }

        // No corner is rounder than its rectangle can hold.
        for o in every_outline() {
            for r in o.radii {
                assert!(r >= 0 && 2 * r <= o.w.min(o.h), "{o:?}");
            }
        }
    }

    /// The silhouette is solid where the machine is light and open where it is dark, so a tint
    /// still shows a screen and keys.
    #[test]
    fn the_silhouette_is_open_where_the_picture_is_dark() {
        let mut image = Image::new(GRID as u32);
        image.paint(&silhouette(), 0.0, 0.0, GRID as f32);
        let rgba = image.rgba();
        let alpha = |x: i32, y: i32| rgba[(y * GRID + x) as usize * 4 + 3];

        let first_key = keys()[0][0];
        assert_eq!(
            alpha(first_key.x + 10, first_key.y + 10),
            0,
            "a key is a hole"
        );
        assert_eq!(alpha(700, 500), 0, "the screen is a hole");
        assert_eq!(alpha(512, 596), 0, "so is the gap above the keyboard");

        assert_eq!(alpha(180, 700), 255, "the plate's rim is solid");
        assert_eq!(alpha(250, 300), 255, "so is the monitor's bezel");
        let dot = glyphs()[0][0];
        assert_eq!(alpha(dot.x + 3, dot.y + 7), 255, "and the text");
    }
}
