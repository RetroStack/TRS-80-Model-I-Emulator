//! The media library: a folder of tapes, disks and programs, and one click to load one.
//!
//! One window, opened by the Media button on the toolbar or by F8: the folder, a filter,
//! and a row per file with a button that does the right thing with it — insert a tape,
//! mount a disk, load and start a program. A second tab lists the RetroStore's titles,
//! which `retrostore.rs` draws.
//!
//! There used to be a dropdown on the status bar as well, where picking a row *was* the
//! load. It went when the actions moved to the toolbar: at 250 points it was the widest
//! thing on a bar with no room to spare, and one button that opens this window says the
//! same thing in 40.
//!
//! # Why the scan is cached
//!
//! `update` asks for a repaint every 16 ms whether anything changed or not, and a crawl
//! is a `read_dir` per directory plus a `canonicalize` per candidate. Doing that per
//! frame would be seconds per frame on a network mount. So the scan happens when the
//! window is first opened, when Rescan is pressed, and when the folder changes — never
//! in a paint.

use crate::App;
use trs80_host::{Media, MediaLibrary, Scan};

/// The window's two tabs: the folder on this machine, and the RetroStore.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum MediaTab {
    #[default]
    Folder,
    RetroStore,
}

impl MediaTab {
    const ALL: [MediaTab; 2] = [MediaTab::Folder, MediaTab::RetroStore];

    fn title(self) -> &'static str {
        match self {
            MediaTab::Folder => "Folder",
            MediaTab::RetroStore => "RetroStore",
        }
    }
}

/// Where the media library looks when its folder field is empty, in order. The General tab's
/// folder field said one thing and this window's another.
pub(crate) const MEDIA_FOLDERS: &str = "--media-dir, then $TRS80_MEDIA_DIR, then ./media";

impl App {
    /// The library's own search path: the folder typed in the window, then whatever the
    /// command line and the environment named.
    pub(crate) fn library(&self) -> MediaLibrary {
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
    }

    /// The scan, crawling once if this is the first time anyone asked.
    pub(crate) fn media_items(&mut self) -> &Scan {
        if self.media_scan.is_none() {
            self.media_rescan();
        }
        self.media_scan.as_ref().expect("just filled in")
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

    fn media_hint(&self, media: &Media, path: &std::path::Path) -> String {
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
                // From the tape itself: CLOAD for BASIC, SYSTEM and its name for machine code.
                let how = trs80_host::media::tape_hint(path);
                format!("{swap}The machine still has to load it: {how} — about a minute of tape at 500 baud")
            }
            Media::Disk => {
                let swap = match (self.disk_drive(), self.free_drive()) {
                    (Some(_), None) => {
                        "replaces the disk in the drive, writing back what \
                                        the machine changed. "
                    }
                    _ => "",
                };
                // F5 boots from drive 0 only; in another drive the disk is the DOS's to read.
                match self.free_drive().or(self.disk_drive()) {
                    Some(0) => format!(
                        "{swap}The ROM only reads a boot sector at power-on, so press F5 after"
                    ),
                    Some(n) => format!(
                        "{swap}Goes in drive {n}, for the DOS in drive 0 to read; F5 would \
                         reboot from drive 0"
                    ),
                    None => swap.to_string(),
                }
            }
            _ => media.describe(),
        }
    }

    /// The floating window: a tab for the folder and a tab for the RetroStore.
    pub(crate) fn media_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_media;
        egui::Window::new("Media library")
            .open(&mut open)
            .default_width(560.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for tab in MediaTab::ALL {
                        if ui
                            .selectable_label(self.media_tab == tab, tab.title())
                            .clicked()
                        {
                            self.media_tab = tab;
                        }
                    }
                });
                ui.separator();
                match self.media_tab {
                    MediaTab::Folder => self.media_folder(ui),
                    MediaTab::RetroStore => self.store_tab(ui),
                }
            });
        self.show_media = open;
    }

    /// The window sits over the status bar, so anything said down there while it is open is
    /// behind it. Repeat it here.
    pub(crate) fn status_line(&self, ui: &mut egui::Ui) {
        if let Some(status) = &self.status {
            // In words as well as colour, as the status bar says it.
            match status.level {
                crate::Severity::Fail => {
                    ui.colored_label(
                        crate::theme::error(ui.visuals()),
                        format!("Error: {}", status.text),
                    );
                }
                crate::Severity::Warn => {
                    ui.colored_label(crate::theme::warn(ui.visuals()), &status.text);
                }
                crate::Severity::Ok => {
                    ui.label(&status.text);
                }
            }
        }
    }

    /// The folder, a filter, and every file with its own button.
    fn media_folder(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let label = ui.label("Folder");
            let edited = ui
                .add(
                    egui::TextEdit::singleline(&mut self.media_dir)
                        .desired_width(300.0)
                        .hint_text(MEDIA_FOLDERS),
                )
                .labelled_by(label.id)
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
            // A file anywhere, not only in the folder: Browse… beside it picks a folder.
            let open = crate::shortcuts::tip(
                crate::shortcuts::Command::Open,
                "open one file from anywhere: a disk, tape or program, or a source",
                crate::shortcuts::MAC,
            );
            if ui.small_button("Open…").on_hover_text(open).clicked() {
                self.open_any();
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
                crate::theme::warn(ui.visuals()),
                format!(
                    "Showing the first {} — narrow the folder to see the rest",
                    rows.len()
                ),
            );
        }

        self.status_line(ui);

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
                        ui.add_sized([300.0, 18.0], egui::Label::new(label.as_str()).truncate());
                        ui.add_sized([70.0, 18.0], egui::Label::new(human(*bytes)));
                        match media.why_not() {
                            Some(why) => {
                                ui.add_enabled(false, egui::Button::new("Load").small())
                                    .on_disabled_hover_text(why);
                            }
                            None => {
                                let (text, start) = self.media_action(media);
                                // On hover only: the hint reads a tape to tell how it loads,
                                // and asks the machine which drive is free.
                                let path = std::path::PathBuf::from(label);
                                if ui
                                    .button(text)
                                    .on_hover_ui(|ui| {
                                        ui.label(self.media_hint(media, &path));
                                    })
                                    .clicked()
                                {
                                    self.accept_file(std::path::PathBuf::from(label), start);
                                }
                            }
                        }
                    });
                }
            });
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

pub(crate) fn human(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
