//! The media library: a folder of tapes, disks and programs, and one click to load one.
//!
//! The sidebar's Media pane, shown by its icon, ⌘1 or F8: what is in the machine, the folder,
//! a filter, and a row per file with a button that does the right thing with it — insert a
//! tape, mount a disk, load and start a program. Its second part lists the RetroStore's
//! titles, which `retrostore.rs` draws. It was a floating window over the screen (UI-38).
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
//! pane is first shown, when Rescan is pressed, and when the folder changes — never
//! in a paint.

use crate::widgets::click;
use crate::window_state::Pane;
use crate::App;
use trs80_host::{CassetteView, DiskView, Media, MediaLibrary, Scan};

/// What the Media pane keeps: the folder it lists first, the filter, the last crawl and the one
/// under way, and which part it shows.
#[derive(Default)]
pub(crate) struct Library {
    /// A folder typed into the Media pane, searched before the rest.
    pub(crate) media_dir: String,
    pub(crate) media_filter: String,
    /// The last crawl. `None` until something asks, and never recomputed in a paint —
    /// `update` repaints every 16 ms and a crawl is a syscall per candidate.
    pub(crate) media_scan: Option<trs80_host::Scan>,
    /// A crawl under way on a thread of its own, answered here.
    pub(crate) media_scanning: Option<std::sync::mpsc::Receiver<trs80_host::Scan>>,
    /// Which of the pane's parts is showing.
    pub(crate) media_tab: MediaTab,
}

/// The pane's two parts: the folder on this machine, and the RetroStore.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum MediaTab {
    #[default]
    Folder,
    RetroStore,
}

impl MediaTab {
    pub(crate) const ALL: [MediaTab; 2] = [MediaTab::Folder, MediaTab::RetroStore];

    fn title(self) -> &'static str {
        match self {
            MediaTab::Folder => "Folder",
            MediaTab::RetroStore => "RetroStore",
        }
    }
}

/// Where the media library looks when its folder field is empty, in order. The General tab's
/// folder field said one thing and the library's another.
pub(crate) const MEDIA_FOLDERS: &str = "--media-dir, then $TRS80_MEDIA_DIR, then ./media";

impl App {
    /// The library's own search path: the folder typed in the pane, then whatever the
    /// command line and the environment named.
    pub(crate) fn library(&self) -> MediaLibrary {
        let dir = self.library_window.media_dir.trim();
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
        self.library_window.media_scanning = Some(answer);
    }

    /// The scan, if one has come: a crawl starts the first time anyone asks, and one that has
    /// finished since is taken here.
    pub(crate) fn media_items(&mut self) -> Option<&Scan> {
        if let Some(answer) = &self.library_window.media_scanning {
            match answer.try_recv() {
                Ok(scan) => {
                    self.library_window.media_scan = Some(scan);
                    self.library_window.media_scanning = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.library_window.media_scanning = None
                }
            }
        } else if self.library_window.media_scan.is_none() {
            self.media_rescan();
        }
        self.library_window.media_scan.as_ref()
    }

    /// The scan, waiting for it: for what cannot draw a frame while it looks, as a test.
    #[cfg(test)]
    pub(crate) fn media_scan_now(&mut self) -> &Scan {
        if self.library_window.media_scanning.is_none() {
            self.media_rescan();
        }
        if let Some(answer) = self.library_window.media_scanning.take() {
            if let Ok(scan) = answer.recv() {
                self.library_window.media_scan = Some(scan);
            }
        }
        self.library_window
            .media_scan
            .get_or_insert_with(Scan::default)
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

    /// The Media pane: a part for the folder and a part for the RetroStore, picked with a
    /// segmented control, and a link at its foot to where the media folder is set. It was the
    /// floating Media library window.
    pub(crate) fn media_pane(&mut self, ui: &mut egui::Ui) {
        let parts = MediaTab::ALL.map(|tab| (tab, tab.title()));
        let part = &mut self.library_window.media_tab;
        crate::form::segmented(ui, part, &parts, crate::Focus::Never);
        ui.add_space(8.0);
        match self.library_window.media_tab {
            MediaTab::Folder => self.media_folder(ui),
            MediaTab::RetroStore => self.store_tab(ui),
        }
        let general = crate::settings::window::Tab::General;
        self.pane_foot(ui, "The media folder, in Settings…", general);
    }

    /// What is in the machine: each drive and deck holding something, with Eject, and Rewind for
    /// a tape. The library put media in and never showed what was there or took it out: Eject
    /// was only on Settings' Storage tab, now the Storage pane.
    fn media_mounted(&mut self, ui: &mut egui::Ui, disk: &DiskView, cas: &CassetteView) {
        let (mut eject_disk, mut eject_tape, mut rewind) = (None, None, None);
        let mut any = false;
        for (n, slot) in disk.drives.iter().enumerate() {
            let Some(slot) = slot else { continue };
            any = true;
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Drive {n}: {}", slot.label));
                if slot.dirty {
                    ui.colored_label(crate::theme::warn(ui.visuals()), "unsaved changes");
                }
                if ui
                    .add(click("Eject").small())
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
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Deck {n}: {label}"));
                if ui.add(click("Eject").small()).clicked() {
                    eject_tape = Some(n);
                }
                if ui.add(click("Rewind").small()).clicked() {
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

    /// The Folder part: what is in the machine, then the library, each a section that folds
    /// to a line saying what it holds.
    fn media_folder(&mut self, ui: &mut egui::Ui) {
        let disk = self.session.with(|c| trs80_host::disk_view(c));
        let cas = self.session.with(|c| trs80_host::cassette_view(c));
        let (held, attention) = mounted_summary(&disk, &cas);
        self.section(
            ui,
            Pane::Media,
            "In the machine",
            &held,
            attention,
            |app, ui| app.media_mounted(ui, &disk, &cas),
        );
        let found = match self
            .library_window
            .media_scan
            .as_ref()
            .map(|s| s.items.len())
        {
            None => String::from("looking…"),
            Some(1) => String::from("1 file"),
            Some(n) => format!("{n} files"),
        };
        self.section(ui, Pane::Media, "Library", &found, false, |app, ui| {
            app.media_library(ui)
        });
    }

    /// The folder, a filter, and every file with its own button.
    fn media_library(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Folder");
            let folder = crate::Pick::Folder {
                title: "Media library",
            };
            let (field, browsed) = crate::widgets::path_field_with(
                ui,
                &mut self.library_window.media_dir,
                MEDIA_FOLDERS,
                300.0,
                folder,
                crate::Focus::Never,
            );
            let edited = field.labelled_by(label.id).lost_focus();
            if browsed {
                self.media_rescan();
            }
            if ui.add(click("Rescan").small()).clicked() || edited {
                self.media_rescan();
            }
            if self.library_window.media_scanning.is_some() {
                ui.spinner();
                ui.weak("looking through the folder…");
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            }
            // A file anywhere, not only in the folder: Browse… beside it picks a folder.
            let open = crate::commands::tip(
                crate::commands::Command::Open,
                "open one file from anywhere: a disk, tape or program, or a source",
            );
            if ui.add(click("Open…").small()).on_hover_text(open).clicked() {
                self.open_any();
            }
        });

        ui.horizontal_wrapped(|ui| {
            ui.label("Filter");
            ui.add(
                egui::TextEdit::singleline(&mut self.library_window.media_filter)
                    .desired_width(200.0)
                    .hint_text("part of a name"),
            );
            let filtered = !self.library_window.media_filter.is_empty();
            if filtered && ui.add(click("Clear").small()).clicked() {
                self.library_window.media_filter.clear();
            }
        });

        // Copied out of the scan so the rows can borrow `self` mutably to act.
        let filter = self.library_window.media_filter.trim().to_lowercase();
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
                self.library_window.media_filter.trim()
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
                        crate::widgets::group(ui, media.heading(true));
                    }
                    // Two lines: the name, left-aligned and cut to the pane's width, then what
                    // to do with it, its size and where it is in the machine.
                    ui.add(egui::Label::new(label.as_str()).truncate());
                    ui.horizontal_wrapped(|ui| {
                        match media.why_not() {
                            Some(why) => {
                                ui.add_enabled(false, click("Load").small())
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
                                    .add_enabled(ready, click(text))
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
                        ui.weak(trs80_host::media::human_size(*bytes));
                        if let Some(place) = places.get(label) {
                            ui.weak(place);
                        }
                    });
                    ui.add_space(4.0);
                }
            });
    }
}

/// What the In the machine section says while folded, and whether it should stay open: each
/// drive and deck holding something, as "Drive 0 — game.dsk, modified", or that nothing is in;
/// open while a disk holds changes not yet written back.
fn mounted_summary(disk: &DiskView, cas: &CassetteView) -> (String, bool) {
    let drives = disk.drives.iter().enumerate().filter_map(|(n, slot)| {
        let slot = slot.as_ref()?;
        let modified = if slot.dirty { ", modified" } else { "" };
        Some(format!("Drive {n} — {}{modified}", slot.label))
    });
    let decks = (cas.decks.iter().enumerate()).filter_map(|(n, deck)| {
        deck.as_ref()
            .map(|(label, _)| format!("Deck {n} — {label}"))
    });
    let held: Vec<String> = drives.chain(decks).collect();
    let attention = disk.drives.iter().flatten().any(|slot| slot.dirty);
    match held.is_empty() {
        true => (String::from("nothing in"), attention),
        false => (held.join(" · "), attention),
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

    /// The Media pane shows what is in a drive, with Eject, and marks the listed file that is
    /// there. It could put a disk in and never showed it or took it out.
    #[test]
    fn the_media_pane_shows_and_ejects_what_is_mounted() {
        use egui_kittest::kittest::Queryable;
        let dir = crate::testkit::Scratch::new("mounted");
        let disk = dir.disk("game.dsk");
        let mut app = crate::testkit::app_with(
            trs80_core::MachineConfig::ei_48k_disk(),
            trs80_host::Speed::Paused,
            vec![dir.0.clone()],
            None,
        );
        app.library_window.media_dir = dir.0.display().to_string();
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
        app.library_window.media_filter = "zzz".into();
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
        assert!(
            app.library_window.media_scanning.is_some(),
            "the crawl is out"
        );
        let found = (0..500).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(2));
            app.media_items()
                .is_some_and(|s| s.find("game.cas").is_some())
        });
        assert!(found, "the answer was never taken");
        assert!(app.library_window.media_scanning.is_none());
        app.session.shutdown();
    }
}
