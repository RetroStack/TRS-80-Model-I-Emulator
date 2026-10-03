//! Painting the drawing into pixels.

use crate::{Fill, Layer, Outline, Rgb, GRID};

/// Samples a side of every pixel: sixteen in all, so an edge has seventeen shades.
const SAMPLES: usize = 4;

/// An image being painted, one premultiplied `[r, g, b, a]` per pixel, each 0 to 1.
///
/// A layer is sampled whole before it is laid down, so two of its outlines that touch leave no
/// seam where they meet, as two layers painted one after the other would. The arithmetic is `+`,
/// `-`, `*`, `/` and rounding, with no square roots or trigonometry, so a drawing paints to the
/// same bytes on every machine.
pub struct Image {
    size: usize,
    px: Vec<[f32; 4]>,
}

impl Image {
    /// A transparent image, `size` pixels square.
    pub fn new(size: u32) -> Image {
        let size = size as usize;
        Image {
            size,
            px: vec![[0.0; 4]; size * size],
        }
    }

    /// Cover the whole image in one colour.
    pub fn fill(&mut self, colour: Rgb) {
        let c = solid(colour);
        self.px.iter_mut().for_each(|p| *p = c);
    }

    /// Paint `layers`, bottom first, with the drawing's square laid on the `side`-pixel square
    /// whose top-left corner is at `x`, `y`.
    pub fn paint(&mut self, layers: &[Layer], x: f32, y: f32, side: f32) {
        let scale = side / GRID as f32;
        for layer in layers {
            self.paint_layer(layer, x, y, scale);
        }
    }

    /// Straight RGBA, a byte a channel, row by row. A pixel nothing covered is all zero, colour
    /// included, because some readers take the bytes as premultiplied.
    pub fn rgba(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.px.len() * 4);
        for p in &self.px {
            let alpha = byte(p[3]);
            if alpha == 0 {
                out.extend_from_slice(&[0; 4]);
            } else {
                out.extend_from_slice(&[byte(p[0] / p[3]), byte(p[1] / p[3]), byte(p[2] / p[3])]);
                out.push(alpha);
            }
        }
        out
    }

    /// RGB, a byte a channel, row by row: only for an image covered everywhere, since RGB has
    /// nowhere to say a pixel is not.
    pub fn rgb(&self) -> Option<Vec<u8>> {
        if self.px.iter().any(|p| byte(p[3]) != 255) {
            return None;
        }
        Some(
            self.px
                .iter()
                .flat_map(|p| [byte(p[0] / p[3]), byte(p[1] / p[3]), byte(p[2] / p[3])])
                .collect(),
        )
    }

    fn paint_layer(&mut self, layer: &Layer, x: f32, y: f32, scale: f32) {
        let Some((x0, y0, x1, y1)) = self.reach(&layer.outlines, x, y, scale) else {
            return;
        };
        // Which of the layer's samples it covers, over the pixels it can reach.
        let w = (x1 - x0) * SAMPLES;
        let h = (y1 - y0) * SAMPLES;
        let mut covered = vec![false; w * h];
        for o in &layer.outlines {
            let Some((ox0, oy0, ox1, oy1)) = self.reach(core::slice::from_ref(o), x, y, scale)
            else {
                continue;
            };
            for sy in (oy0 - y0) * SAMPLES..(oy1 - y0) * SAMPLES {
                let gy = (sample(y0 * SAMPLES + sy) - y) / scale;
                for sx in (ox0 - x0) * SAMPLES..(ox1 - x0) * SAMPLES {
                    let gx = (sample(x0 * SAMPLES + sx) - x) / scale;
                    if inside(o, gx, gy) {
                        let s = &mut covered[sy * w + sx];
                        *s = match layer.fill {
                            Fill::NonZero => true,
                            Fill::EvenOdd => !*s,
                        };
                    }
                }
            }
        }
        // Lay it down: each pixel by the share of its samples the layer covers.
        let c = solid(layer.colour);
        for py in y0..y1 {
            for px in x0..x1 {
                let mut hits = 0;
                for sy in 0..SAMPLES {
                    let row = ((py - y0) * SAMPLES + sy) * w + (px - x0) * SAMPLES;
                    hits += covered[row..row + SAMPLES].iter().filter(|&&s| s).count();
                }
                if hits == 0 {
                    continue;
                }
                let share = hits as f32 / (SAMPLES * SAMPLES) as f32;
                let p = &mut self.px[py * self.size + px];
                for (ch, &v) in p.iter_mut().zip(c.iter()) {
                    *ch = v * share + *ch * (1.0 - share);
                }
            }
        }
    }

    /// The pixels the outlines can touch, as `x0, y0, x1, y1`, or `None` if none are on the
    /// image.
    fn reach(
        &self,
        outlines: &[Outline],
        x: f32,
        y: f32,
        scale: f32,
    ) -> Option<(usize, usize, usize, usize)> {
        let left = outlines.iter().map(|o| o.x).min()?;
        let top = outlines.iter().map(|o| o.y).min()?;
        let right = outlines.iter().map(|o| o.x + o.w).max()?;
        let bottom = outlines.iter().map(|o| o.y + o.h).max()?;
        let clamp = |v: f32| (v.max(0.0) as usize).min(self.size);
        let x0 = clamp((x + left as f32 * scale).floor());
        let y0 = clamp((y + top as f32 * scale).floor());
        let x1 = clamp((x + right as f32 * scale).ceil());
        let y1 = clamp((y + bottom as f32 * scale).ceil());
        (x0 < x1 && y0 < y1).then_some((x0, y0, x1, y1))
    }
}

/// Where sample `n` along an axis is, in pixels: in the middle of its share of the pixel.
fn sample(n: usize) -> f32 {
    (n as f32 + 0.5) / SAMPLES as f32
}

/// Whether the grid point `gx`, `gy` is inside `o`. Edges are half-open, so two outlines that
/// meet share no point and leave none uncovered.
fn inside(o: &Outline, gx: f32, gy: f32) -> bool {
    let (left, top) = (o.x as f32, o.y as f32);
    let (right, bottom) = ((o.x + o.w) as f32, (o.y + o.h) as f32);
    if gx < left || gx >= right || gy < top || gy >= bottom {
        return false;
    }
    let [tl, tr, br, bl] = o.radii.map(|r| r as f32);
    within(
        gx,
        gy,
        left + tl,
        top + tl,
        tl,
        gx < left + tl && gy < top + tl,
    ) && within(
        gx,
        gy,
        right - tr,
        top + tr,
        tr,
        gx >= right - tr && gy < top + tr,
    ) && within(
        gx,
        gy,
        right - br,
        bottom - br,
        br,
        gx >= right - br && gy >= bottom - br,
    ) && within(
        gx,
        gy,
        left + bl,
        bottom - bl,
        bl,
        gx < left + bl && gy >= bottom - bl,
    )
}

/// Whether a point in a corner's square is inside the corner's arc; anywhere else, it is.
fn within(gx: f32, gy: f32, cx: f32, cy: f32, r: f32, in_corner: bool) -> bool {
    let (dx, dy) = (gx - cx, gy - cy);
    !in_corner || dx * dx + dy * dy <= r * r
}

/// A colour as an opaque premultiplied pixel.
fn solid(c: Rgb) -> [f32; 4] {
    [
        f32::from(c.0) / 255.0,
        f32::from(c.1) / 255.0,
        f32::from(c.2) / 255.0,
        1.0,
    ]
}

/// A channel, 0 to 1, as the nearest byte.
fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PHOSPHOR, TILE};

    fn layer(fill: Fill, outlines: Vec<Outline>) -> Layer {
        Layer {
            colour: PHOSPHOR,
            fill,
            outlines,
        }
    }

    fn pixel(rgba: &[u8], size: usize, x: usize, y: usize) -> [u8; 4] {
        let i = (y * size + x) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    }

    const LIT: [u8; 4] = [PHOSPHOR.0, PHOSPHOR.1, PHOSPHOR.2, 255];

    /// An edge on a pixel boundary is a hard edge: no pixel is shared between in and out.
    #[test]
    fn edges_on_whole_pixels_are_hard() {
        let mut image = Image::new(8);
        // A quarter of the grid in from each side: pixels 2 to 5 at eight pixels a side.
        let square = Outline::rect(GRID / 4, GRID / 4, GRID / 2, GRID / 2);
        image.paint(&[layer(Fill::NonZero, vec![square])], 0.0, 0.0, 8.0);
        let rgba = image.rgba();
        for y in 0..8 {
            for x in 0..8 {
                let expect = if (2..6).contains(&x) && (2..6).contains(&y) {
                    LIT
                } else {
                    [0; 4]
                };
                assert_eq!(pixel(&rgba, 8, x, y), expect, "({x}, {y})");
            }
        }
    }

    /// Two outlines of one layer that meet inside a pixel cover it between them, with no seam.
    #[test]
    fn outlines_meeting_inside_a_pixel_leave_no_seam() {
        let mut image = Image::new(7);
        let halves = vec![
            Outline::rect(0, 0, GRID / 2, GRID),
            Outline::rect(GRID / 2, 0, GRID / 2, GRID),
        ];
        // At seven pixels a side the halves meet in the middle of pixel 3.
        image.paint(&[layer(Fill::NonZero, halves)], 0.0, 0.0, 7.0);
        let rgba = image.rgba();
        for x in 0..7 {
            assert_eq!(pixel(&rgba, 7, x, 3), LIT, "pixel {x}");
        }
    }

    #[test]
    fn even_odd_cuts_a_hole() {
        let mut image = Image::new(4);
        let ring = vec![
            Outline::rect(0, 0, GRID, GRID),
            Outline::rect(GRID / 4, GRID / 4, GRID / 2, GRID / 2),
        ];
        image.paint(&[layer(Fill::EvenOdd, ring)], 0.0, 0.0, 4.0);
        let rgba = image.rgba();
        assert_eq!(pixel(&rgba, 4, 0, 0), LIT, "the ring");
        assert_eq!(pixel(&rgba, 4, 1, 2), [0; 4], "the hole");
    }

    /// An edge part-way across a pixel shades it, in the layer's own colour; a pixel it does
    /// not reach is zero through and through, colour included.
    #[test]
    fn a_partly_covered_pixel_is_the_colour_at_part_strength() {
        let mut image = Image::new(4);
        let disc = Outline {
            x: 100,
            y: 100,
            w: 600,
            h: 600,
            radii: [300; 4],
        };
        image.paint(&[layer(Fill::NonZero, vec![disc])], 0.0, 0.0, 4.0);
        let rgba = image.rgba();
        let mut partial = 0;
        for p in rgba.chunks(4) {
            match p[3] {
                0 => assert_eq!(p, [0; 4]),
                255 => assert_eq!(p, LIT),
                _ => {
                    partial += 1;
                    for (got, want) in p[..3].iter().zip(LIT) {
                        assert!(got.abs_diff(want) <= 1, "{p:?}");
                    }
                }
            }
        }
        assert!(partial > 0, "a disc this size has an anti-aliased rim");
    }

    #[test]
    fn rgb_waits_for_an_image_covered_everywhere() {
        let mut image = Image::new(4);
        assert_eq!(image.rgb(), None, "transparent");
        image.fill(TILE);
        let tile = [TILE.0, TILE.1, TILE.2];
        assert_eq!(image.rgb(), Some(tile.repeat(16)), "opaque");
        // Anything painted over an opaque image leaves it opaque.
        let half = Outline::rect(0, 0, 300, 300);
        image.paint(&[layer(Fill::NonZero, vec![half])], 0.0, 0.0, 4.0);
        assert!(image.rgb().is_some());
    }
}
