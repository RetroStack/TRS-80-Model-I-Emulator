//! Turning video RAM into pixels the platform can hand to a texture.
//!
//! The rasterising itself belongs to [`trs80_core::render_ram`], which the desktop
//! window, the agent and the tests all go through — two renderers would drift, and the
//! whole point of putting it in the core was that they cannot. What is left here is the
//! part that is genuinely presentation: the phosphor colour, the scanline dimming, and
//! packing the result as the RGBA bytes an Android `Bitmap`, a `CGImage` or an `MTLTexture`
//! wants.
//!
//! # Why the texture is twice as tall as the machine's screen
//!
//! A scanline has to be *half a dot* tall. At one output row per emulated dot the
//! dimming could only darken a whole row of dots, and at the four-or-so screen pixels
//! per dot a phone gives you that is a four-pixel black bar under every four-pixel dot —
//! half the picture, in stripes. A photograph of a real tube shows a thin softening
//! between scans, not a fence. So each dot becomes two rows and the lower one is dimmed.
//!
//! The extra rows are resolution, not geometry: the view still lays the picture out at
//! [`SCREEN_W`] by [`SCREEN_H`] logical dots and lets the sampler stretch.

use trs80_core::{render_ram, Bitmap, CellRect, CharRom, VideoConfig, VRAM_LEN};

/// Emulated dots across the screen: 64 characters of 6 dots.
pub const SCREEN_W: usize = 64 * 6;
/// Emulated dot rows: 16 character cells of 12 lines.
pub const SCREEN_H: usize = 16 * 12;

/// Output rows per emulated dot. See the module doc.
pub const ROWS_PER_DOT: usize = 2;

/// Bytes in a full frame: RGBA, at [`ROWS_PER_DOT`] rows per dot.
pub const FRAME_BYTES: usize = SCREEN_W * SCREEN_H * ROWS_PER_DOT * 4;

/// A P4 white-ish tube, warmed very slightly — what a television showed.
pub const PHOSPHOR: [u8; 3] = [0xE8, 0xEC, 0xE4];
/// The green-screen conversion, for anyone who had a monitor instead.
pub const GREEN: [u8; 3] = [0x66, 0xFF, 0x88];

/// How the picture is tinted and whether it is scanned.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Look {
    pub green: bool,
    pub scanlines: bool,
}

impl Look {
    fn ink(self) -> [u8; 3] {
        if self.green {
            GREEN
        } else {
            PHOSPHOR
        }
    }
}

/// Which output sub-row inside a dot is the dimmed one: the lower half.
///
/// Dimming *within* a dot rather than choosing whole dot rows is also what makes the
/// effect impossible to render invisible. Rows 8 to 11 of each twelve-row cell are blank
/// by construction, and the last glyph row is blank for every character without a
/// descender — so a scheme that dimmed whole rows would recolour nothing at all for most
/// text. Every lit dot has a bright half and a dim half, so no glyph can hide it.
const fn is_dim_row(sub: usize) -> bool {
    sub == ROWS_PER_DOT - 1
}

/// Two thirds rather than half.
///
/// Halved was right when the dim band was a whole dot tall and had to read as a scan
/// rather than as dirt. At half a dot the same contrast reads as a fence, and a tube's
/// gap is a softening. `u16` on the way through because `0xE8 * 2` does not fit in a
/// `u8`.
const fn dimmed(c: u8) -> u8 {
    (c as u16 * 2 / 3) as u8
}

/// Colour a rendered bitmap into RGBA, dimming the lower half of each dot when asked.
///
/// Writes exactly [`FRAME_BYTES`] and returns the number of rows written, so the caller
/// can size a texture without repeating the arithmetic. Unconditionally the same size
/// whatever the look is: the toggles change colours, never the buffer.
pub fn shade(bmp: &Bitmap, look: Look, out: &mut [u8]) -> (usize, usize) {
    let (w, rows) = (bmp.w, bmp.h * ROWS_PER_DOT);
    assert!(
        out.len() >= w * rows * 4,
        "frame buffer is {} bytes, needs {}",
        out.len(),
        w * rows * 4
    );
    let ink = look.ink();
    let dim = [dimmed(ink[0]), dimmed(ink[1]), dimmed(ink[2])];

    for y in 0..bmp.h {
        for sub in 0..ROWS_PER_DOT {
            let faint = look.scanlines && is_dim_row(sub);
            let lit = if faint { &dim } else { &ink };
            let base = (y * ROWS_PER_DOT + sub) * w * 4;
            for x in 0..w {
                let o = base + x * 4;
                let c: &[u8; 3] = if bmp.get(x, y) { lit } else { &[0, 0, 0] };
                out[o] = c[0];
                out[o + 1] = c[1];
                out[o + 2] = c[2];
                // Opaque. The screen is a tube, not a layer with something behind it,
                // and a premultiplied surface with a zero alpha would show the app's
                // background through the dark parts of the picture.
                out[o + 3] = 0xFF;
            }
        }
    }
    (w, rows)
}

/// Rasterise the whole screen and colour it, in one call.
pub fn draw(
    vram: &[u8; VRAM_LEN],
    wide: bool,
    lowercase_mod: bool,
    cfg: &VideoConfig,
    rom: &CharRom,
    look: Look,
    out: &mut [u8],
) -> (usize, usize) {
    let bmp = render_ram(vram, wide, lowercase_mod, cfg, rom, CellRect::FULL);
    shade(&bmp, look, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dot(w: usize, x: usize, y: usize, buf: &[u8]) -> [u8; 4] {
        let o = (y * w + x) * 4;
        [buf[o], buf[o + 1], buf[o + 2], buf[o + 3]]
    }

    /// One lit dot becomes two output rows, and only the lower one is dimmed.
    ///
    /// The failure this guards is silent: a scanline scheme that dims nothing still
    /// produces a perfectly good picture, and the toggle in the settings sheet then does
    /// nothing at all with no way to tell from looking at it.
    #[test]
    fn a_scanline_dims_the_lower_half_of_a_dot_and_nothing_else() {
        let mut bmp = Bitmap::new(2, 1);
        bmp.set(0, 0, true);
        let mut buf = vec![0u8; 2 * ROWS_PER_DOT * 4];

        let (w, rows) = shade(&bmp, Look::default(), &mut buf);
        assert_eq!((w, rows), (2, 2), "one dot row becomes two output rows");
        assert_eq!(dot(w, 0, 0, &buf)[..3], PHOSPHOR, "the bright half");
        assert_eq!(
            dot(w, 0, 1, &buf)[..3],
            PHOSPHOR,
            "and with scanlines off, so is the other"
        );

        let scanned = Look {
            scanlines: true,
            ..Look::default()
        };
        shade(&bmp, scanned, &mut buf);
        assert_eq!(dot(w, 0, 0, &buf)[..3], PHOSPHOR, "the top half stays lit");
        let lower = dot(w, 0, 1, &buf);
        assert_ne!(lower[..3], PHOSPHOR, "the lower half should be dimmed");
        assert!(
            lower[0] > 0 && lower[1] > 0,
            "dimmed, not blacked out: {lower:?}"
        );
        // And an unlit dot stays black in both halves, so the effect cannot leak into
        // the background and turn the picture grey.
        assert_eq!(dot(w, 1, 0, &buf), [0, 0, 0, 0xFF]);
        assert_eq!(dot(w, 1, 1, &buf), [0, 0, 0, 0xFF]);
    }

    /// Every pixel is opaque, lit or not.
    ///
    /// A zero alpha in the dark parts would let the app's own background through, which
    /// on a phone in dark mode looks like the screen is translucent rather than off.
    #[test]
    fn the_picture_is_opaque_everywhere() {
        let mut bmp = Bitmap::new(3, 2);
        bmp.set(1, 1, true);
        let mut buf = vec![0u8; 3 * 2 * ROWS_PER_DOT * 4];
        let (w, rows) = shade(&bmp, Look::default(), &mut buf);
        for y in 0..rows {
            for x in 0..w {
                assert_eq!(dot(w, x, y, &buf)[3], 0xFF, "({x},{y}) is transparent");
            }
        }
    }

    /// The green tint replaces the phosphor and changes nothing else.
    #[test]
    fn green_changes_the_ink_and_not_the_geometry() {
        let mut bmp = Bitmap::new(1, 1);
        bmp.set(0, 0, true);
        let mut white = vec![0u8; ROWS_PER_DOT * 4];
        let mut green = vec![0u8; ROWS_PER_DOT * 4];
        let a = shade(&bmp, Look::default(), &mut white);
        let b = shade(
            &bmp,
            Look {
                green: true,
                ..Look::default()
            },
            &mut green,
        );
        assert_eq!(a, b, "the tint moved the picture");
        assert_eq!(green[..3], GREEN);
        assert_ne!(white[..3], green[..3]);
    }

    /// A full frame is exactly the size the constant promises.
    ///
    /// The app allocates one direct buffer of `FRAME_BYTES` once and reuses it for the
    /// life of the process, so a mismatch is a crash on the first frame rather than a
    /// resize.
    #[test]
    fn a_full_frame_is_the_size_the_constant_says() {
        let bmp = Bitmap::new(SCREEN_W, SCREEN_H);
        let mut buf = vec![0u8; FRAME_BYTES];
        let (w, rows) = shade(&bmp, Look::default(), &mut buf);
        assert_eq!(w * rows * 4, FRAME_BYTES);
    }
}
