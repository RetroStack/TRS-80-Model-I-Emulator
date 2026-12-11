//! The media window's RetroStore tab: the store's Model I titles, each with its picture, and
//! one click to load one.
//!
//! What to fetch, what a title needs and what to call its file all come from
//! `trs80-retrostore`; this draws the rows and carries the requests. Each request runs on a
//! thread of its own through `trs80_host::fetch`, which shells out, so a slow store never holds
//! up a frame: the answer comes back over a channel and is handed to the store on the next one.
//! The window repaints every 16 ms anyway, and a finished request asks for one at once.
//!
//! Nothing is fetched until the tab is first shown.
//!
//! A title the machine cannot run has its button greyed. Hovering it says why, and holds a
//! button that switches the machine to one that can, through the same pending edits and
//! restart the Setup window uses, so a switch is a change a person could have made there.

use crate::settings::model::Edit;
use crate::{App, Request};
use std::collections::HashMap;
use std::sync::{mpsc, Arc, OnceLock};
use trs80_host::fetch::{downloader, Downloader, Progress};
use trs80_host::media::human_size as human;
use trs80_retrostore::{Action, Fetch, Loading, Status, Store, Switch, Title, Verdict};

/// How a request travels: given one, its bytes, or why there are none.
pub(crate) type Transport = Arc<dyn Fn(&Fetch) -> Result<Vec<u8>, String> + Send + Sync>;

type Answer = (u64, Result<Vec<u8>, String>);

/// The tab's state, which outlives the window being closed.
pub(crate) struct StoreTab {
    pub(crate) store: Store,
    transport: Transport,
    /// Whether each answer is waited for in the frame that asked. Only tests do, so that what a
    /// frame shows does not depend on how quickly a thread ran.
    inline: bool,
    sent: mpsc::Sender<Answer>,
    answers: mpsc::Receiver<Answer>,
    /// Each title's picture as a texture, once decoded; `None` for one that would not decode.
    pictures: HashMap<String, Option<egui::TextureHandle>>,
    /// Part of a title's name or author, to narrow hundreds of titles to a few.
    pub(crate) filter: String,
}

impl Default for StoreTab {
    fn default() -> StoreTab {
        StoreTab::new(Arc::new(fetch), false)
    }
}

impl StoreTab {
    pub(crate) fn new(transport: Transport, inline: bool) -> StoreTab {
        let (sent, answers) = mpsc::channel();
        StoreTab {
            store: Store::new(),
            transport,
            inline,
            sent,
            filter: String::new(),
            answers,
            pictures: HashMap::new(),
        }
    }

    /// Hand the store what has come back, and send off what it wants next.
    pub(crate) fn pump(&mut self, ctx: &egui::Context) {
        self.store.open();
        while let Ok((ticket, answer)) = self.answers.try_recv() {
            self.store.done(ticket, answer);
        }
        while let Some(request) = self.store.next_request() {
            if self.inline {
                let answer = (self.transport)(&request);
                self.store.done(request.ticket, answer);
                continue;
            }
            let (sent, transport, ctx) = (self.sent.clone(), self.transport.clone(), ctx.clone());
            std::thread::spawn(move || {
                let answer = transport(&request);
                let _ = sent.send((request.ticket, answer));
                ctx.request_repaint();
            });
        }
    }

    /// A title's picture, decoded the first time it is asked for after it arrives.
    fn picture(&mut self, ctx: &egui::Context, id: &str) -> Option<egui::TextureHandle> {
        if !self.pictures.contains_key(id) {
            let png = self.store.picture(id)?;
            let texture = decode(png).map(|image| {
                ctx.load_texture(
                    format!("retrostore-{id}"),
                    image,
                    egui::TextureOptions::LINEAR,
                )
            });
            self.pictures.insert(id.to_string(), texture);
        }
        self.pictures.get(id)?.clone()
    }
}

/// The real transport: whichever downloader this machine has, found once. Quietly, which is
/// given the time a store request asks for (`a_store_request_is_given_the_time_it_asks_for`).
fn fetch(request: &Fetch) -> Result<Vec<u8>, String> {
    static TOOL: OnceLock<Option<Downloader>> = OnceLock::new();
    let tool = TOOL
        .get_or_init(downloader)
        .ok_or(trs80_host::fetch::none_found())?;
    match &request.body {
        Some(body) => tool.post(&request.url, body, Progress::Quiet),
        None => tool.get(&request.url, Progress::Quiet),
    }
    .map_err(|e| e.to_string())
}

/// A thumbnail, which the store is asked for as a PNG.
fn decode(png: &[u8]) -> Option<egui::ColorImage> {
    let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .ok()?
        .to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(
        size,
        image.as_raw(),
    ))
}

/// Whether a title's name or author contains `filter`, which is lower case; an empty one
/// matches everything.
fn matches(title: &Title, filter: &str) -> bool {
    filter.is_empty()
        || title.name.to_lowercase().contains(filter)
        || title.author.to_lowercase().contains(filter)
}

/// The side of the square a picture is fitted into.
const PICTURE: f32 = 80.0;

/// What a row's buttons asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Press {
    Load(Action),
    Switch(Switch),
}

impl App {
    /// The tab: the catalogue's state, then a row per title.
    pub(crate) fn store_tab(&mut self, ui: &mut egui::Ui) {
        self.store.pump(ui.ctx());
        match self.store.store.status() {
            Status::Closed | Status::Fetching => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Asking retrostore.org for its Model I titles…");
                });
                return;
            }
            Status::Failed(why) => {
                ui.colored_label(crate::theme::warn(ui.visuals()), why);
                if ui.button("Try again").clicked() {
                    self.store.store.retry();
                }
                return;
            }
            Status::Ready => {}
        }

        let all = self.store.store.titles().count();
        ui.horizontal(|ui| {
            ui.small(format!("{all} titles for the Model I, from retrostore.org"));
            if self.store.store.failed() && ui.small_button("Try again").clicked() {
                self.store.store.retry();
            }
        });
        // Hundreds of titles, and nothing to find one by.
        ui.horizontal(|ui| {
            let label = ui.label("Filter");
            ui.add(
                egui::TextEdit::singleline(&mut self.store.filter)
                    .desired_width(200.0)
                    .hint_text("part of a name or an author"),
            )
            .labelled_by(label.id);
            if !self.store.filter.is_empty() && ui.small_button("Clear").clicked() {
                self.store.filter.clear();
            }
        });
        let filter = self.store.filter.trim().to_lowercase();
        let titles: Vec<Title> = self
            .store
            .store
            .titles()
            .filter(|t| matches(t, &filter))
            .cloned()
            .collect();
        self.status_line(ui);
        ui.separator();
        if titles.is_empty() {
            ui.label(format!(
                "No title or author contains \"{}\".",
                self.store.filter.trim()
            ));
            return;
        }

        let cfg = self.session.view().config.clone();
        let waiting = !self.model.changes().is_empty();
        let mut pressed = None;
        // As tall as the window leaves room for: 420 points held about four titles however
        // large the window was made.
        egui::ScrollArea::vertical()
            .max_height(ui.available_height().max(420.0))
            .show(ui, |ui| {
                for title in &titles {
                    let loading = self.store.store.loading(&title.id, &cfg);
                    let size = self.store.store.size(&title.id);
                    let picture = self.store.picture(ui.ctx(), &title.id);
                    let row = row(ui, title, picture.as_ref(), size, &loading, waiting);
                    if let Some(press) = row {
                        pressed = Some((title.id.clone(), press));
                    }
                    ui.separator();
                }
            });
        match pressed {
            Some((id, Press::Load(action))) => self.store_load(&id, action),
            Some((_, Press::Switch(switch))) => self.store_switch(switch),
            None => {}
        }
    }

    /// Change the machine to one a title can load on, as Setup would.
    ///
    /// The change is made as the pending edits a person would make on the Machine tab, then
    /// applied by the same restart. When that restart would lose something (a disk not written
    /// back, a recording), Setup opens with the edits pending and asks, as it always does.
    pub(crate) fn store_switch(&mut self, switch: Switch) {
        // Edits already waiting would be applied along with the switch, unasked.
        if !self.model.changes().is_empty() {
            return self.fail(crate::text::SETUP_WAITING);
        }
        let now = self.session.view().config.clone();
        if let Some(ram) = switch.ram.filter(|r| r.top() > now.ram.top()) {
            self.model.set(Edit::Ram(ram));
        }
        if switch.drive0 {
            self.model.set(Edit::DrivePresent(0, true));
        }
        if switch.lowercase {
            self.model.set(Edit::Lowercase(true));
        }
        if self.restart_plan().needs_confirmation() {
            self.tab = crate::settings::setup::Tab::Machine;
            self.show_setup = true;
            self.confirm_restart = true;
            self.say("the switch is waiting in Settings, which asks before this restart");
        } else {
            self.request = Some(Request::Restart { flush: false });
        }
    }

    /// Save a title's file in the library, then load it the way the library loads any file.
    pub(crate) fn store_load(&mut self, id: &str, action: Action) {
        let Some((name, bytes)) = self.store.store.file(id).map(|(n, b)| (n, b.to_vec())) else {
            return;
        };
        let Some(dir) = self
            .library()
            .destination()
            .map(std::path::Path::to_path_buf)
        else {
            return self.fail("no media folder to save into: choose one on the Folder tab");
        };
        let saved = trs80_host::media::place(&dir, &name, &bytes)
            .and_then(|path| std::fs::canonicalize(&path));
        let path = match saved {
            Ok(path) => path,
            Err(e) => {
                return self.fail(format!(
                    "{name} could not be saved in {}: {e}",
                    dir.display()
                ))
            }
        };
        self.media_rescan();
        match action {
            Action::Run => self.accept_file(path, true),
            // A tape goes in deck 0 with its next step said, and BASIC into memory: what
            // opening either file does.
            Action::Insert | Action::Inject => self.accept_file(path, false),
            Action::Boot => {
                // Named as saved: a copy the machine has written to keeps the title's name,
                // and this one went in beside it.
                // What the insert says is kept, what came out included, and the boot added.
                match self.put_disk(0, path) {
                    Ok(said) => {
                        // The RESET button, which boots whatever is in drive 0.
                        self.session.reset(false);
                        self.say(format!("{said}, booting"));
                    }
                    Err(why) => self.fail(why),
                }
            }
        }
    }
}

/// One title's row. Returns what its buttons asked for. `waiting` says Setup has edits not yet
/// applied, which a switch would apply too.
fn row(
    ui: &mut egui::Ui,
    title: &Title,
    picture: Option<&egui::TextureHandle>,
    size: Option<u32>,
    loading: &Loading,
    waiting: bool,
) -> Option<Press> {
    let mut pressed = None;
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(PICTURE, PICTURE), egui::Sense::hover());
        match picture {
            // Fitted, not stretched: some of the store's pictures are portrait.
            Some(texture) => {
                let size = texture.size_vec2();
                let scale = (PICTURE / size.x).min(PICTURE / size.y);
                let fitted = egui::Rect::from_center_size(rect.center(), size * scale);
                let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                ui.painter()
                    .image(texture.id(), fitted, uv, egui::Color32::WHITE);
            }
            None => {
                ui.painter()
                    .rect_filled(rect, 4.0, ui.visuals().faint_bg_color);
            }
        }
        ui.vertical(|ui| {
            ui.strong(&title.name);
            let mut about = vec![title.author.clone()];
            if let Some(year) = title.year {
                about.push(year.to_string());
            }
            if let Some(size) = size {
                about.push(human(u64::from(size)));
            }
            ui.small(about.join(", "));
            let mut job = egui::text::LayoutJob::simple(
                title.description.clone(),
                egui::TextStyle::Small.resolve(ui.style()),
                ui.visuals().weak_text_color(),
                ui.available_width(),
            );
            job.wrap.max_rows = 2;
            ui.add(egui::Label::new(job))
                .on_hover_text(&title.description);
            pressed = button(ui, loading, waiting);
        });
    });
    pressed
}

/// The button under a title, and what pressing it, or the switch beside it, asks for.
///
/// Why a title cannot load is said in the row, and the switch that would let it is a button
/// there. Both were only in a greyed button's tooltip, so a list of titles that would not load
/// said nothing about why until each was hovered.
fn button(ui: &mut egui::Ui, loading: &Loading, waiting: bool) -> Option<Press> {
    let greyed = |ui: &mut egui::Ui, why: &str| {
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled(false, egui::Button::new("Load"))
                .on_disabled_hover_text(why);
            ui.weak(why);
        });
    };
    match loading {
        Loading::Waiting => {
            ui.add_enabled(false, egui::Button::new("Fetching…"))
                .on_disabled_hover_text("asking the store what this title needs");
        }
        Loading::Failed(why) => greyed(ui, why),
        Loading::Judged(Verdict::Never(why)) => greyed(ui, why),
        Loading::Judged(Verdict::Blocked { why, switch }) => {
            let mut switched = false;
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled(false, egui::Button::new("Load"))
                    .on_disabled_hover_text(why);
                ui.weak(why);
            });
            if waiting {
                ui.weak(crate::text::SETUP_WAITING);
            } else if ui.button(switch.label()).clicked() {
                switched = true;
            }
            if switched {
                return Some(Press::Switch(*switch));
            }
        }
        Loading::Judged(Verdict::Ready(action)) => {
            let hint = match action {
                Action::Run => "Saves it in the media folder, loads it, and starts it",
                Action::Insert => {
                    "Saves it in the media folder and puts it in deck 0, saying how to load it"
                }
                Action::Inject => "Saves it in the media folder and loads it, ready for RUN",
                Action::Boot => {
                    "Saves it in the media folder, puts it in drive 0 and resets the machine to \
                     boot it"
                }
            };
            if ui.button(action.label()).on_hover_text(hint).clicked() {
                return Some(Press::Load(*action));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{self, said, Scratch};

    /// The window carries a store request as a quiet transfer, which is given the time the store
    /// asks for.
    #[test]
    fn a_store_request_is_given_the_time_it_asks_for() {
        assert_eq!(Progress::Quiet.seconds(), trs80_retrostore::TIMEOUT);
    }
    use egui_kittest::kittest::{NodeT, Queryable};
    use std::sync::atomic::{AtomicBool, Ordering};
    use trs80_core::MachineConfig;

    /// A protobuf message written by hand, field by field, as the store's schema numbers them.
    #[derive(Default)]
    struct Msg(Vec<u8>);

    impl Msg {
        fn varint(mut self, field: u64, value: u64) -> Msg {
            self.raw(field << 3);
            self.raw(value);
            self
        }

        fn bytes(mut self, field: u64, value: &[u8]) -> Msg {
            self.raw(field << 3 | 2);
            self.raw(value.len() as u64);
            self.0.extend_from_slice(value);
            self
        }

        fn raw(&mut self, mut value: u64) {
            loop {
                let low = (value & 0x7F) as u8;
                value >>= 7;
                if value == 0 {
                    return self.0.push(low);
                }
                self.0.push(low | 0x80);
            }
        }
    }

    /// A reply that worked, holding `items`.
    fn worked(items: Vec<Msg>) -> Vec<u8> {
        let mut reply = Msg::default().varint(1, 1);
        for item in items {
            reply = reply.bytes(3, &item.0);
        }
        reply.0
    }

    /// `JR $` at 5200, loaded there and started there, so a started program stays put.
    const PROGRAM: [u8; 10] = [0x01, 0x04, 0x00, 0x52, 0x18, 0xFE, 0x02, 0x02, 0x00, 0x52];

    /// A store holding one Model I title: a program, "Game a", or given a disk, "Game d".
    fn store_of(disk: Option<Vec<u8>>) -> Transport {
        let png = trs80_agent::encode::png_rgb(2, 3, &[0x80; 18]).unwrap();
        Arc::new(move |request: &Fetch| {
            let (id, kind, name, file) = match &disk {
                Some(d) => ("d", 1, "disk_0.dsk", d.clone()),
                None => ("a", 3, "command.CMD", PROGRAM.to_vec()),
            };
            let named = || Msg::default().varint(1, kind).bytes(2, name.as_bytes());
            Ok(match request.url.rsplit('/').next().unwrap() {
                "listApps" => worked(vec![Msg::default()
                    .bytes(1, id.as_bytes())
                    .bytes(2, format!("Game {id}").as_bytes())
                    .varint(5, 1981)
                    .bytes(6, b"https://lh3.googleusercontent.com/pic=s800")
                    .bytes(7, b"Someone")
                    .bytes(8, &Msg::default().varint(1, 1).0)]),
                "fetchMediaImageRefs" => worked(vec![named().varint(6, file.len() as u64)]),
                "fetchMediaImages" => worked(vec![named().bytes(3, &file)]),
                _ => png.clone(),
            })
        })
    }

    /// A running machine whose library saves into `media`, and whose store answers in-process.
    fn app(config: MachineConfig, transport: Transport, media: &Scratch) -> App {
        let mut app = testkit::app(config, trs80_host::Speed::Unthrottled);
        app.store = StoreTab::new(transport, true);
        app.media_dir = media.0.display().to_string();
        app
    }

    /// The filter narrows the list by name or author, and says when nothing matches.
    #[test]
    fn the_filter_narrows_the_titles() {
        let dir = Scratch::new("filter");
        let mut app = app(MachineConfig::base_16k(), store_of(None), &dir);
        for (filter, shown) in [("game", true), ("SOME", true), ("zzz", false)] {
            app.store.filter = filter.into();
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(600.0, 500.0))
                .build_ui(|ui| app.store_tab(ui));
            harness.run();
            assert_eq!(
                harness.query_by_label("Game a").is_some(),
                shown,
                "{filter}"
            );
            if !shown {
                harness.get_by_label("No title or author contains \"zzz\".");
            }
        }
        app.session.shutdown();
    }

    #[test]
    fn the_tab_lists_each_title_with_its_picture() {
        let dir = Scratch::new("list");
        let mut app = app(MachineConfig::base_16k(), store_of(None), &dir);
        {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(600.0, 500.0))
                .build_ui(|ui| app.store_tab(ui));
            harness.run();
            harness.get_by_label("Game a");
            harness.get_by_label("Someone, 1981, 10 B");
            harness.get_by_label("Load and start");
        }
        assert!(
            app.store.pictures.get("a").is_some_and(Option::is_some),
            "the picture became a texture"
        );
        app.session.shutdown();
    }

    #[test]
    fn loading_a_title_saves_it_in_the_library_and_starts_it() {
        let dir = Scratch::new("load");
        let mut app = app(MachineConfig::base_16k(), store_of(None), &dir);
        app.store.pump(&egui::Context::default());
        app.store_load("a", Action::Run);
        assert_eq!(std::fs::read(dir.0.join("Game a.cmd")).unwrap(), PROGRAM);
        let looping = (0..400).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            (0x5200..=0x5201).contains(&app.session.view().pc)
        });
        assert!(looping, "the program never ran: {}", said(&app));
        // Loading it again uses the copy already there.
        app.store_load("a", Action::Run);
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 1);
        app.session.shutdown();
    }

    #[test]
    fn booting_a_title_puts_its_disk_in_drive_0() {
        let dir = Scratch::new("boot");
        let blank = trs80_disk::geometry::blank_image(&trs80_disk::Layout::TRSDOS_SD);
        let disk = trs80_disk::Format::Jv1.write(&blank).unwrap();
        let mut app = app(MachineConfig::ei_48k_disk(), store_of(Some(disk)), &dir);
        app.store.pump(&egui::Context::default());
        app.store_load("d", Action::Boot);
        let in_drive = app.session.with(|c| {
            trs80_host::disk_view(c).drives[0]
                .as_ref()
                .map(|d| d.label.clone())
        });
        assert!(
            in_drive
                .as_deref()
                .is_some_and(|l| l.ends_with("Game d.dsk")),
            "{in_drive:?}"
        );
        assert_eq!(said(&app), "drive 0: Game d.dsk, booting");

        // A copy the machine has changed is not booted over: the store's goes in beside it,
        // and the message names the one in the drive.
        app.session
            .with(|c| c.disk.eject(&mut c.machine, 0))
            .unwrap();
        std::fs::write(dir.0.join("Game d.dsk"), b"played").unwrap();
        app.store_load("d", Action::Boot);
        assert_eq!(said(&app), "drive 0: Game d (2).dsk, booting");
        assert_eq!(std::fs::read(dir.0.join("Game d.dsk")).unwrap(), b"played");
        app.session.shutdown();
    }

    /// Booting over a disk says what came out, as putting one in does: the boot's line
    /// replaced the insert's.
    #[test]
    fn booting_over_a_disk_says_what_came_out() {
        let dir = Scratch::new("boot-over");
        let blank = trs80_disk::geometry::blank_image(&trs80_disk::Layout::TRSDOS_SD);
        let disk = trs80_disk::Format::Jv1.write(&blank).unwrap();
        let mut app = app(MachineConfig::ei_48k_disk(), store_of(Some(disk)), &dir);
        app.store.pump(&egui::Context::default());
        assert!(app.insert_disk(0, dir.disk("other.dsk")));
        app.store_load("d", Action::Boot);
        assert_eq!(
            said(&app),
            "drive 0: Game d.dsk replaced other.dsk, booting"
        );
        app.session.shutdown();
    }

    /// A 4K machine, too small for anything loaded at 5200.
    fn base_4k() -> MachineConfig {
        MachineConfig {
            ram: trs80_core::RamSize::K4,
            ..MachineConfig::base_16k()
        }
    }

    /// The tab, with tooltips that open as soon as the pointer is over a button.
    fn tab(app: &mut App) -> egui_kittest::Harness<'_> {
        let harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(600.0, 500.0))
            .build_ui(|ui| app.store_tab(ui));
        harness.ctx.style_mut(|s| s.interaction.tooltip_delay = 0.0);
        harness
    }

    #[test]
    fn a_title_the_machine_cannot_run_says_why_and_offers_the_switch() {
        let dir = Scratch::new("switch");
        let mut app = app(base_4k(), store_of(None), &dir);
        let before = app.session.view().config.clone();
        {
            let mut harness = tab(&mut app);
            harness.run();
            let load = harness.get_by_label("Load");
            assert!(load.accesskit_node().is_disabled(), "Load was not greyed");
            // In the row, without hovering: they were only in the greyed button's tooltip.
            harness.get_by_label("it needs 16K; this machine has 4K");
            harness.get_by_label("Switch to 16K").click();
            harness.run();
        }
        let switch = Switch {
            ram: Some(trs80_core::RamSize::K16),
            ..Switch::default()
        };
        assert_eq!(app.model.config(), &switch.apply(&before));
        assert!(matches!(
            app.request,
            Some(Request::Restart { flush: false })
        ));

        app.take_request();
        // The view the tab judges by is published by the machine thread, a slice later.
        let grown = (0..400).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            app.session.view().config.ram == trs80_core::RamSize::K16
        });
        assert!(grown, "the machine is still 4K: {}", said(&app));
        assert!(
            app.model.changes().is_empty(),
            "the restart left the switch listed as a change in Settings"
        );
        let mut harness = tab(&mut app);
        harness.run();
        harness.get_by_label("Load and start");
        drop(harness);
        app.session.shutdown();
    }

    /// A restart that would throw something away is asked about where every restart is: in
    /// Setup, with the switch waiting there as its edits.
    #[test]
    fn a_switch_that_would_lose_a_recording_waits_in_setup() {
        let dir = Scratch::new("recording");
        let mut app = app(base_4k(), store_of(None), &dir);
        app.session.with(|c| {
            let now = c.machine.cycles();
            c.tape.arm(0, now);
        });
        app.store_switch(Switch {
            ram: Some(trs80_core::RamSize::K16),
            ..Switch::default()
        });
        assert!(app.request.is_none(), "it restarted without asking");
        assert!(app.show_setup && app.confirm_restart);
        assert_eq!(app.tab, crate::settings::setup::Tab::Machine);
        assert_eq!(app.model.config().ram, trs80_core::RamSize::K16);
        assert_eq!(app.session.view().config.ram, trs80_core::RamSize::K4);
        app.session.shutdown();
    }

    /// Edits already waiting in Setup are not the store's to apply, so the switch waits for
    /// them to be applied or reverted.
    #[test]
    fn the_switch_waits_while_setup_has_changes_of_its_own() {
        let dir = Scratch::new("pending");
        let mut app = app(base_4k(), store_of(None), &dir);
        app.model.set(Edit::Rtc(true));
        let waiting = app.model.config().clone();
        {
            let mut harness = tab(&mut app);
            harness.run();
            harness.get_by_label("Load").hover();
            harness.run();
            harness.get_by_label(crate::text::SETUP_WAITING);
            assert!(harness.query_by_label("Switch to 16K").is_none());
        }
        app.store_switch(Switch {
            ram: Some(trs80_core::RamSize::K16),
            ..Switch::default()
        });
        assert!(app.request.is_none());
        assert_eq!(app.model.config(), &waiting, "the switch was added to them");
        assert!(
            said(&app).starts_with("Settings has machine changes waiting"),
            "{}",
            said(&app)
        );
        app.session.shutdown();
    }

    #[test]
    fn the_tab_offers_to_try_again_when_the_store_cannot_be_reached() {
        let online = Arc::new(AtomicBool::new(false));
        let (works, up) = (store_of(None), online.clone());
        let transport: Transport = Arc::new(move |request: &Fetch| {
            if up.load(Ordering::SeqCst) {
                works(request)
            } else {
                Err(String::from("no network"))
            }
        });
        let dir = Scratch::new("offline");
        let mut app = app(MachineConfig::base_16k(), transport, &dir);
        {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(600.0, 500.0))
                .build_ui(|ui| app.store_tab(ui));
            harness.run();
            harness.get_by_label("RetroStore: no network");
            online.store(true, Ordering::SeqCst);
            harness.get_by_label("Try again").click();
            harness.run();
            harness.get_by_label("Game a");
        }
        app.session.shutdown();
    }
}
