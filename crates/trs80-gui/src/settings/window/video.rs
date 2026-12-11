//! The Video tab: the system ROM, the character generators and the timing of a cell.

use super::*;

impl App {
    /// Everything that decides what reaches the screen: the ROM, the generators that
    /// turn bytes into glyphs, and the timing of the cell they are drawn in.
    ///
    /// This was called "ROMs" and held no ROM — two character generators and a jumper.
    /// The system ROM is the one thing a person would look here for, and it was the one
    /// thing the window never said a word about.
    pub(super) fn settings_video_tab(&mut self, ui: &mut egui::Ui) {
        crate::widgets::group(ui, "System ROM");
        // Read-only. Every system ROM this program reads is read at startup from a flag,
        // and only the character generators below can be swapped from a file at a
        // restart. Saying which ROM is running is worth doing on its own; changing it is
        // a separate job.
        match (&self.started.roms.system, &self.started.roms.system_image) {
            (Some([a, b]), _) => {
                ui.small(format!("A: {}", a.display()));
                ui.small(format!("B: {}", b.display()));
                ui.small(self.rom_named().to_string());
            }
            (None, Some(p)) => {
                ui.small(format!("Combined image: {}", p.display()));
                ui.small(self.rom_named().to_string());
            }
            (None, None) => {
                ui.small("Level II BASIC v1.3, built in.");
            }
        }
        ui.small("Set with --rom A B or --rom-image on the command line.");

        section(ui, "Character generators", None, |rows| {
            rows.row(
                self.settings_label(Field::CharSet, "Character generator"),
                "",
                |ui| self.settings_charset_row(ui, "charset", false),
            );
            rows.row(
                self.settings_label(Field::CharSetB, "Second generator"),
                "",
                |ui| self.settings_charset_row(ui, "charset-b", true),
            );
            rows.row(
                self.settings_label(Field::Chargen, "Jumper JP4/JP5"),
                "which generator is wired up, or whether port FF chooses",
                |ui| {
                    let now = self.model.config().video.chargen;
                    let name = |j: CharGenJumper| j.describe().to_string();
                    let all = CharGenJumper::ALL;
                    let (r, picked) = enum_combo(ui, "chargen", now, all, name, "Jumper JP4/JP5");
                    if let Some(j) = picked {
                        self.model.set(Edit::Chargen(j));
                    }
                    r
                },
            );
        });
        self.settings_warnings_about(ui, |f| f == Field::Chargen);

        section(ui, "Timing", None, |rows| {
            rows.row(
                self.settings_label(Field::AllowWide, "Wide mode"),
                "32 double-width columns, which some programs switch to",
                |ui| {
                    let now = self.model.config().video.allow_wide;
                    let what = "honour port FF bit 3";
                    let (r, ticked) = tick(ui, now, what, "Wide mode: honour port FF bit 3");
                    if let Some(on) = ticked {
                        self.model.set(Edit::AllowWide(on));
                    }
                    r
                },
            );
            rows.row(
                self.settings_label(Field::GlyphLine, "Glyph first line"),
                "which of the twelve scanlines of a cell the eight glyph rows start on. 0 is \
                 top-aligned, which leaves the inter-line gap real hardware shows.",
                |ui| {
                    let mut first = self.model.config().video.glyph_first_line as u32;
                    let lines = trs80_core::GLYPH_FIRST_LINES;
                    let range = u32::from(*lines.start())..=u32::from(*lines.end());
                    let r = ui.add(egui::DragValue::new(&mut first).range(range));
                    if r.changed() {
                        self.model.set(Edit::GlyphFirstLine(first as u8));
                    }
                    r
                },
            );
        });
    }

    pub(super) fn settings_charset_row(
        &mut self,
        ui: &mut egui::Ui,
        salt: &str,
        second: bool,
    ) -> egui::Response {
        let now = if second {
            self.model.pending().charset_b.clone()
        } else {
            self.model.pending().charset.clone()
        };
        let text = match &now {
            CharSource::AsStarted => String::from("as started"),
            CharSource::Builtin(c) => format!("{} — {}", c.number(), c.describe()),
            CharSource::File(p) => p.display().to_string(),
            CharSource::Empty => String::from("empty socket"),
        };
        let make = |c: CharSource| {
            if second {
                Edit::CharSetB(c)
            } else {
                Edit::CharSet(c)
            }
        };
        let shown = text.clone();
        let picked = egui::ComboBox::from_id_salt(salt)
            .selected_text(text)
            .width(340.0)
            .show_ui(ui, |ui| {
                let started = matches!(now, CharSource::AsStarted);
                if crate::choice(ui, started, "as started").clicked() {
                    self.model.set(make(CharSource::AsStarted));
                }
                let empty = matches!(now, CharSource::Empty);
                if second && crate::choice(ui, empty, "empty socket").clicked() {
                    self.model.set(make(CharSource::Empty));
                }
                for c in CharSet::ALL {
                    let this = matches!(now, CharSource::Builtin(b) if b == c);
                    let text = format!("{} — {}", c.number(), c.describe());
                    if crate::choice(ui, this, text).clicked() {
                        self.model.set(make(CharSource::Builtin(c)));
                    }
                }
                // No filter: a dumped 2316 is as often `.bin`, `.rom` or nothing at all,
                // and the size check below is the test that matters.
                let file = matches!(now, CharSource::File(_));
                if crate::choice(ui, file, "From file…").clicked() {
                    let title = if second {
                        "Second character generator"
                    } else {
                        "Character generator"
                    };
                    if let Some(p) = crate::widgets::open_file(title, "", &[], None) {
                        match crate::read_chargen(&p) {
                            Ok(_) => self.model.set(make(CharSource::File(p))),
                            Err(e) => self.fail(e),
                        }
                    }
                }
            });
        let name = if second {
            "Second generator"
        } else {
            "Character generator"
        };
        crate::named(&picked.response, name, &shown);
        picked.response
    }
}
