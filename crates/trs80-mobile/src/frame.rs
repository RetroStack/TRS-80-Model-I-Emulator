//! Turning video RAM into pixels the platform can hand to a texture.
//!
//! The rasterising belongs to [`trs80_core::render_ram`] and the colouring to
//! [`trs80_host::screen`], which the desktop window shares. What is left here is the frame
//! the apps allocate once: its size, agreed with Kotlin and Swift to the byte, and the one call
//! that fills it with the RGBA bytes an Android `Bitmap` or a `CGImage` wants. It is
//! [`ROWS_PER_DOT`] times as tall as the machine's screen, so a scanline can be half a dot.

use trs80_core::{render_ram, CellRect, CharRom, VideoConfig, VRAM_LEN};
use trs80_host::screen::shade;
pub use trs80_host::screen::{Look, ROWS_PER_DOT};

/// Emulated dots across the screen: 64 characters of 6 dots.
pub const SCREEN_W: usize = 64 * 6;
/// Emulated dot rows: 16 character cells of 12 lines.
pub const SCREEN_H: usize = 16 * 12;

// Written out because the Android contract test reads `64 * 6` from this file; held to the
// core's own numbers here, so the two cannot part.
const _: () =
    assert!(SCREEN_W == trs80_core::video::SCREEN_W && SCREEN_H == trs80_core::video::SCREEN_H);

/// Bytes in a full frame: RGBA, at [`ROWS_PER_DOT`] rows per dot.
pub const FRAME_BYTES: usize = SCREEN_W * SCREEN_H * ROWS_PER_DOT * 4;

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
    use trs80_core::Bitmap;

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
