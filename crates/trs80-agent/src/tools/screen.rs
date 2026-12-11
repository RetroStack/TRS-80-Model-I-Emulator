//! `trs80_screen`: the screen as text or as a picture, whole, by region or by what changed.

use super::*;

impl Agent {
    pub(super) fn read_text(
        &mut self,
        rect: CellRect,
        trim: bool,
        since: Option<u64>,
        ascii: bool,
    ) -> String {
        let enc = if ascii {
            TextEncoding::Ascii
        } else {
            TextEncoding::Unicode
        };
        let prev = match (since, self.seen) {
            (Some(v), Some((seen_v, hashes))) if v == seen_v => Some(hashes),
            _ => None,
        };
        let (text, version, hashes) = self.session.with(move |ctx| {
            let v = &ctx.machine.hw.video;
            let out = crate::encode::screen_text(v, rect, enc, trim, prev.as_ref());
            (out.text, v.version(), *v.row_hashes())
        });
        self.seen = Some((version, hashes));
        text
    }

    pub(super) fn screen(&mut self, r: ScreenReq) -> Result<Response, ToolError> {
        let spec = r.region.clone().unwrap_or_default();
        spec.validate()?;
        let rect = spec.resolve(self.cursor());
        let note = format!("region={},{},{},{}", rect.col, rect.row, rect.w, rect.h);

        let body = match r.mode.as_deref().unwrap_or("text") {
            "text" => Body::Text(self.read_text(rect, r.trim, r.since, r.ascii)),
            "raw" => {
                let bytes = self.session.with(move |ctx| {
                    rect.cells()
                        .map(|(c, rw)| ctx.machine.hw.video.ram()[rw as usize * 64 + c as usize])
                        .collect::<Vec<u8>>()
                });
                Body::Text(encode::base64(&bytes))
            }
            "blocks" => {
                let bmp = self
                    .session
                    .with(move |ctx| ctx.machine.hw.video.render_blocks(rect));
                match r.style.unwrap_or(PixelStyle::Ascii) {
                    PixelStyle::Braille => Body::Text(encode::braille(&bmp)),
                    PixelStyle::Png => Body::Image {
                        mime: "image/png",
                        base64: encode::base64(
                            &encode::png(&bmp, r.scale.unwrap_or(4))
                                .map_err(|e| bad(e.to_string()))?,
                        ),
                    },
                    PixelStyle::Ascii => Body::Text(bmp.to_ascii('#', '.')),
                }
            }
            "pixels" => {
                let gen = self.chargen.clone();
                let bmp = self
                    .session
                    .with(move |ctx| ctx.machine.hw.video.render(&gen, rect));
                match r.style.unwrap_or(PixelStyle::Png) {
                    PixelStyle::Png => Body::Image {
                        mime: "image/png",
                        base64: encode::base64(
                            &encode::png(&bmp, r.scale.unwrap_or(2))
                                .map_err(|e| bad(e.to_string()))?,
                        ),
                    },
                    PixelStyle::Ascii => Body::Text(bmp.to_ascii('#', ' ')),
                    PixelStyle::Braille => Body::Text(encode::braille(&bmp)),
                }
            }
            other => return Err(unknown("mode", other, &MODES)),
        };

        Ok(self.reply(&note, body))
    }
}
