//! The Video tab: the system ROM, the character generators and the timing of a cell, in three
//! parts: ROMs, Characters and Options.

use super::*;
// The form kit's section, which takes the place of the old heading-and-grid one here.
use crate::form::{section, switch};

impl App {
    /// Everything that decides what reaches the screen: the ROM, the generators that
    /// turn bytes into glyphs, and the timing of the cell they are drawn in.
    ///
    /// This was called "ROMs" and held no ROM — two character generators and a jumper.
    /// The system ROM is the one thing a person would look here for, and it was the one
    /// thing the window never said a word about.
    pub(super) fn settings_video_tab(&mut self, ui: &mut egui::Ui) {
        match self.parts.of(Tab::Video) {
            Some(Part::Characters) => self.settings_characters_part(ui),
            Some(Part::Options) => self.settings_options_part(ui),
            _ => self.settings_roms_part(ui),
        }
    }

    /// The system ROM that is running, and where it came from. Read-only: every system ROM
    /// this program reads is read at startup from a flag, and only the character generators
    /// can be swapped from a file at a restart. Saying which ROM is running is worth doing on
    /// its own; changing it is a separate job.
    fn settings_roms_part(&mut self, ui: &mut egui::Ui) {
        let focus = crate::Focus::Takes;
        let footer = "Set with --rom A B or --rom-image on the command line.";
        let system = self.started.roms.system.clone();
        let image = self.started.roms.system_image.clone();
        let running = match (&system, &image) {
            (None, None) => String::from("Level II BASIC v1.3, built in"),
            _ => self.rom_named().to_string(),
        };
        section(ui, Some("System ROM"), Some(footer), focus, |rows| {
            rows.row("Running", None, |ui, _| {
                ui.add(egui::Label::new(running).truncate())
            });
            let path = |rows: &mut crate::form::Rows<'_>, title: &str, p: &std::path::Path| {
                let shown = p.display().to_string();
                rows.row(title, None, |ui, _| {
                    ui.add(egui::Label::new(&shown).truncate())
                        .on_hover_text(&shown)
                });
            };
            match (&system, &image) {
                (Some([a, b]), _) => {
                    path(rows, "ROM A", a);
                    path(rows, "ROM B", b);
                }
                (None, Some(p)) => path(rows, "Combined Image", p),
                (None, None) => {}
            }
        });
    }

    /// The character generator in each socket.
    fn settings_characters_part(&mut self, ui: &mut egui::Ui) {
        let focus = crate::Focus::Takes;
        section(ui, Some("Character Generators"), None, focus, |rows| {
            let changed = self.model.differs(Field::CharSet);
            rows.staged("Character Generator", changed, None, |ui, _| {
                self.settings_charset_row(ui, "charset", false)
            });
            let changed = self.model.differs(Field::CharSetB);
            rows.staged("Second Generator", changed, None, |ui, _| {
                self.settings_charset_row(ui, "charset-b", true)
            });
        });
    }

    /// The jumper that picks a generator, wide mode and where a glyph starts in its cell.
    fn settings_options_part(&mut self, ui: &mut egui::Ui) {
        let focus = crate::Focus::Takes;
        section(ui, None, None, focus, |rows| {
            rows.staged(
                "Jumper JP4/JP5",
                self.model.differs(Field::Chargen),
                Some("Which generator is wired up, or whether port FF chooses."),
                |ui, _| {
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
            let name = "Wide Mode";
            rows.staged(
                name,
                self.model.differs(Field::AllowWide),
                Some(
                    "32 double-width columns, which some programs switch to: port FF bit 3 is \
                     honoured.",
                ),
                |ui, _| {
                    let mut on = self.model.config().video.allow_wide;
                    let r = switch(ui, &mut on, name, focus);
                    if r.changed() {
                        self.model.set(Edit::AllowWide(on));
                    }
                    r
                },
            );
            rows.staged(
                "Glyph First Line",
                self.model.differs(Field::GlyphLine),
                Some(
                    "Which of the twelve scanlines of a cell the eight glyph rows start on. 0 is \
                     top-aligned, which leaves the inter-line gap real hardware shows.",
                ),
                |ui, said| {
                    let mut first = self.model.config().video.glyph_first_line as u32;
                    let lines = trs80_core::GLYPH_FIRST_LINES;
                    let range = u32::from(*lines.start())..=u32::from(*lines.end());
                    let drag = egui::DragValue::new(&mut first).range(range);
                    let r = ui.add(drag).labelled_by(said.id);
                    if r.changed() {
                        self.model.set(Edit::GlyphFirstLine(first as u8));
                    }
                    r
                },
            );
        });
        self.settings_warnings_about(ui, |f| f == Field::Chargen);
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
            .width(ui.available_width().min(340.0))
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
                        "Second Character Generator"
                    } else {
                        "Character Generator"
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
            "Second Generator"
        } else {
            "Character Generator"
        };
        crate::named(&picked.response, name, &shown);
        picked.response
    }
}
