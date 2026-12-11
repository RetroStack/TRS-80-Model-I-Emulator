//! The screen as the window draws it: the shaded picture, the texture it is cached in, the panel it
//! is laid out in, and the screenshot taken from it.

use super::*;

/// Everything the screen texture is built from.
///
/// The picture used to be cached on `(vram_version, alt_charset)` alone, and the two
/// display toggles changed how it was *built* without saying so — so neither took
/// effect until the machine next wrote to video RAM. At a `READY` prompt that is never:
/// the Level II cursor does not blink, and `Video::write` only bumps the version on a
/// real byte change. Both checkboxes were therefore dead exactly when someone would be
/// looking at them. `wide` was missing for the same reason: switching to 32 columns is
/// a write to port `FF`, which touches no video RAM at all.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct TextureKey {
    pub(crate) vram_version: u64,
    pub(crate) alt_charset: bool,
    pub(crate) wide: bool,
    pub(crate) scanlines: bool,
    pub(crate) green: bool,
}

/// Colour a rendered bitmap: [`trs80_host::screen::shade`], as the `Color32`s a texture takes.
///
/// Returns `bmp.h * ROWS_PER_DOT` rows, unconditionally, so the texture is one size and the
/// toggles change only its colours. Split out of the texture build so it can be tested without a
/// GL context, a `Session` or a window.
pub(crate) fn shade(bmp: &Bitmap, look: Look) -> Vec<Color32> {
    let mut rgba = vec![0u8; bmp.w * bmp.h * ROWS_PER_DOT * 4];
    trs80_host::screen::shade(bmp, look, &mut rgba);
    rgba.chunks_exact(4)
        .map(|p| Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3]))
        .collect()
}

/// The screen as RGB bytes, shaded the way the window is showing it.
///
/// Split out of `save_screenshot` because everything above it is a file dialog: this is
/// the part that decides what the picture contains, and it is the part worth testing.
///
/// Four host pixels to the dot, which is what the screenshot button's tooltip promises.
/// `shade` has already split every dot into `ROWS_PER_DOT` rows — that is where a
/// scanline lives — so the vertical scale makes up the difference rather than repeating
/// rows that already differ.
pub(crate) fn shaded_rgb(bmp: &Bitmap, look: Look) -> (usize, usize, Vec<u8>) {
    const X_SCALE: usize = 4;
    let y_scale = X_SCALE / ROWS_PER_DOT;
    let shaded = shade(bmp, look);
    let (w, h) = (bmp.w * X_SCALE, bmp.h * ROWS_PER_DOT * y_scale);
    let mut rgb = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        let row = (y / y_scale) * bmp.w;
        for x in 0..w {
            let c = shaded[row + x / X_SCALE];
            rgb.extend_from_slice(&[c.r(), c.g(), c.b()]);
        }
    }
    (w, h, rgb)
}

impl App {
    /// Rebuild the screen texture from the published video RAM.
    pub(crate) fn refresh_texture(&mut self, ctx: &egui::Context, view: &MachineView) {
        let key = TextureKey {
            vram_version: view.vram_version,
            alt_charset: view.alt_charset,
            wide: view.wide,
            scanlines: self.scanlines,
            green: self.green,
        };
        if self.texture.is_some() && self.drawn == Some(key) {
            return;
        }
        self.drawn = Some(key);

        // Render through the core so the window and the agent cannot disagree about
        // what the screen looks like.
        let bmp = trs80_core::render_ram(
            &view.vram,
            view.wide,
            view.config.lowercase_mod,
            &view.config.video,
            self.chargen.select(view.alt_charset),
            CellRect::FULL,
        );
        let pixels = shade(
            &bmp,
            Look {
                green: key.green,
                scanlines: key.scanlines,
            },
        );
        let image = ColorImage {
            size: [SCREEN_W, SCREEN_H * ROWS_PER_DOT],
            pixels,
            // The *logical* size stays one unit per dot: `screen_panel` lays the picture
            // out from `SCREEN_W`/`SCREEN_H` and paints it over the full 0..1 UV range,
            // so the extra rows are resolution, not geometry.
            source_size: egui::Vec2::new(SCREEN_W as f32, SCREEN_H as f32),
        };
        match &mut self.texture {
            Some(t) => t.set(image, TextureOptions::NEAREST),
            None => {
                self.texture =
                    Some(ctx.load_texture("trs80-screen", image, TextureOptions::NEAREST))
            }
        }
    }

    pub(crate) fn screen_panel(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        let avail = ui.available_size();
        // Integer scaling keeps dots crisp; the aspect factor squeezes them
        // horizontally the way the real raster does.
        let mut scale = (avail.x / (SCREEN_W as f32 * PIXEL_ASPECT))
            .min(avail.y / SCREEN_H as f32)
            .max(0.5);
        // The comment above has always claimed integer scaling and the arithmetic has
        // never done it, so a dot could be 2.97 host pixels and the scanline dimming
        // landed unevenly. Now it is a choice, because flooring costs a border.
        if self.integer_scale && scale >= 1.0 {
            scale = scale.floor();
        }
        let size = egui::vec2(
            SCREEN_W as f32 * PIXEL_ASPECT * scale,
            SCREEN_H as f32 * scale,
        );
        // The screen's text is its label, so a screen reader can read what a sighted person
        // sees. Read again when the screen changes, not every frame.
        if self.screen_said.0 != view.vram_version {
            let rect = trs80_core::CellRect::FULL;
            let encoding = trs80_core::TextEncoding::Unicode;
            if let Ok(text) = self
                .session
                .try_with(move |ctx| ctx.machine.text(rect, encoding, true))
            {
                self.screen_said = (view.vram_version, text);
            }
        }
        let label = format!("TRS-80 screen: {}", self.screen_said.1);
        ui.centered_and_justified(|ui| {
            // `Sense::CLICK`, not `Sense::click()` — the latter is `CLICK | FOCUSABLE`, so Tab
            // could park focus on the screen itself, after which `wants_keyboard_input()`
            // reported true and the guard in `handle_input` silenced the machine with no
            // widget on screen to show why.
            let (rect, hit) = ui.allocate_exact_size(size, egui::Sense::CLICK);
            hit.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &label));
            if let Some(tex) = &self.texture {
                ui.painter().rect_filled(rect, 2.0, Color32::BLACK);
                ui.painter().image(
                    tex.id(),
                    rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
        });
    }

    /// The screen as a PNG, the way the window is showing it.
    ///
    /// Rendered from video RAM rather than grabbed from the framebuffer, so no other
    /// window and no part of this one can end up in the picture, and the dot grid is
    /// exact. It then goes through the same phosphor colour and scanline dimming the
    /// screen does, because what a screenshot is for is showing someone what you are
    /// looking at — green phosphor and all.
    ///
    /// The agent's `trs80_screen` is deliberately not this: it stays one grey channel,
    /// unshaded, because its output is paid for in tokens.
    pub(crate) fn save_screenshot(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Save screenshot")
            .add_filter("PNG", &["png"])
            .set_file_name("trs80.png")
            .save_file()
        else {
            return;
        };
        let view = self.session.view();
        let bmp = trs80_core::render_ram(
            &view.vram,
            view.wide,
            view.config.lowercase_mod,
            &view.config.video,
            self.chargen.select(view.alt_charset),
            CellRect::FULL,
        );
        let look = Look {
            green: self.green,
            scanlines: self.scanlines,
        };
        let (w, h, rgb) = shaded_rgb(&bmp, look);
        match trs80_agent::encode::png_rgb(w as u32, h as u32, &rgb) {
            Ok(bytes) => match std::fs::write(&path, bytes) {
                Ok(()) => self.say(format!("wrote {}", path.display())),
                Err(e) => self.fail(format!("writing {}: {e}", path.display())),
            },
            Err(e) => self.fail(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trs80_core::VRAM_LEN;
    use trs80_host::screen::is_dim_row;

    /// A screenshot carries the phosphor colour and the scanline dimming.
    ///
    /// The picture is rendered from video RAM rather than grabbed off the screen, which
    /// is what keeps other windows out of it — and that used to mean it came out plain
    /// white on black however the window was set. What a screenshot is for is showing
    /// someone what you are looking at, so the two filters have to reach the file.
    ///
    /// The agent's encoder is deliberately not covered by this: `trs80_screen` stays one
    /// grey channel, because its output is paid for in tokens.
    #[test]
    fn a_screenshot_is_shaded_the_way_the_window_is() {
        // One lit dot, which is all this needs: it is the colour of a lit dot that the
        // two filters change.
        let mut bmp = trs80_core::video::Bitmap::new(2, 1);
        bmp.set(0, 0, true);

        let pixel = |rgb: &[u8], w: usize, x: usize, y: usize| {
            let at = (y * w + x) * 3;
            (rgb[at], rgb[at + 1], rgb[at + 2])
        };

        // White phosphor, no scanlines: every sub-row of the lit dot is the same.
        let (w, h, plain) = shaded_rgb(&bmp, Look::default());
        // Four host pixels to the dot, in both directions: two of those rows come from
        // the shading, which splits a dot in half so a scanline has somewhere to live.
        assert_eq!((w, h), (8, 4));
        let top = pixel(&plain, w, 0, 0);
        assert_eq!(top, pixel(&plain, w, 0, 3), "no scanline, no difference");
        assert_eq!(
            top,
            (
                theme::PHOSPHOR.r(),
                theme::PHOSPHOR.g(),
                theme::PHOSPHOR.b()
            ),
            "a lit dot should be the phosphor colour"
        );
        assert_eq!(
            pixel(&plain, w, 4, 0),
            (0, 0, 0),
            "an unlit dot stays black"
        );

        // Green phosphor: the lit dot is green, and green is not grey.
        let (_, _, green) = shaded_rgb(
            &bmp,
            Look {
                green: true,
                scanlines: false,
            },
        );
        let lit = pixel(&green, w, 0, 0);
        assert_eq!(lit, (theme::GREEN.r(), theme::GREEN.g(), theme::GREEN.b()));
        assert!(
            lit.1 > lit.0 && lit.1 > lit.2,
            "the green tint should actually be green, got {lit:?}"
        );

        // Scanlines: the lower half of each dot is dimmed, which is where the scan is.
        let (_, _, scanned) = shaded_rgb(
            &bmp,
            Look {
                green: false,
                scanlines: true,
            },
        );
        let bright = pixel(&scanned, w, 0, 0);
        let dim = pixel(&scanned, w, 0, 3);
        assert_eq!(bright, top, "the bright half is unchanged");
        assert!(
            dim.0 < bright.0 && dim.1 < bright.1 && dim.2 < bright.2,
            "the dim half should be darker: {dim:?} against {bright:?}"
        );
    }

    /// A screen with `READY` on it, rendered the way the window renders one.
    fn a_screen_of_text() -> Bitmap {
        let mut ram = [b' '; VRAM_LEN];
        for (i, c) in b"READY".iter().enumerate() {
            ram[i] = *c;
        }
        let roms = Roms::embedded();
        let chargen = CharGen::new(&roms).expect("the embedded character generator");
        trs80_core::render_ram(
            &ram,
            false,
            false,
            &trs80_core::VideoConfig::default(),
            chargen.select(false),
            CellRect::FULL,
        )
    }

    /// The toggle has to change pixels, not just a flag.
    ///
    /// Asserting that the cache key moved would pass while the screen stayed identical,
    /// which is exactly the state this crate shipped in. So this renders a real line of
    /// text through the core and compares the two pictures.
    #[test]
    fn scanlines_change_what_a_screen_of_text_looks_like() {
        let bmp = a_screen_of_text();
        let plain = shade(&bmp, Look::default());
        let striped = shade(
            &bmp,
            Look {
                green: false,
                scanlines: true,
            },
        );
        assert_ne!(plain, striped, "the scanline toggle changed nothing");

        // Only lit pixels on a dimmed sub-row differ, and there is at least one.
        let mut dimmed = 0;
        for y in 0..bmp.h {
            for sub in 0..ROWS_PER_DOT {
                for x in 0..bmp.w {
                    let i = (y * ROWS_PER_DOT + sub) * bmp.w + x;
                    if is_dim_row(sub) && bmp.get(x, y) {
                        assert_ne!(plain[i], striped[i], "{x},{y}.{sub} should be dimmed");
                        dimmed += 1;
                    } else {
                        assert_eq!(plain[i], striped[i], "{x},{y}.{sub} should be untouched");
                    }
                }
            }
        }
        assert!(dimmed > 0, "no lit pixel fell on a dimmed sub-row");
    }

    /// Every lit dot is half bright and half dim, which is what "thinner" means.
    ///
    /// This replaces a test that asked whether text lands on both kinds of *line*. That
    /// question mattered while the dimming picked whole dot rows and could therefore
    /// land entirely on rows no glyph ever lights — the bug that shipped the effect
    /// invisible, twice. Splitting each dot in half retires the question by
    /// construction, and this is the property that retires it: exactly half of every
    /// lit dot's rows are dimmed, so no glyph can hide the toggle and the dark band is
    /// half a dot rather than a whole one.
    #[test]
    fn every_lit_dot_is_half_bright_and_half_dim() {
        let bmp = a_screen_of_text();
        let striped = shade(
            &bmp,
            Look {
                green: false,
                scanlines: true,
            },
        );
        let two_thirds = |c: u8| (c as u16 * 2 / 3) as u8;
        let dim = Color32::from_rgba_premultiplied(
            two_thirds(theme::PHOSPHOR.r()),
            two_thirds(theme::PHOSPHOR.g()),
            two_thirds(theme::PHOSPHOR.b()),
            255,
        );
        assert_eq!(striped.len(), bmp.w * bmp.h * ROWS_PER_DOT);

        let mut lit = 0;
        for y in 0..bmp.h {
            for x in 0..bmp.w {
                if !bmp.get(x, y) {
                    continue;
                }
                lit += 1;
                let rows: Vec<Color32> = (0..ROWS_PER_DOT)
                    .map(|sub| striped[(y * ROWS_PER_DOT + sub) * bmp.w + x])
                    .collect();
                assert_eq!(
                    rows.iter().filter(|c| **c == theme::PHOSPHOR).count(),
                    ROWS_PER_DOT / 2,
                    "{x},{y} is not half bright"
                );
                assert_eq!(
                    rows.iter().filter(|c| **c == dim).count(),
                    ROWS_PER_DOT / 2,
                    "{x},{y} is not half dim"
                );
            }
        }
        assert!(lit > 0, "the fixture drew nothing");
    }

    /// And the dimming is a softening rather than a blanking.
    ///
    /// A thin line at half brightness reads as a fence. This pins that the dim colour
    /// keeps most of the phosphor rather than most of the black, so nobody "simplifies"
    /// it back to `/ 2` now that the band is half as tall.
    #[test]
    fn the_dimmed_half_is_still_clearly_lit() {
        let bmp = a_screen_of_text();
        let striped = shade(
            &bmp,
            Look {
                green: false,
                scanlines: true,
            },
        );
        let lit = (0..bmp.h * ROWS_PER_DOT)
            .flat_map(|r| (0..bmp.w).map(move |x| (r, x)))
            .find(|(r, x)| bmp.get(*x, r / ROWS_PER_DOT) && is_dim_row(r % ROWS_PER_DOT))
            .map(|(r, x)| striped[r * bmp.w + x])
            .expect("no lit pixel on a dimmed sub-row");
        assert!(
            lit.r() as u32 * 2 > theme::PHOSPHOR.r() as u32,
            "the dimmed half lost more than half its brightness: {lit:?}"
        );
        assert!(
            lit.r() < theme::PHOSPHOR.r(),
            "the dimmed half was not dimmed"
        );
    }

    /// Green is a different picture too, and was dead for the same reason.
    #[test]
    fn green_phosphor_changes_what_a_screen_of_text_looks_like() {
        let bmp = a_screen_of_text();
        assert_ne!(
            shade(&bmp, Look::default()),
            shade(
                &bmp,
                Look {
                    green: true,
                    scanlines: false
                }
            )
        );
    }

    /// Every input the picture is built from has to be in the cache key.
    ///
    /// `wide` is the one that is easy to miss: switching to 32 double-width columns is
    /// a write to port `FF`, which never touches video RAM, so the version does not
    /// move and the old key could not tell the two pictures apart.
    #[test]
    fn the_cache_key_covers_everything_that_changes_the_picture() {
        let base = TextureKey {
            vram_version: 7,
            alt_charset: false,
            wide: false,
            scanlines: false,
            green: false,
        };
        for other in [
            TextureKey {
                vram_version: 8,
                ..base
            },
            TextureKey {
                alt_charset: true,
                ..base
            },
            TextureKey { wide: true, ..base },
            TextureKey {
                scanlines: true,
                ..base
            },
            TextureKey {
                green: true,
                ..base
            },
        ] {
            assert_ne!(base, other, "this change would not repaint");
        }
    }
}
