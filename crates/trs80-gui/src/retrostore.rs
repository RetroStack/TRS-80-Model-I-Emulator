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

use crate::library::human;
use crate::{App, WARN};
use std::collections::HashMap;
use std::sync::{mpsc, Arc, OnceLock};
use trs80_host::fetch::{downloader, Downloader, Progress};
use trs80_retrostore::{Action, Fetch, Loading, Status, Store, Title, Verdict};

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

/// The real transport: whichever downloader this machine has, found once.
fn fetch(request: &Fetch) -> Result<Vec<u8>, String> {
    static TOOL: OnceLock<Option<Downloader>> = OnceLock::new();
    let tool = TOOL
        .get_or_init(downloader)
        .ok_or("there is no curl, wget or PowerShell here to fetch with")?;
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

/// The side of the square a picture is fitted into.
const PICTURE: f32 = 80.0;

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
                ui.colored_label(WARN, why);
                if ui.button("Try again").clicked() {
                    self.store.store.retry();
                }
                return;
            }
            Status::Ready => {}
        }

        let titles: Vec<Title> = self.store.store.titles().cloned().collect();
        ui.horizontal(|ui| {
            ui.small(format!(
                "{} titles for the Model I, from retrostore.org",
                titles.len()
            ));
            if self.store.store.failed() && ui.small_button("Try again").clicked() {
                self.store.store.retry();
            }
        });
        self.status_line(ui);
        ui.separator();

        let cfg = self.session.view().config.clone();
        let mut pressed = None;
        egui::ScrollArea::vertical()
            .max_height(420.0)
            .show(ui, |ui| {
                for title in &titles {
                    let loading = self.store.store.loading(&title.id, &cfg);
                    let size = self.store.store.size(&title.id);
                    let picture = self.store.picture(ui.ctx(), &title.id);
                    if let Some(action) = row(ui, title, picture.as_ref(), size, &loading) {
                        pressed = Some((title.id.clone(), action));
                    }
                    ui.separator();
                }
            });
        if let Some((id, action)) = pressed {
            self.store_load(&id, action);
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
            Action::Boot => {
                if self.insert_disk(0, path) {
                    // The RESET button, which boots whatever is in drive 0.
                    self.session.reset(false);
                    self.say(format!("drive 0: {name}, booting"));
                }
            }
        }
    }
}

/// One title's row. Returns what to do when its button was pressed.
fn row(
    ui: &mut egui::Ui,
    title: &Title,
    picture: Option<&egui::TextureHandle>,
    size: Option<u32>,
    loading: &Loading,
) -> Option<Action> {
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
            pressed = button(ui, loading);
        });
    });
    pressed
}

/// The button under a title, and what pressing it asks for.
fn button(ui: &mut egui::Ui, loading: &Loading) -> Option<Action> {
    let greyed = |ui: &mut egui::Ui, why: &str| {
        ui.add_enabled(false, egui::Button::new("Load"))
            .on_disabled_hover_text(why);
    };
    match loading {
        Loading::Waiting => {
            ui.add_enabled(false, egui::Button::new("…"));
        }
        Loading::Failed(why) => greyed(ui, why),
        Loading::Judged(Verdict::Never(why)) => greyed(ui, why),
        Loading::Judged(Verdict::Blocked { why, .. }) => greyed(ui, why),
        Loading::Judged(Verdict::Ready(action)) => {
            let (text, hint) = match action {
                Action::Run => (
                    "Load and start",
                    "Saves it in the media folder, loads it, and starts it",
                ),
                Action::Boot => (
                    "Insert and boot",
                    "Saves it in the media folder, puts it in drive 0 and resets the machine to \
                     boot it",
                ),
            };
            if ui.button(text).on_hover_text(hint).clicked() {
                return Some(*action);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use trs80_core::{MachineConfig, Roms};
    use trs80_host::Session;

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

    /// A scratch media folder that cleans itself up.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let mut p = std::env::temp_dir();
            p.push(format!("trs80-store-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            Scratch(p)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A running machine whose library saves into `media`, and whose store answers in-process.
    fn app(config: MachineConfig, transport: Transport, media: &Scratch) -> App {
        let roms = Roms::embedded();
        let session = Session::spawn(config, roms.clone(), trs80_host::Speed::Unthrottled)
            .expect("a machine thread");
        let mut app = App::new(
            session,
            &roms,
            trs80_host::MediaLibrary::from_dirs(Vec::new()),
            trs80_host::Settings::default(),
            None,
        );
        app.store = StoreTab::new(transport, true);
        app.media_dir = media.0.display().to_string();
        app
    }

    fn said(app: &App) -> String {
        app.status
            .as_ref()
            .map(|s| s.text.clone())
            .unwrap_or_default()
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
            harness.get_by_label("the store could not be reached: no network");
            online.store(true, Ordering::SeqCst);
            harness.get_by_label("Try again").click();
            harness.run();
            harness.get_by_label("Game a");
        }
        app.session.shutdown();
    }
}
