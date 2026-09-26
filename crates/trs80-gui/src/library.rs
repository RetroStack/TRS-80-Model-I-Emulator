//! The media library: a folder of tapes, disks and programs, and one click to load one.
//!
//! Two controls that are really one. In the status bar, beside Reset and Power, a
//! dropdown and a button that does the right thing with whatever is selected — that is
//! the whole feature for someone who wants to play a game. Behind `More…` a window with
//! the folder, a filter and a row per file, for someone with more than a screenful.
//!
//! # Why the scan is cached
//!
//! `update` asks for a repaint every 16 ms whether anything changed or not, and a crawl
//! is a `read_dir` per directory plus a `canonicalize` per candidate. Doing that per
//! frame would be seconds per frame on a network mount. So the scan happens when the
//! window is first opened, when Rescan is pressed, and when the folder changes — never
//! in a paint.

use crate::{App, WARN};
use trs80_host::{Media, MediaLibrary, Scan};

impl App {
    /// The library's own search path: the folder typed in the window, then whatever the
    /// command line and the environment named.
    fn library(&self) -> MediaLibrary {
        let dir = self.media_dir.trim();
        if dir.is_empty() {
            self.media.clone()
        } else {
            self.media.clone().with_dir(dir)
        }
    }

    /// Crawl, and keep the result until something asks for a fresh one.
    pub(crate) fn media_rescan(&mut self) {
        self.media_scan = Some(self.library().scan());
        // The selection is an index into the old list, which no longer means anything.
        self.media_pick = 0;
    }

    /// The scan, crawling once if this is the first time anyone asked.
    pub(crate) fn media_items(&mut self) -> &Scan {
        if self.media_scan.is_none() {
            self.media_rescan();
        }
        self.media_scan.as_ref().expect("just filled in")
    }

    /// The status bar's group: what is selected, and one button that acts on it.
    ///
    /// A dropdown rather than a button that opens a chooser, because picking a game
    /// should cost one click from the machine you are looking at — the same reasoning
    /// that keeps Pause, Reset and Power out here rather than in a tab.
    pub(crate) fn media_bar(&mut self, ui: &mut egui::Ui) {
        let empty = self.media_items().items.is_empty();
        if empty {
            // Nothing to offer and nowhere to point: say which flag would help rather
            // than showing a dead dropdown.
            if ui
                .button("Media…")
                .on_hover_text(
                    "F8 — no media folder yet. Name one with --media-dir, \
                     $TRS80_MEDIA_DIR, or in this window",
                )
                .clicked()
            {
                self.show_media = !self.show_media;
            }
            return;
        }

        let pick = self.media_pick;
        let (label, media) = {
            let scan = self.media_items();
            let item = &scan.items[pick.min(scan.items.len() - 1)];
            (item.label.clone(), item.media.clone())
        };

        ui.label("Media");
        let mut pick = pick;
        // `from_id_salt`, never `from_label`: the label is its own widget here, and
        // deriving the id from the text would tie two same-named combos together.
        egui::ComboBox::from_id_salt("media")
            .selected_text(short(&label))
            .width(200.0)
            .show_ui(ui, |ui| {
                let items: Vec<(String, String)> = self
                    .media_scan
                    .iter()
                    .flat_map(|s| s.items.iter())
                    .map(|i| (i.label.clone(), i.media.tag().to_string()))
                    .collect();
                for (n, (name, tag)) in items.iter().enumerate() {
                    ui.selectable_value(&mut pick, n, format!("{name}  ·  {tag}"));
                }
            });
        // Picking is the action. The button beside it stays, for loading the selection
        // already showing — choosing the same entry again fires nothing.
        //
        // Only this branch loads: `media_rescan` assigns `media_pick` directly, so a
        // folder that changes under the window does not put a tape in the machine.
        let (label, media) = match pick != self.media_pick {
            true => self.select_media(pick).unwrap_or((label, media)),
            false => (label, media),
        };

        // The action follows the selection, which is what makes one button enough.
        match media.why_not() {
            Some(why) => {
                ui.add_enabled(false, egui::Button::new("Load"))
                    .on_disabled_hover_text(why);
            }
            None => {
                let (text, start) = self.media_action(&media);
                if ui
                    .button(text)
                    .on_hover_text(self.media_hint(&media))
                    .clicked()
                {
                    self.accept_file(std::path::PathBuf::from(&label), start);
                }
            }
        }
        if ui
            .selectable_label(self.show_media, "More…")
            .on_hover_text("F8 — the whole folder, with a filter")
            .clicked()
        {
            self.show_media = !self.show_media;
        }
    }

    /// Move the selection to this row and load whatever is there.
    ///
    /// Picking *is* the action — the button beside the combo is for loading the row
    /// already showing. Split out of `media_bar` so the rule can be tested without a
    /// paint: everything above it is layout, and this is the whole behaviour.
    ///
    /// Returns the row it moved to, because the button below the combo describes the
    /// selection and the pair read above it is the one being replaced.
    pub(crate) fn select_media(&mut self, pick: usize) -> Option<(String, Media)> {
        self.media_pick = pick;
        let (label, media) = {
            let scan = self.media_items();
            let item = scan.items.get(pick)?;
            (item.label.clone(), item.media.clone())
        };
        // A `.bin` carries no load address, so it is listed and refused rather than
        // loaded into a machine that could not run it.
        if media.why_not().is_none() {
            let (_, start) = self.media_action(&media);
            self.accept_file(std::path::PathBuf::from(&label), start);
        }
        Some((label, media))
    }

    /// What the button says, and whether it should also start the program.
    fn media_action(&self, media: &Media) -> (String, bool) {
        match media {
            // A program that carries an entry point is worth starting: loading one and
            // leaving it sitting in memory is a step nobody wants on its own.
            Media::Program("asm") | Media::Program("cmd") => ("Load and start".into(), true),
            Media::Program(_) => ("Load".into(), false),
            // From the same helpers the click uses, not `free_*().unwrap_or(0)`. While a
            // full deck was refused, the fallback was a placeholder on a button that was
            // about to fail; now it is the promise the click keeps.
            Media::Tape => {
                let deck = self.tape_deck();
                let verb = match self.free_deck() {
                    Some(_) => "Insert in",
                    None => "Swap into",
                };
                (format!("{verb} deck {deck}"), false)
            }
            Media::Disk => match self.disk_drive() {
                Some(drive) => {
                    let verb = match self.free_drive() {
                        Some(_) => "Insert in",
                        None => "Swap into",
                    };
                    (format!("{verb} drive {drive}"), false)
                }
                None => ("Insert".into(), false),
            },
            _ => ("Load".into(), false),
        }
    }

    fn media_hint(&self, media: &Media) -> String {
        match media {
            Media::Program("bas") => {
                "tokenised straight into memory — the machine must be at READY. Type RUN \
                 to start it"
                    .into()
            }
            Media::Program(_) => {
                "assembled or unpacked straight into memory, and started at its own entry \
                 point — no emulated time at all"
                    .into()
            }
            Media::Tape => {
                let swap = match self.free_deck() {
                    Some(_) => "",
                    None => "replaces the tape in the deck. ",
                };
                format!(
                    "{swap}The machine still has to load it: type SYSTEM, then the \
                     program's name, then / — about a minute of tape at 500 baud"
                )
            }
            Media::Disk => {
                let swap = match (self.disk_drive(), self.free_drive()) {
                    (Some(_), None) => {
                        "replaces the disk in the drive, writing back what \
                                        the machine changed. "
                    }
                    _ => "",
                };
                format!("{swap}The ROM only reads a boot sector at power-on, so press F5 after")
            }
            _ => media.describe(),
        }
    }

    /// The floating window: the folder, a filter, and every file with its own buttons.
    pub(crate) fn media_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_media;
        egui::Window::new("Media library")
            .open(&mut open)
            .default_width(560.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Folder");
                    let edited = ui
                        .add(
                            egui::TextEdit::singleline(&mut self.media_dir)
                                .desired_width(300.0)
                                .hint_text("--media-dir, then $TRS80_MEDIA_DIR, then ./media"),
                        )
                        .lost_focus();
                    if ui.small_button("Browse…").clicked() {
                        if let Some(dir) = rfd::FileDialog::new()
                            .set_title("Media library")
                            .pick_folder()
                        {
                            self.media_dir = dir.display().to_string();
                            self.media_rescan();
                        }
                    }
                    if ui.small_button("Rescan").clicked() || edited {
                        self.media_rescan();
                    }
                });

                ui.horizontal(|ui| {
                    ui.label("Filter");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.media_filter)
                            .desired_width(200.0)
                            .hint_text("part of a name"),
                    );
                    if !self.media_filter.is_empty() && ui.small_button("Clear").clicked() {
                        self.media_filter.clear();
                    }
                });

                // Copied out of the scan so the rows can borrow `self` mutably to act.
                let filter = self.media_filter.trim().to_lowercase();
                let searched: Vec<String> = self
                    .library()
                    .dirs()
                    .iter()
                    .map(|d| d.display().to_string())
                    .collect();
                let scan = self.media_items();
                let total = scan.total;
                let truncated = scan.truncated();
                let rows: Vec<(String, Media, u64)> = scan
                    .items
                    .iter()
                    .filter(|i| filter.is_empty() || i.label.to_lowercase().contains(&filter))
                    .map(|i| (i.label.clone(), i.media.clone(), i.bytes))
                    .collect();

                ui.separator();
                if rows.is_empty() {
                    ui.label(format!(
                        "Nothing here. Searched {}",
                        if searched.is_empty() {
                            String::from("nowhere")
                        } else {
                            searched.join(", ")
                        }
                    ));
                    ui.small(
                        "Point --media-dir or $TRS80_MEDIA_DIR at a folder of tapes, disks \
                         and programs, or type one above.",
                    );
                } else {
                    ui.small(format!("{} of {total} files", rows.len()));
                }
                if truncated {
                    ui.colored_label(
                        WARN,
                        format!(
                            "Showing the first {} — narrow the folder to see the rest",
                            rows.len()
                        ),
                    );
                }

                // The window sits over the status bar, so anything said down there while
                // this is open is behind it. Repeat it here.
                if let Some(status) = &self.status {
                    let (text, failed) = (status.text.clone(), status.failed);
                    ui.colored_label(
                        if failed {
                            WARN
                        } else {
                            ui.visuals().text_color()
                        },
                        text,
                    );
                }

                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        let mut group = "";
                        for (label, media, bytes) in &rows {
                            if media.tag() != group {
                                group = media.tag();
                                App::group(ui, heading(media));
                            }
                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [300.0, 18.0],
                                    egui::Label::new(label.as_str()).truncate(),
                                );
                                ui.add_sized([70.0, 18.0], egui::Label::new(human(*bytes)));
                                match media.why_not() {
                                    Some(why) => {
                                        ui.add_enabled(false, egui::Button::new("Load").small())
                                            .on_disabled_hover_text(why);
                                    }
                                    None => {
                                        let (text, start) = self.media_action(media);
                                        if ui
                                            .button(text)
                                            .on_hover_text(self.media_hint(media))
                                            .clicked()
                                        {
                                            self.accept_file(
                                                std::path::PathBuf::from(label),
                                                start,
                                            );
                                        }
                                    }
                                }
                            });
                        }
                    });
            });
        self.show_media = open;
    }
}

fn heading(media: &Media) -> &'static str {
    match media {
        Media::Program(_) => "Programs",
        Media::Tape => "Tapes",
        Media::Disk => "Disks",
        Media::Raw => "Raw images",
        Media::Unknown(_) => "Other",
    }
}

fn human(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// The tail of a long label, which is the half that identifies it.
fn short(label: &str) -> String {
    const MAX: usize = 30;
    let n = label.chars().count();
    if n <= MAX {
        return label.to_string();
    }
    let tail: String = label.chars().skip(n - MAX + 1).collect();
    format!("…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_label_keeps_its_tail() {
        assert_eq!(short("short.cas"), "short.cas");
        let long = "a/very/long/directory/name/that/goes/on/game.cas";
        let cut = short(long);
        assert!(cut.starts_with('…'), "{cut}");
        assert!(cut.ends_with("game.cas"), "{cut}");
        assert_eq!(cut.chars().count(), 30);
    }

    /// Each kind gets the heading a person would look under.
    #[test]
    fn every_kind_has_a_heading() {
        assert_eq!(heading(&Media::Program("asm")), "Programs");
        assert_eq!(heading(&Media::Tape), "Tapes");
        assert_eq!(heading(&Media::Disk), "Disks");
        assert_eq!(heading(&Media::Raw), "Raw images");
    }

    #[test]
    fn sizes_read_as_people_write_them() {
        assert_eq!(human(512), "512 B");
        assert_eq!(human(2048), "2 KB");
        assert_eq!(human(3 * 1024 * 1024), "3.0 MB");
    }
}
