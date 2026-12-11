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
