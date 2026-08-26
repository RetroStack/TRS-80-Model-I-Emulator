//! The desktop front-end: a monitor, a control panel and a debugger.
//!
//! This crate holds no emulation. It reads the lock-free [`MachineView`] the machine
//! thread publishes each slice and posts input back through a [`Session`] handle — the
//! same handle an agent holds, which is what lets a person type into the window while
//! an agent is working.

pub mod keymap;

use eframe::egui;
use egui::{Color32, ColorImage, TextureHandle, TextureOptions};
use keymap::KeyMode;
use trs80_agent::symbols;
use trs80_core::video::{CELL_H, SCREEN_H, SCREEN_W};
use trs80_core::{
    CellRect, CharGen, CharSet, Doubler, InputKind, InputSource, Key, Machine, MachineConfig,
    RamSize, RomSet, Roms, TypingTiming,
};

/// The eight-option replacement ROM, so the picker needs no files.
use trs80_host::{MachineView, Session, Speed};

/// The horizontal squeeze of a real Model I dot.
///
/// Derived from the video timing rather than guessed: the machine draws 384 active
/// dots inside a 112-character line and 192 active scanlines inside a 264-line frame,
/// so the lit area covers about 57% of the width and 73% of the height of a 4:3 tube.
/// That works out at roughly 2.28 by 2.19 units — very nearly square — which makes
/// each dot about half as wide as it is tall. Rendering the framebuffer with square
/// pixels would stretch everything horizontally against a photograph of the real
/// machine.
const PIXEL_ASPECT: f32 = 0.52;

/// The visible phosphor colour. A P4 white-ish tube, warmed very slightly.
const PHOSPHOR: Color32 = Color32::from_rgb(0xE8, 0xEC, 0xE4);

pub struct App {
    session: Session,
    chargen: CharGen,
    /// The images this window was started with, so "restart machine" rebuilds the
    /// machine it was actually asked for rather than the built-in set.
    roms: Roms,
    texture: Option<TextureHandle>,
    /// Screen version and generator the texture was built from, so it is only rebuilt
    /// on a change. The generator has to be part of it: switching fonts repaints every
    /// cell without touching video RAM, so the version alone would miss it.
    drawn: (u64, bool),
    key_mode: KeyMode,
    /// Pending configuration edits, applied on "restart machine".
    pending: MachineConfig,
    /// A built-in ROM chosen at the window, applied on "restart machine". `None` means
    /// keep whatever this window was started with, which may have come from files.
    pending_rom: Option<RomSet>,
    pending_charset: Option<CharSet>,
    show_debugger: bool,
    show_settings: bool,
    scanlines: bool,
    green: bool,
    status: Option<Status>,
    disasm_at: u16,
    mem_at: u16,
    /// Where a recording is written, edited in the cassette panel. The window has no
    /// file dialog, so it takes a path the way the debugger takes an address.
    record_to: String,
}

/// The last thing the window did, and whether it worked.
///
/// It names an action the user has just taken, so it is transient: left up beside live
/// readouts like the measured clock it reads as current, and a failure styled like a
/// success reads as one. A failed eject leaves the disk *in* the drive, so "drive 0
/// ejected" and the error it might have been are not interchangeable.
struct Status {
    text: String,
    failed: bool,
    at: std::time::Instant,
}

/// How long a message stays up. Long enough to read, short enough not to become part of
/// the furniture.
const STATUS_LIFETIME: std::time::Duration = std::time::Duration::from_secs(8);

/// The colour the window already uses for anything the user should look twice at.
const WARN: Color32 = Color32::from_rgb(220, 120, 60);

impl App {
    pub fn new(session: Session, roms: &Roms) -> Self {
        let pending = session.view().config.clone();
        App {
            chargen: CharGen::new(roms).expect("character ROM is 1024 bytes"),
            roms: roms.clone(),
            session,
            texture: None,
            drawn: (u64::MAX, false),
            key_mode: KeyMode::default(),
            pending,
            pending_rom: None,
            pending_charset: None,
            show_debugger: false,
            show_settings: true,
            scanlines: true,
            green: false,
            status: None,
            record_to: "recording.cas".into(),
            disasm_at: 0,
            mem_at: 0x3C00,
        }
    }

    /// Rebuild the screen texture from the published video RAM.
    fn refresh_texture(&mut self, ctx: &egui::Context, view: &MachineView) {
        if self.texture.is_some() && self.drawn == (view.vram_version, view.alt_charset) {
            return;
        }
        self.drawn = (view.vram_version, view.alt_charset);

        let fg = if self.green {
            Color32::from_rgb(0x66, 0xFF, 0x88)
        } else {
            PHOSPHOR
        };
        let mut pixels = vec![Color32::BLACK; SCREEN_W * SCREEN_H];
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
        for y in 0..SCREEN_H {
            // A faint scanline gap, which is most of what makes a photograph of the
            // real display look the way it does.
            let dim = self.scanlines && y % CELL_H >= CELL_H - 1;
            for x in 0..SCREEN_W {
                if bmp.get(x, y) {
                    pixels[y * SCREEN_W + x] = if dim {
                        Color32::from_rgba_premultiplied(fg.r() / 3, fg.g() / 3, fg.b() / 3, 255)
                    } else {
                        fg
                    };
                }
            }
        }
        let image = ColorImage {
            size: [SCREEN_W, SCREEN_H],
            pixels,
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

    /// Translate this frame's input events into matrix transitions.
    ///
    /// Key state is posted as it happens rather than synthesised with the typing
    /// timings: a person really is holding the key down, and the ROM's debounce sees
    /// exactly that.
    fn handle_input(&mut self, ctx: &egui::Context) {
        // egui hands every widget the same event queue, and a `TextEdit` reads a
        // filtered *copy* of it — so a focused text field does not stop the machine
        // from also receiving what is typed into it. Without this, entering an address
        // in the debugger types that address at the BASIC prompt as well, and Backspace
        // is mapped to `Key::Left`, which is the ROM's destructive backspace.
        //
        // The function keys are not affected: `hotkeys` reads them before this runs, so
        // F10 still closes the panel a field is being typed into.
        if ctx.wants_keyboard_input() {
            return;
        }
        let mut posts: Vec<(Key, bool)> = Vec::new();

        ctx.input(|i| {
            for event in &i.events {
                match event {
                    egui::Event::Key {
                        key,
                        pressed,
                        modifiers,
                        ..
                    } => {
                        // Function keys drive the emulator, not the machine.
                        if matches!(
                            key,
                            egui::Key::F1
                                | egui::Key::F2
                                | egui::Key::F3
                                | egui::Key::F4
                                | egui::Key::F5
                                | egui::Key::F9
                                | egui::Key::F10
                        ) {
                            continue;
                        }
                        if let Some(k) = keymap::special(*key) {
                            posts.push((k, *pressed));
                            continue;
                        }
                        if self.key_mode == KeyMode::Positional {
                            if let Some(k) = keymap::positional(*key) {
                                posts.push((Key::Shift, modifiers.shift));
                                posts.push((k, *pressed));
                            }
                        }
                    }
                    // In symbolic mode the text event is the source of truth, because
                    // it already accounts for the host's own layout and modifiers.
                    egui::Event::Text(t) if self.key_mode == KeyMode::Symbolic => {
                        for ch in t.chars() {
                            if let Some((k, shift)) =
                                trs80_core::keyboard::ascii_to_key(ch, self.pending.lowercase_mod)
                            {
                                posts.push((Key::Shift, shift));
                                posts.push((k, true));
                                posts.push((k, false));
                                if shift {
                                    posts.push((Key::Shift, false));
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        });

        if posts.is_empty() {
            return;
        }
        // A tapped character arrives as press-and-release in the same frame, which is
        // shorter than the ROM's debounce window. Schedule those through the machine's
        // input queue at proper timings instead of applying them instantly.
        self.session.post(move |ctx| {
            let now = ctx.machine.cycles();
            let mut t = now;
            let mut i = 0;
            while i < posts.len() {
                let (key, down) = posts[i];
                // A press immediately followed by its own release is a tap.
                let tap = down && posts.get(i + 1).is_some_and(|&(k2, d2)| k2 == key && !d2);
                if tap {
                    let timing = TypingTiming::FAST;
                    ctx.machine.schedule_input(trs80_core::ScheduledInput {
                        at: t,
                        source: InputSource::Human,
                        kind: InputKind::Key { key, down: true },
                    });
                    ctx.machine.schedule_input(trs80_core::ScheduledInput {
                        at: t + timing.hold,
                        source: InputSource::Human,
                        kind: InputKind::Key { key, down: false },
                    });
                    t += timing.per_char();
                    i += 2;
                } else {
                    ctx.machine.schedule_input(trs80_core::ScheduledInput {
                        at: t,
                        source: InputSource::Human,
                        kind: InputKind::Key { key, down },
                    });
                    i += 1;
                }
            }
        });
    }

    fn hotkeys(&mut self, ctx: &egui::Context) {
        let pressed = |k: egui::Key| ctx.input(|i| i.key_pressed(k));
        if pressed(egui::Key::F1) {
            self.session.set_speed(Speed::Ratio(0.25));
            self.say("quarter speed");
        }
        if pressed(egui::Key::F2) {
            self.session.set_speed(Speed::AUTHENTIC);
            self.say("authentic 1.774 MHz");
        }
        if pressed(egui::Key::F3) {
            self.session.set_speed(Speed::Ratio(4.0));
            self.say("four times speed");
        }
        if pressed(egui::Key::F4) {
            self.session.set_speed(Speed::Unthrottled);
            self.say("unthrottled");
        }
        if pressed(egui::Key::F5) {
            self.session.reset(false);
            self.say("RESET button (warm start)");
        }
        if pressed(egui::Key::F9) {
            self.show_debugger = !self.show_debugger;
        }
        if pressed(egui::Key::F10) {
            self.show_settings = !self.show_settings;
        }
    }

    fn screen_panel(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        let avail = ui.available_size();
        // Integer scaling keeps dots crisp; the aspect factor squeezes them
        // horizontally the way the real raster does.
        let scale = (avail.x / (SCREEN_W as f32 * PIXEL_ASPECT))
            .min(avail.y / SCREEN_H as f32)
            .max(0.5);
        let size = egui::vec2(
            SCREEN_W as f32 * PIXEL_ASPECT * scale,
            SCREEN_H as f32 * scale,
        );
        ui.centered_and_justified(|ui| {
            if let Some(tex) = &self.texture {
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::click());
                ui.painter().rect_filled(rect, 2.0, Color32::BLACK);
                ui.painter().image(
                    tex.id(),
                    rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
        });
        let _ = view;
    }

    /// Decks, the record arm, and the speaker.
    ///
    /// Sound is off until asked for, because the machine's only audio is games
    /// toggling the cassette port and that is not always something you want to hear.
    /// The capture behind it runs regardless, so an agent sharing this machine can
    /// still ask what was played.
    fn cassette_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Cassette");
        let cas = self.session.view().cassette.clone();

        for deck in 0..2usize {
            ui.horizontal(|ui| {
                match &cas.decks[deck] {
                    Some((name, pos)) => {
                        let short: String = name.chars().take(16).collect();
                        ui.label(format!("{deck}. {short}  {pos:.1}s"));
                    }
                    None => {
                        ui.label(format!("{deck}. (empty)"));
                    }
                }
                if cas.decks[deck].is_some() {
                    if ui.small_button("Eject").clicked() {
                        self.session.with(move |ctx| {
                            let m = &mut ctx.machine;
                            ctx.tape.eject(m, deck);
                        });
                    }
                    if ui.small_button("Rewind").clicked() {
                        self.session.with(move |ctx| ctx.machine.rewind_tape(deck));
                    }
                }
            });
        }

        ui.horizontal(|ui| {
            ui.label(if cas.motor { "motor ON" } else { "motor off" });
            let armed = cas.recording.is_some();
            if ui
                .small_button(if armed { "Recording" } else { "Record" })
                .clicked()
            {
                self.session.with(move |ctx| {
                    if armed {
                        ctx.tape.disarm();
                    } else {
                        let now = ctx.machine.cycles();
                        ctx.tape.arm(0, now);
                    }
                });
            }
        });
        if cas.dropped > 0 {
            ui.colored_label(
                WARN,
                format!("{} transitions lost — recording incomplete", cas.dropped),
            );
        }
        // Arming a capture with no way to write it out left the recording reachable only
        // from outside this window: eject discards it, and the warning above described a
        // failure the user could not act on. The window has no file dialog, so the path
        // is typed, as the debugger's addresses are.
        ui.horizontal(|ui| {
            ui.label("Save to");
            ui.add(
                egui::TextEdit::singleline(&mut self.record_to)
                    .desired_width(160.0)
                    .hint_text("recording.cas"),
            );
            if ui.small_button("Save").clicked() {
                let path = std::path::PathBuf::from(self.record_to.clone());
                match self.session.with(move |ctx| ctx.tape.save(&path)) {
                    Ok(n) => self.say(format!("wrote {n} bytes to {}", self.record_to)),
                    Err(e) => self.fail(e.to_string()),
                }
            }
        });

        let mut on = cas.audio_on;
        if ui
            .checkbox(&mut on, "Speaker (games use the tape port for sound)")
            .changed()
        {
            self.set_audio(on);
        }
    }

    /// Report something that worked.
    fn say(&mut self, text: impl Into<String>) {
        self.status = Some(Status {
            text: text.into(),
            failed: false,
            at: std::time::Instant::now(),
        });
    }

    /// Report something that did not, which is styled differently and matters more.
    fn fail(&mut self, text: impl Into<String>) {
        self.status = Some(Status {
            text: text.into(),
            failed: true,
            at: std::time::Instant::now(),
        });
    }

    /// The ROM images a restart should use, from the pickers or from the images this
    /// window was started with.
    fn rebuild_roms(&self) -> Result<Roms, String> {
        let charset = match self.pending_charset {
            Some(c) => c.bytes().to_vec(),
            None => self.roms.charset.clone(),
        };
        let mut roms = match self.pending_rom {
            Some(set) => Roms::embedded_set(set, &charset).map_err(|e| e.to_string())?,
            None => Roms {
                system: self.roms.system.clone(),
                charset,
                charset_alt: None,
            },
        };
        if let Some(alt) = &self.roms.charset_alt {
            roms = roms.with_alt_charset(alt);
        }
        Ok(roms)
    }

    /// The four drives, the head position, and what is waiting to be written back.
    ///
    /// There is no file picker here for the same reason there is none for tapes: disks
    /// go in with `--disk0` and come out here, and the interesting question at the
    /// window is what the machine is doing to them.
    fn disk_panel(&mut self, ui: &mut egui::Ui) {
        let disk = self.session.with(|ctx| trs80_host::disk_view(ctx));
        if !disk.fitted {
            return;
        }
        ui.heading("Disk");
        for drive in 0..4usize {
            let Some(slot) = disk.drives[drive].clone() else {
                continue;
            };
            ui.horizontal(|ui| {
                let short: String = slot.label.chars().take(16).collect();
                let selected = disk.select & (1 << drive) != 0;
                ui.label(format!(
                    "{drive}. {short}  track {}{}",
                    slot.track,
                    if selected { "  *" } else { "" }
                ));
                if ui.small_button("Eject").clicked() {
                    match self.session.with(move |ctx| {
                        let m = &mut ctx.machine;
                        ctx.disk.eject(m, drive)
                    }) {
                        Ok(true) => self.say(format!("drive {drive} written back")),
                        Ok(false) => self.say(format!("drive {drive} ejected")),
                        Err(e) => self.fail(e.to_string()),
                    }
                }
                let mut protect = slot.write_protect;
                if ui.checkbox(&mut protect, "protect").changed() {
                    self.session
                        .with(move |ctx| ctx.machine.set_disk_write_protect(drive, protect));
                }
                if slot.dirty {
                    ui.colored_label(Color32::from_rgb(0xD0, 0x80, 0x40), "modified");
                }
            });
        }
        ui.label(format!(
            "motor {}   {} density{}",
            if disk.motor { "ON" } else { "off" },
            if disk.double_density {
                "double"
            } else {
                "single"
            },
            if disk.side != 0 { "   side 1" } else { "" }
        ));
    }

    /// Attach or mute the audio device, opening one on first use.
    #[cfg(feature = "audio")]
    fn set_audio(&mut self, on: bool) {
        if !on {
            self.session.with(|ctx| ctx.set_muted(true));
            return;
        }
        match trs80_audio::open() {
            Ok(sink) => self.session.with(move |ctx| {
                ctx.set_audio(Some(sink));
                ctx.set_muted(false);
            }),
            Err(e) => self.fail(format!("no audio: {e}")),
        }
    }

    /// Without the `audio` feature there is no device to attach, only the capture the
    /// tape recorder and the agent's tone summary already run on.
    #[cfg(not(feature = "audio"))]
    fn set_audio(&mut self, _on: bool) {
        self.fail("built without audio support");
    }

    fn settings_panel(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        ui.heading("Machine");
        egui::ComboBox::from_label("RAM")
            .selected_text(self.pending.ram.label())
            .show_ui(ui, |ui| {
                for r in [RamSize::K4, RamSize::K16, RamSize::K32, RamSize::K48] {
                    ui.selectable_value(&mut self.pending.ram, r, r.label());
                }
            });

        let mut ei = self.pending.ei.is_some();
        if ui.checkbox(&mut ei, "Expansion Interface").changed() {
            self.pending.ei = ei.then(trs80_core::EiConfig::default);
        }
        if let Some(cfg) = &mut self.pending.ei {
            ui.indent("ei", |ui| {
                ui.checkbox(&mut cfg.rtc, "Real-time clock (40 Hz interrupt)");
                ui.checkbox(&mut cfg.printer_port, "Parallel printer");
                ui.checkbox(&mut cfg.disk.fitted, "Floppy controller");
                if cfg.disk.fitted {
                    ui.indent("disk", |ui| {
                        egui::ComboBox::from_label("Doubler")
                            .selected_text(match cfg.disk.doubler {
                                Doubler::None => "none",
                                Doubler::Percom => "Percom",
                                Doubler::RadioShack => "Radio Shack",
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut cfg.disk.doubler, Doubler::None, "none");
                                ui.selectable_value(
                                    &mut cfg.disk.doubler,
                                    Doubler::Percom,
                                    "Percom",
                                );
                                ui.selectable_value(
                                    &mut cfg.disk.doubler,
                                    Doubler::RadioShack,
                                    "Radio Shack (26-1143)",
                                );
                            });
                        let mut n = cfg.disk.drives.iter().filter(|d| d.present).count();
                        if ui
                            .add(egui::Slider::new(&mut n, 0..=4).text("drives"))
                            .changed()
                        {
                            for (i, d) in cfg.disk.drives.iter_mut().enumerate() {
                                d.present = i < n;
                            }
                        }
                        // A machine with a controller and no bootable disk polls the
                        // data register for ever, which is what the real one does.
                        ui.label("(a disk system with no system disk hangs at power-on)");
                    });
                } else {
                    cfg.disk.doubler = Doubler::None;
                }
            });
            // Fitting the card and doing something with the bytes are two settings,
            // and the checkbox above is only the first. Without this the machine
            // reports the printer permanently busy and LPRINT hangs — which is not
            // what someone who just ticked "Parallel printer" is asking for.
            self.pending.printer = if self.pending.ei.is_some_and(|e| e.printer_port) {
                trs80_core::PrinterConfig::Capture
            } else {
                trs80_core::PrinterConfig::Off
            };
        } else if self.pending.ram.needs_ei() {
            ui.colored_label(
                Color32::from_rgb(0xD0, 0x80, 0x40),
                "32K and 48K live on the Expansion Interface bus",
            );
        }
        ui.checkbox(&mut self.pending.lowercase_mod, "Lowercase modification");

        ui.separator();
        ui.heading("ROMs");
        // `None` keeps whatever the window was started with, which may have come from
        // files that no picker here can name.
        let rom_label = self.pending_rom.map_or("(as started)", RomSet::name);
        egui::ComboBox::from_label("System")
            .selected_text(rom_label)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.pending_rom, None, "(as started)");
                for set in RomSet::ALL {
                    ui.selectable_value(&mut self.pending_rom, Some(set), set.name());
                }
            });
        let cs_label = self
            .pending_charset
            .map_or("(as started)".to_string(), |c| c.number().to_string());
        egui::ComboBox::from_label("Characters")
            .selected_text(cs_label)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.pending_charset, None, "(as started)");
                for c in CharSet::ALL {
                    ui.selectable_value(
                        &mut self.pending_charset,
                        Some(c),
                        format!("{} — {}", c.number(), c.describe()),
                    );
                }
            });

        // The widgets above edit `pending`; the machine keeps running the config it
        // started with, and the status bar reads *that*. Without this the panel says 48K
        // while the bar says 16K and nothing explains the difference.
        if self.pending != view.config
            || self.pending_rom.is_some()
            || self.pending_charset.is_some()
        {
            ui.colored_label(WARN, "changed — not applied until the machine restarts");
        }
        if ui.button("Restart machine").clicked() {
            match self.rebuild_roms() {
                Ok(roms) => match self.pending.validate() {
                    Ok(()) => {
                        let cfg = self.pending.clone();
                        self.roms = roms.clone();
                        self.chargen = CharGen::new(&roms).expect("character ROM is 1024 bytes");
                        // The build can still fail here, and swallowing it left the user
                        // told the machine had restarted while it went on running the
                        // old configuration — which then contradicts the panel above.
                        let built = self.session.with(move |ctx| match Machine::new(cfg, roms) {
                            Ok(m) => {
                                ctx.machine = m;
                                Ok(())
                            }
                            Err(e) => Err(e.to_string()),
                        });
                        self.drawn = (u64::MAX, false);
                        match built {
                            Ok(()) => self.say("machine restarted"),
                            Err(e) => self.fail(e),
                        }
                    }
                    Err(e) => self.fail(e.to_string()),
                },
                Err(e) => self.fail(e),
            }
        }

        ui.separator();
        ui.heading("Speed");
        let mut ratio = match view.speed {
            Speed::Ratio(r) => r,
            _ => 1.0,
        };
        if ui
            .add(
                egui::Slider::new(&mut ratio, 0.1..=20.0)
                    .logarithmic(true)
                    .text("x authentic"),
            )
            .changed()
        {
            self.session.set_speed(Speed::Ratio(ratio));
        }
        ui.horizontal(|ui| {
            if ui.button("1x").clicked() {
                self.session.set_speed(Speed::AUTHENTIC);
            }
            if ui.button("Max").clicked() {
                self.session.set_speed(Speed::Unthrottled);
            }
            if ui
                .button(if view.paused { "Resume" } else { "Pause" })
                .clicked()
            {
                if view.paused {
                    self.session.resume();
                } else {
                    self.session.pause();
                }
            }
        });

        ui.separator();
        self.cassette_panel(ui);

        ui.separator();
        self.disk_panel(ui);

        ui.separator();
        ui.heading("Display");
        ui.checkbox(&mut self.scanlines, "Scanline gaps");
        ui.checkbox(&mut self.green, "Green phosphor");
        ui.label(if view.wide {
            "32 columns"
        } else {
            "64 columns"
        });
        if self.chargen.has_alt() {
            ui.label(if view.alt_charset {
                "Character generator B"
            } else {
                "Character generator A"
            });
        }

        ui.separator();
        ui.heading("Keyboard");
        ui.radio_value(
            &mut self.key_mode,
            KeyMode::Symbolic,
            "Symbolic (comfortable)",
        );
        ui.radio_value(
            &mut self.key_mode,
            KeyMode::Positional,
            "Positional (for games)",
        );

        ui.separator();
        ui.horizontal(|ui| {
            if ui.button("RESET button").clicked() {
                self.session.reset(false);
            }
            if ui.button("Power cycle").clicked() {
                self.session.reset(true);
            }
        });

        ui.separator();
        ui.small("F1-F4 speed · F5 reset · F9 debugger · F10 this panel");
        ui.small("Esc = BREAK · Home = CLEAR · Backspace = ←");
    }

    fn debugger_window(&mut self, ctx: &egui::Context, view: &MachineView) {
        let mut open = self.show_debugger;
        egui::Window::new("Debugger")
            .open(&mut open)
            .default_width(520.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("Step").clicked() {
                        self.session.with(|c| c.machine.step());
                    }
                    if ui.button("Run").clicked() {
                        self.session.resume();
                    }
                    if ui.button("Pause").clicked() {
                        self.session.pause();
                    }
                    if ui.button("At PC").clicked() {
                        self.disasm_at = view.pc;
                    }
                });

                let regs = self.session.with(|c| {
                    let cpu = &c.machine.cpu;
                    format!(
                        "PC {:04X}  SP {:04X}  AF {:04X}  BC {:04X}\nDE {:04X}  HL {:04X}  IX {:04X}  IY {:04X}\nI {:02X}  R {:02X}  IM {}  IFF1 {}",
                        cpu.pc, cpu.sp, cpu.af(), cpu.bc(), cpu.de(), cpu.hl(), cpu.ix, cpu.iy,
                        cpu.i, cpu.r, cpu.im, cpu.iff1 as u8
                    )
                });
                ui.monospace(regs);
                if let Some((base, name, off)) = symbols::nearest(view.pc) {
                    if off < 0x200 {
                        ui.small(format!("{base:04X}+{off:X}  {name}"));
                    }
                }

                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Disassemble at");
                    let mut s = format!("{:04X}", self.disasm_at);
                    if ui.text_edit_singleline(&mut s).changed() {
                        if let Ok(v) = u16::from_str_radix(s.trim(), 16) {
                            self.disasm_at = v;
                        }
                    }
                });
                let at = self.disasm_at;
                // ROM names only: the window has no assembler of its own, so there are
                // no user labels to overlay.
                let listing = self.session.with(move |c| {
                    let syms = trs80_agent::symbols::Overlay::default();
                    trs80_agent::encode::disassemble(at, 48, |a| c.machine.peek(a), Some(&syms))
                });
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .id_salt("disasm")
                    .show(ui, |ui| ui.monospace(listing));

                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Memory at");
                    let mut s = format!("{:04X}", self.mem_at);
                    if ui.text_edit_singleline(&mut s).changed() {
                        if let Ok(v) = u16::from_str_radix(s.trim(), 16) {
                            self.mem_at = v;
                        }
                    }
                });
                let at = self.mem_at;
                let dump = self.session.with(move |c| {
                    trs80_agent::encode::hex_dump(at, &c.machine.read_bytes(at, 128))
                });
                egui::ScrollArea::vertical()
                    .max_height(160.0)
                    .id_salt("mem")
                    .show(ui, |ui| ui.monospace(dump));
            });
        self.show_debugger = open;
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let view = (**self.session.view()).clone();
        // A message names something the user just did. Left up, it sits beside live
        // readouts and reads as current.
        if self
            .status
            .as_ref()
            .is_some_and(|s| s.at.elapsed() > STATUS_LIFETIME)
        {
            self.status = None;
        }
        self.hotkeys(ctx);
        self.handle_input(ctx);
        self.refresh_texture(ctx, &view);

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.monospace(format!("{:.2} MHz", view.measured_mhz));
                ui.separator();
                ui.monospace(view.speed.label());
                ui.separator();
                ui.monospace(format!("{:.1}s emulated", view.millis / 1000.0));
                ui.separator();
                ui.monospace(format!("PC {:04X}", view.pc));
                // Without this a halted machine is indistinguishable from a running
                // one: the PC stops moving, but so does an idle ROM loop, and
                // `measured_mhz` keeps reporting a healthy clock because a halted CPU
                // still runs M1 cycles. The agent's header has always said "halted";
                // the window did not.
                if view.halted {
                    ui.colored_label(WARN, "HALTED");
                }
                ui.separator();
                ui.monospace(format!(
                    "{} {}",
                    view.config.ram.label(),
                    if view.config.has_ei() { "+EI" } else { "" }
                ));
                if view.running_job {
                    ui.separator();
                    ui.colored_label(Color32::from_rgb(0x60, 0xC0, 0xFF), "agent running");
                }
                if let Some(s) = &self.status {
                    ui.separator();
                    if s.failed {
                        ui.colored_label(WARN, &s.text);
                    } else {
                        ui.label(&s.text);
                    }
                }
            });
        });

        if self.show_settings {
            egui::SidePanel::right("settings")
                .default_width(260.0)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| self.settings_panel(ui, &view));
                });
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(Color32::from_gray(16)))
            .show(ctx, |ui| self.screen_panel(ui, &view));

        if self.show_debugger {
            self.debugger_window(ctx, &view);
        }

        // The machine runs on its own thread, so the window only has to keep up with
        // the eye rather than with the emulation.
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }
}

/// Open the window. Blocks until it is closed.
pub fn run(session: Session, roms: Roms) -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([
                SCREEN_W as f32 * PIXEL_ASPECT * 3.0 + 280.0,
                SCREEN_H as f32 * 3.0 + 40.0,
            ])
            .with_title("TRS-80 Model I"),
        ..Default::default()
    };
    eframe::run_native(
        "TRS-80 Model I",
        options,
        Box::new(move |_cc| Ok(Box::new(App::new(session, &roms)))),
    )
}
