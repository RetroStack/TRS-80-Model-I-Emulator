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

    /// Crawl on a thread of its own, keeping what was found before until the answer comes. It
    /// crawled in the paint, a syscall per candidate, so a large folder froze the window with
    /// nothing to say it was busy.
    pub(crate) fn media_rescan(&mut self) {
        let library = self.library();
        let (sent, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sent.send(library.scan());
        });
        self.media_scanning = Some(answer);
    }

    /// The scan, if one has come: a crawl starts the first time anyone asks, and one that has
    /// finished since is taken here.
    pub(crate) fn media_items(&mut self) -> Option<&Scan> {
        if let Some(answer) = &self.media_scanning {
            match answer.try_recv() {
                Ok(scan) => {
                    self.media_scan = Some(scan);
                    self.media_scanning = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.media_scanning = None,
            }
        } else if self.media_scan.is_none() {
            self.media_rescan();
        }
        self.media_scan.as_ref()
    }

    /// The scan, waiting for it: for what cannot draw a frame while it looks, as a test.
    #[cfg(test)]
    pub(crate) fn media_scan_now(&mut self) -> &Scan {
        if self.media_scanning.is_none() {
            self.media_rescan();
        }
        if let Some(answer) = self.media_scanning.take() {
            if let Ok(scan) = answer.recv() {
                self.media_scan = Some(scan);
            }
        }
        self.media_scan.get_or_insert_with(Scan::default)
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
                "NEW is typed first, then the program is tokenised straight into memory, so the \
                 machine must be running, at READY. Type RUN to start it"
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
    /// What is in the machine: each drive and deck holding something, with Eject, and Rewind for
    /// a tape. The window put media in and never showed what was there or took it out: Eject
    /// was only on Setup's Storage tab.
    fn media_mounted(&mut self, ui: &mut egui::Ui) {
        let disk = self.session.with(|c| trs80_host::disk_view(c));
        let cas = self.session.with(|c| trs80_host::cassette_view(c));
        App::group(ui, "In the machine");
        let (mut eject_disk, mut eject_tape, mut rewind) = (None, None, None);
        let mut any = false;
        for (n, slot) in disk.drives.iter().enumerate() {
            let Some(slot) = slot else { continue };
            any = true;
            ui.horizontal(|ui| {
                ui.label(format!("Drive {n}: {}", slot.label));
                if slot.dirty {
                    ui.colored_label(crate::theme::warn(ui.visuals()), "unsaved changes");
                }
                if ui
                    .small_button("Eject")
                    .on_hover_text("writes changes back to the file it came from")
                    .clicked()
                {
                    eject_disk = Some(n);
                }
            });
        }
        for (n, deck) in cas.decks.iter().enumerate() {
            let Some((label, _)) = deck else { continue };
            any = true;
            ui.horizontal(|ui| {
                ui.label(format!("Deck {n}: {label}"));
                if ui.small_button("Eject").clicked() {
                    eject_tape = Some(n);
                }
                if ui.small_button("Rewind").clicked() {
                    rewind = Some(n);
                }
            });
        }
        if !any {
            ui.weak("Nothing is in a drive or a deck.");
        }
        if let Some(n) = eject_disk {
            self.eject_disk(n);
        }
        if let Some(n) = eject_tape {
            self.eject_tape(n);
        }
        if let Some(n) = rewind {
            self.rewind_tape(n);
        }
    }

    /// Where each listed file is in the machine, by its library label: "in drive 0".
    fn media_places(&self, labels: &[&str]) -> std::collections::HashMap<String, String> {
        // Compared as the file system has them: a library folder may be reached through a link
        // that the path a drive holds does not go through.
        let canon =
            |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let (disks, tapes) = self.mounted_paths();
        let mounted: Vec<(std::path::PathBuf, String)> = disks
            .iter()
            .enumerate()
            .filter_map(|(n, p)| p.as_deref().map(|p| (canon(p), format!("in drive {n}"))))
            .chain(
                tapes
                    .iter()
                    .enumerate()
                    .filter_map(|(n, p)| p.as_deref().map(|p| (canon(p), format!("in deck {n}")))),
            )
            .collect();
        let mut places = std::collections::HashMap::new();
        if mounted.is_empty() {
            return places;
        }
        for label in labels {
            let Some(path) = self.media_path(std::path::Path::new(label)) else {
                continue;
            };
            let path = canon(&path);
            let here: Vec<&str> = mounted
                .iter()
                .filter(|(p, _)| *p == path)
                .map(|(_, w)| w.as_str())
                .collect();
            if !here.is_empty() {
                places.insert((*label).to_string(), here.join(", "));
            }
        }
        places
    }

    fn media_folder(&mut self, ui: &mut egui::Ui) {
        self.media_mounted(ui);
        ui.separator();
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
            if self.media_scanning.is_some() {
                ui.spinner();
                ui.weak("looking through the folder…");
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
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
        let Some(scan) = self.media_items() else {
            // The first crawl is still out; the spinner beside Rescan says so.
            return;
        };
        let (total, kept) = (scan.total, scan.items.len());
        let truncated = scan.truncated();
        let rows: Vec<(String, Media, u64)> = scan
            .items
            .iter()
            .filter(|i| filter.is_empty() || i.label.to_lowercase().contains(&filter))
            .map(|i| (i.label.clone(), i.media.clone(), i.bytes))
            .collect();

        ui.separator();
        // Two different empties. A filter that matched nothing used to be reported as an empty
        // folder, with command-line flags to fix it.
        // Clear is beside the filter, above.
        if rows.is_empty() && kept > 0 {
            ui.label(format!(
                "No file names contain \"{}\".",
                self.media_filter.trim()
            ));
        } else if rows.is_empty() {
            ui.label(if searched.is_empty() {
                String::from("No folder to look in. Choose one with Browse….")
            } else {
                format!(
                    "No tapes, disks or programs in {}. Choose another folder with Browse….",
                    searched.join(", ")
                )
            });
        } else {
            ui.small(format!("{} of {total} files", rows.len()));
        }
        // The crawl's own cap, not how many the filter left.
        if truncated {
            ui.colored_label(
                crate::theme::warn(ui.visuals()),
                format!("Showing the first {kept} of {total} — narrow the folder to see the rest"),
            );
        }

        self.status_line(ui);
        let paused = self.session.view().paused;
        let labels: Vec<&str> = rows.iter().map(|(l, _, _)| l.as_str()).collect();
        let places = self.media_places(&labels);

        ui.separator();
        // As tall as the window leaves room for, and never shorter than it was: a fixed 320
        // points meant a larger window added empty space instead of rows.
        egui::ScrollArea::vertical()
            .max_height(ui.available_height().max(320.0))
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
                        if let Some(place) = places.get(label) {
                            ui.weak(place);
                        }
                        match media.why_not() {
                            Some(why) => {
                                ui.add_enabled(false, egui::Button::new("Load").small())
                                    .on_disabled_hover_text(why);
                            }
                            None => {
                                let (text, start) = self.media_action(media);
                                // A paused machine cannot be started: greyed with the reason,
                                // rather than offered and then refused.
                                let ready = !(start && paused);
                                // On hover only: the hint reads a tape to tell how it loads,
                                // and asks the machine which drive is free.
                                let path = std::path::PathBuf::from(label);
                                if ui
                                    .add_enabled(ready, egui::Button::new(text))
                                    .on_hover_ui(|ui| {
                                        ui.label(self.media_hint(media, &path));
                                    })
                                    .on_disabled_hover_text(
                                        "the machine is paused, so it cannot be started: resume it first",
                                    )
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
    /// A taller window shows more of the library. The list scrolled inside 320 points however
    /// large the window was made, so enlarging it added empty space instead of rows.
    #[test]
    fn a_taller_window_shows_more_of_the_library() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::NodeT as _;
        let dir = crate::testkit::Scratch::new("tall-library");
        for n in 0..60 {
            std::fs::write(dir.0.join(format!("game{n:02}.cas")), [0u8; 64]).unwrap();
        }
        let mut app = crate::testkit::app_with(
            trs80_core::MachineConfig::base_16k(),
            trs80_host::Speed::Paused,
            vec![dir.0.clone()],
            None,
        );
        app.media_scan_now();
        let mut shown = |height: f32| {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(700.0, height))
                .build_ui(|ui| app.media_folder(ui));
            harness.run();
            let nodes: Vec<(Role, Option<String>, egui::Rect)> = harness
                .root()
                .children_recursive()
                .map(|n| {
                    let a = n.accesskit_node();
                    (a.role(), a.label().map(|l| l.to_string()), n.rect())
                })
                .collect();
            // One "Insert in deck 0" a row: the names are the labels' values, not names.
            let rows: Vec<egui::Rect> = nodes
                .iter()
                .filter(|(_, l, _)| l.as_deref() == Some("Insert in deck 0"))
                .map(|(_, _, r)| *r)
                .collect();
            // egui lays out the rows the list clips, too, so only the rows inside the list's
            // own area count: the smallest region holding the first row.
            let list = nodes
                .iter()
                .filter(|(role, _, r)| *role == Role::Unknown && r.contains_rect(rows[0]))
                .map(|(_, _, r)| *r)
                .min_by(|a, b| a.height().total_cmp(&b.height()))
                .expect("the list");
            rows.iter().filter(|r| r.max.y <= list.max.y).count()
        };
        let (short, tall) = (shown(600.0), shown(1000.0));
        assert!(tall > short, "{short} rows at 600 points, {tall} at 1000");
        app.session.shutdown();
    }

    /// The library's hint for a `.bas` says what the load does, as the refusal on a paused
    /// machine does: `NEW` is typed first, then the program goes into memory. The hint said only
    /// "tokenised straight into memory", and the refusal's reason read as another mechanism.
    #[test]
    fn loading_basic_is_explained_one_way() {
        let app = crate::testkit::app(
            trs80_core::MachineConfig::base_16k(),
            trs80_host::Speed::Paused,
        );
        let hint = app.media_hint(
            &trs80_host::Media::Program("bas"),
            std::path::Path::new("x.bas"),
        );
        assert!(hint.contains("NEW is typed first"), "{hint}");
        assert!(hint.contains("running"), "{hint}");
        app.session.shutdown();
    }

    /// A paused machine greys "Load and start", saying why, rather than offering it and then
    /// refusing it.
    #[test]
    fn a_paused_machine_greys_load_and_start() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let dir = crate::testkit::Scratch::new("paused-start");
        // `JR $` at 5200, loaded and started there.
        let cmd = [0x01, 0x04, 0x00, 0x52, 0x18, 0xFE, 0x02, 0x02, 0x00, 0x52];
        std::fs::write(dir.0.join("prog.cmd"), cmd).unwrap();
        let mut app = crate::testkit::app_with(
            trs80_core::MachineConfig::base_16k(),
            trs80_host::Speed::Paused,
            vec![dir.0.clone()],
            None,
        );
        app.media_scan_now();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(700.0, 600.0))
            .build_ui(|ui| app.media_folder(ui));
        harness.run();
        let start = harness.get_by_label("Load and start");
        assert!(start.accesskit_node().is_disabled(), "offered while paused");
        drop(harness);
        app.session.shutdown();
    }

    /// The media window shows what is in a drive, with Eject, and marks the listed file that is
    /// there. It could put a disk in and never showed it or took it out.
    #[test]
    fn the_media_window_shows_and_ejects_what_is_mounted() {
        use egui_kittest::kittest::Queryable;
        let dir = crate::testkit::Scratch::new("mounted");
        let disk = dir.disk("game.dsk");
        let mut app = crate::testkit::app_with(
            trs80_core::MachineConfig::ei_48k_disk(),
            trs80_host::Speed::Paused,
            vec![dir.0.clone()],
            None,
        );
        app.media_dir = dir.0.display().to_string();
        assert!(app.insert_disk(0, disk));
        app.media_scan_now();
        {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(700.0, 600.0))
                .build_ui(|ui| app.media_folder(ui));
            harness.run();
            harness.get_by_label("Drive 0: game.dsk");
            harness.get_by_label("in drive 0");
            harness.get_by_label("Eject").click();
            harness.run();
        }
        let left = app.session.with(|c| c.disk.drives[0].path.clone());
        assert!(left.is_none(), "Eject left {left:?} in drive 0");
        app.session.shutdown();
    }

    /// A filter that matches nothing says so, with Clear, and does not call the folder empty.
    /// It said "Nothing here. Searched …" and pointed at command-line flags.
    #[test]
    fn a_filter_that_matches_nothing_is_not_an_empty_folder() {
        use egui_kittest::kittest::Queryable;
        let dir = crate::testkit::Scratch::new("filter-empty");
        dir.tape("game.cas");
        let mut app = crate::testkit::app_with(
            trs80_core::MachineConfig::base_16k(),
            trs80_host::Speed::Paused,
            vec![dir.0.clone()],
            None,
        );
        app.media_scan_now();
        app.media_filter = "zzz".into();
        let said = {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(700.0, 600.0))
                .build_ui(|ui| app.media_folder(ui));
            harness.run();
            harness.get_by_label("No file names contain \"zzz\".");
            harness.get_by_label("Clear");
            crate::testkit::text(&harness, crate::testkit::any)
        };
        assert!(!said.contains("Searched"), "{said}");
        assert!(!said.contains("--media-dir"), "{said}");
        app.session.shutdown();
    }

    /// A rescan runs on a thread of its own, and its answer is taken when it comes.
    #[test]
    fn a_rescan_does_not_crawl_in_the_paint() {
        let dir = crate::testkit::Scratch::new("rescan");
        dir.tape("game.cas");
        let mut app = crate::testkit::app_with(
            trs80_core::MachineConfig::base_16k(),
            trs80_host::Speed::Paused,
            vec![dir.0.clone()],
            None,
        );
        app.media_rescan();
        assert!(app.media_scanning.is_some(), "the crawl is out");
        let found = (0..500).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(2));
            app.media_items()
                .is_some_and(|s| s.find("game.cas").is_some())
        });
        assert!(found, "the answer was never taken");
        assert!(app.media_scanning.is_none());
        app.session.shutdown();
    }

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
