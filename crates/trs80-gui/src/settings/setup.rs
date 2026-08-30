//! The machine setup window: what to build, and what it will cost to build it.
//!
//! A window of its own rather than a strip down the side. The strip was 260px of an
//! 879px window — 30% of the screen given up whether or not anyone was using it — and
//! too narrow to lay a form out in, so every label sat to the right of its control and no
//! two rows lined up. An `egui::Window` would not have fixed that: those are areas inside
//! the viewport and are clipped to it, so one would always cover the picture it is there
//! to help you adjust. `show_viewport_immediate` gives a real second OS window that can
//! sit beside the emulator, and reports `ViewportClass::Embedded` when a backend cannot
//! do that, which is where the floating fallback comes in.
//!
//! Everything here needs a rebuilt machine. Everything that acts on the machine as it is
//! stays in the main window, so "will this restart my machine?" is answered by which
//! window the control is in rather than by a badge on every row.

use crate::keymap::KeyMode;
use crate::settings::model::{CharSource, Edit, Field, Printer, RomSource};
use crate::{App, Request, WARN};
use eframe::egui;
use trs80_core::{CharGenJumper, CharSet, Doubler, MachineConfig, RamFill, RamSize, RomSet};
use trs80_host::MachineView;

/// Which page of the setup window is showing.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tab {
    #[default]
    Machine,
    Storage,
    Roms,
    Display,
    Input,
    Advanced,
}

impl Tab {
    pub const ALL: [Tab; 6] = [
        Tab::Machine,
        Tab::Storage,
        Tab::Roms,
        Tab::Display,
        Tab::Input,
        Tab::Advanced,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Machine => "Machine",
            Tab::Storage => "Storage",
            Tab::Roms => "ROMs",
            Tab::Display => "Display",
            Tab::Input => "Input",
            Tab::Advanced => "Advanced",
        }
    }
}

impl App {
    pub(crate) fn setup_window(&mut self, ctx: &egui::Context, view: &MachineView) {
        if !self.show_setup {
            return;
        }
        let id = egui::ViewportId::from_hash_of("trs80-setup");
        let builder = egui::ViewportBuilder::default()
            .with_title("TRS-80 — machine setup")
            .with_inner_size([640.0, 520.0]);
        ctx.show_viewport_immediate(id, builder, |ctx, class| {
            if class == egui::ViewportClass::Embedded {
                // No multi-window backend. A floating window is worse — it covers the
                // screen — but it is better than the settings being unreachable.
                let mut open = true;
                egui::Window::new("Machine setup")
                    .open(&mut open)
                    .default_width(560.0)
                    .show(ctx, |ui| self.setup_ui(ui, view));
                self.show_setup = open;
            } else {
                egui::TopBottomPanel::bottom("setup-footer").show(ctx, |ui| self.setup_footer(ui));
                egui::CentralPanel::default().show(ctx, |ui| self.setup_ui(ui, view));
                if ctx.input(|i| i.viewport().close_requested()) {
                    self.show_setup = false;
                }
            }
        });
    }

    fn setup_ui(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        ui.horizontal(|ui| {
            for tab in Tab::ALL {
                if ui.selectable_label(self.tab == tab, tab.title()).clicked() {
                    self.tab = tab;
                }
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| match self.tab {
            Tab::Machine => self.machine_tab(ui),
            Tab::Storage => self.storage_tab(ui, view),
            Tab::Roms => self.roms_tab(ui),
            Tab::Display => self.display_tab(ui, view),
            Tab::Input => self.input_tab(ui),
            Tab::Advanced => self.advanced_tab(ui),
        });
    }

    /// A `●` in the label column for a row that differs from the running machine.
    fn row(&self, ui: &mut egui::Ui, field: Field, label: &str) {
        ui.horizontal(|ui| {
            if self.model.differs(field) {
                ui.colored_label(WARN, "●")
                    .on_hover_text("changed — the machine has to restart");
            }
            ui.label(label);
        });
    }

    fn machine_tab(&mut self, ui: &mut egui::Ui) {
        egui::Grid::new("machine")
            .num_columns(2)
            .spacing([16.0, 6.0])
            .show(ui, |ui| {
                self.row(ui, Field::Preset, "Start from");
                ui.horizontal(|ui| {
                    let current = self
                        .model
                        .matched_preset()
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| match self.model.diverged_from() {
                            Some(from) => format!("{from} + changes"),
                            None => String::from("Custom"),
                        });
                    // `from_id_salt`, not `from_label`: in a grid the label is its own
                    // cell, and `from_label` derives the widget id from the label text —
                    // so two combos with the same label would share an id and open
                    // together.
                    egui::ComboBox::from_id_salt("preset")
                        .selected_text(current)
                        .width(300.0)
                        .show_ui(ui, |ui| {
                            for name in MachineConfig::PRESETS {
                                let cfg = MachineConfig::preset(name).unwrap();
                                if ui
                                    .selectable_label(false, format!("{name} — {}", cfg.describe()))
                                    .clicked()
                                {
                                    self.model.set(Edit::Preset(name));
                                }
                            }
                        })
                        .response
                        .on_hover_text(
                            "a machine: how much RAM and what is on the bus. \
                             Modifications like the lowercase mod are kept.",
                        );
                });
                ui.end_row();

                self.row(ui, Field::Ram, "RAM");
                let mut ram = self.model.config().ram;
                egui::ComboBox::from_id_salt("ram")
                    .selected_text(ram.label())
                    .show_ui(ui, |ui| {
                        for r in RamSize::ALL {
                            ui.selectable_value(&mut ram, r, r.label());
                        }
                    })
                    .response
                    .on_hover_text("everything above 0x7FFF is on the Expansion Interface bus");
                if ram != self.model.config().ram {
                    self.model.set(Edit::Ram(ram));
                }
                ui.end_row();

                self.row(ui, Field::Ei, "Expansion Interface");
                let mut ei = self.model.config().has_ei();
                if ui
                    .checkbox(&mut ei, "fitted")
                    .on_hover_text(
                        "RAM above 16K, the clock, the printer port, the floppy \
                         controller and the RS-232 card all live on it",
                    )
                    .changed()
                {
                    self.model.set(Edit::Ei(ei));
                }
                ui.end_row();

                if let Some(cfg) = self.model.config().ei {
                    self.row(ui, Field::Rtc, "Real-time clock");
                    let mut on = cfg.rtc;
                    if ui
                        .checkbox(&mut on, "40 Hz interrupt")
                        .on_hover_text("without it, and without the controller, the Z80's INT line has no source at all")
                        .changed()
                    {
                        self.model.set(Edit::Rtc(on));
                    }
                    ui.end_row();
                }

                self.row(ui, Field::Printer, "Parallel printer");
                ui.vertical(|ui| {
                    let now = self.model.printer();
                    for p in [Printer::None, Printer::Fitted, Printer::Capturing] {
                        if ui
                            .radio(now == p, p.describe())
                            .clicked()
                            && now != p
                        {
                            self.model.set(Edit::Printer(p));
                        }
                    }
                });
                ui.end_row();

                self.row(ui, Field::Rs232, "RS-232 card");
                let mut on = self.model.config().ei.is_some_and(|e| e.rs232);
                if ui
                    .checkbox(&mut on, "fitted")
                    .on_hover_text("the endpoint it talks to is in the main window, and can change without a restart")
                    .changed()
                {
                    self.model.set(Edit::Rs232(on));
                }
                ui.end_row();

                self.row(ui, Field::Controller, "Floppy controller");
                let mut on = self.model.disk().fitted;
                if ui.checkbox(&mut on, "fitted").changed() {
                    self.model.set(Edit::Controller(on));
                }
                ui.end_row();

                if self.model.disk().fitted {
                    self.row(ui, Field::Doubler, "Doubler");
                    let mut d = self.model.disk().doubler;
                    egui::ComboBox::from_id_salt("doubler")
                        .selected_text(d.describe())
                        .show_ui(ui, |ui| {
                            for option in Doubler::ALL {
                                ui.selectable_value(&mut d, option, option.describe());
                            }
                        })
                        .response
                        .on_hover_text("double density, and the only route to side 1");
                    if d != self.model.disk().doubler {
                        self.model.set(Edit::Doubler(d));
                    }
                    ui.end_row();

                    // Four checkboxes, not a count. The slider this replaces could not
                    // express drives 0 and 2 — a perfectly legal cable — and touching it
                    // silently moved a disk off drive 2 onto a drive that no longer
                    // existed.
                    for n in 0..4 {
                        self.row(ui, Field::Drive(n), &format!("Drive {n}"));
                        ui.horizontal(|ui| {
                            let spec = self.model.disk().drives[n];
                            let mut present = spec.present;
                            if ui.checkbox(&mut present, "on the cable").changed() {
                                self.model.set(Edit::DrivePresent(n, present));
                            }
                            if present {
                                let mut tracks = spec.tracks as u32;
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut tracks)
                                            .range(35..=80)
                                            .suffix(" tracks"),
                                    )
                                    .on_hover_text(
                                        "35 is what TRSDOS formats; 40 is what most \
                                         drives can reach",
                                    )
                                    .changed()
                                {
                                    self.model.set(Edit::DriveTracks(n, tracks as u8));
                                }
                            }
                        });
                        ui.end_row();
                    }
                }

                self.row(ui, Field::Lowercase, "Lowercase modification");
                let mut on = self.model.config().lowercase_mod;
                if ui
                    .checkbox(&mut on, "fitted")
                    .on_hover_text(
                        "a seventh bit of video RAM and a character generator that \
                         decodes it. Fits any machine, which is why it is not a preset.",
                    )
                    .changed()
                {
                    self.model.set(Edit::Lowercase(on));
                }
                ui.end_row();
            });

        for w in self.model.warnings() {
            ui.small(w);
        }
    }

    /// Drives and decks: the things you change while the machine is running.
    ///
    /// They are in this window rather than the main one only because there is room for
    /// them here. Nothing on this tab needs a restart, which is why it has no `●` marks
    /// and takes no part in the footer's change list.
    fn storage_tab(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        self.disk_panel(ui, view);

        ui.horizontal(|ui| {
            // `flush_all` writes every drive back to the file it came from. It existed
            // and nothing in this window called it: the only way to save a disk was to
            // eject it, and closing the window merely warned — to stderr, which nobody
            // launching from an icon ever sees.
            if ui
                .button("Write all disks back")
                .on_hover_text(
                    "save every modified disk to the file it came from, without ejecting",
                )
                .clicked()
            {
                let failed: Vec<String> = self.session.with(|ctx| {
                    ctx.disk
                        .flush_all(&ctx.machine)
                        .into_iter()
                        .filter_map(|(n, r)| r.err().map(|e| format!("drive {n}: {e}")))
                        .collect()
                });
                if failed.is_empty() {
                    self.say("disks written back");
                } else {
                    self.fail(failed.join("; "));
                }
            }
        });

        ui.horizontal(|ui| {
            ui.label("Look for images in");
            ui.add(
                egui::TextEdit::singleline(&mut self.disk_dir)
                    .desired_width(240.0)
                    .hint_text("$TRS80_DISK_DIR, then ./disks"),
            )
            .on_hover_text("searched first, the same order `--disk-dir` uses");
            if ui.small_button("Browse…").clicked() {
                if let Some(dir) = rfd::FileDialog::new()
                    .set_title("Disk library")
                    .pick_folder()
                {
                    self.disk_dir = dir.display().to_string();
                }
            }
        });

        ui.separator();
        self.cassette_panel(ui);
    }

    fn roms_tab(&mut self, ui: &mut egui::Ui) {
        egui::Grid::new("roms")
            .num_columns(2)
            .spacing([16.0, 6.0])
            .show(ui, |ui| {
                self.row(ui, Field::Rom, "System ROM");
                let now = self.model.pending().rom.clone();
                let text = match &now {
                    RomSource::AsStarted => String::from("as started"),
                    RomSource::Builtin(s) => s.name().to_string(),
                    RomSource::Files { a, .. } => a.display().to_string(),
                };
                egui::ComboBox::from_id_salt("romset")
                    .selected_text(text)
                    .width(340.0)
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(false, "as started").clicked() {
                            self.model.set(Edit::Rom(RomSource::AsStarted));
                        }
                        for set in RomSet::ALL {
                            if ui
                                .selectable_label(
                                    false,
                                    format!("{} — {}", set.name(), set.describe()),
                                )
                                .clicked()
                            {
                                self.model.set(Edit::Rom(RomSource::Builtin(set)));
                            }
                        }
                    });
                ui.end_row();

                self.row(ui, Field::CharSet, "Character generator");
                self.charset_row(ui, "charset", false);
                ui.end_row();

                self.row(ui, Field::CharSetB, "Second generator");
                self.charset_row(ui, "charset-b", true);
                ui.end_row();

                self.row(ui, Field::Chargen, "Jumper JP4/JP5");
                let mut j = self.model.config().video.chargen;
                egui::ComboBox::from_id_salt("chargen")
                    .selected_text(j.name())
                    .show_ui(ui, |ui| {
                        for option in CharGenJumper::ALL {
                            ui.selectable_value(&mut j, option, option.name());
                        }
                    })
                    .response
                    .on_hover_text("which generator is wired up, or whether port FF chooses");
                if j != self.model.config().video.chargen {
                    self.model.set(Edit::Chargen(j));
                }
                ui.end_row();
            });
    }

    fn charset_row(&mut self, ui: &mut egui::Ui, salt: &str, second: bool) {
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
        egui::ComboBox::from_id_salt(salt)
            .selected_text(text)
            .width(340.0)
            .show_ui(ui, |ui| {
                if ui.selectable_label(false, "as started").clicked() {
                    self.model.set(make(CharSource::AsStarted));
                }
                if second && ui.selectable_label(false, "empty socket").clicked() {
                    self.model.set(make(CharSource::Empty));
                }
                for c in CharSet::ALL {
                    if ui
                        .selectable_label(false, format!("{} — {}", c.number(), c.describe()))
                        .clicked()
                    {
                        self.model.set(make(CharSource::Builtin(c)));
                    }
                }
            });
    }

    /// How the picture is drawn. None of it touches the machine.
    fn display_tab(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        ui.checkbox(&mut self.scanlines, "Scanline gaps")
            .on_hover_text(
                "dim alternate raster lines, the way a photograph of the real tube looks",
            );
        ui.checkbox(&mut self.green, "Green phosphor")
            .on_hover_text("for anyone who had a monitor rather than a television");
        ui.separator();
        ui.label(format!(
            "The machine is showing {}.",
            if view.wide {
                "32 columns"
            } else {
                "64 columns"
            }
        ));
        if self.chargen.has_alt() {
            ui.label(format!(
                "Character generator {} is selected.",
                if view.alt_charset { "B" } else { "A" }
            ));
        }
        ui.small(
            "Which generator is fitted, and whether the machine can switch, is on the ROMs tab.",
        );

        ui.separator();
        ui.checkbox(&mut self.integer_scale, "Crisp scaling")
            .on_hover_text(
                "a whole number of host pixels per dot. Sharper, at the cost of a border when the window is not a multiple of the raster.",
            );
        if ui
            .button(if self.fullscreen {
                "Leave full screen"
            } else {
                "Full screen"
            })
            .on_hover_text("Esc will not leave it — Esc is BREAK on this machine")
            .clicked()
        {
            self.fullscreen = !self.fullscreen;
            ui.ctx().send_viewport_cmd_to(
                egui::ViewportId::ROOT,
                egui::ViewportCommand::Fullscreen(self.fullscreen),
            );
        }

        ui.separator();
        if ui
            .button("Save screenshot…")
            .on_hover_text("the machine's screen as a PNG, at four pixels per dot")
            .clicked()
        {
            self.save_screenshot();
        }
    }

    /// How the host keyboard reaches the matrix.
    fn input_tab(&mut self, ui: &mut egui::Ui) {
        ui.radio_value(
            &mut self.key_mode,
            KeyMode::Symbolic,
            "Symbolic (comfortable)",
        )
        .on_hover_text("the character you typed, wherever it is on your keyboard");
        ui.radio_value(
            &mut self.key_mode,
            KeyMode::Positional,
            "Positional (for games)",
        )
        .on_hover_text(
            "the matrix key in the same place, for a game that reads the matrix directly",
        );

        ui.separator();
        // These were two `ui.small` lines at the bottom of a scroll, so they vanished
        // with the panel that carried them.
        egui::Grid::new("keys")
            .num_columns(2)
            .spacing([16.0, 4.0])
            .show(ui, |ui| {
                for (key, means) in [
                    ("Esc", "BREAK — stops a running BASIC program"),
                    ("Home", "CLEAR"),
                    (
                        "Backspace",
                        "left arrow, which the ROM treats as a destructive backspace",
                    ),
                    ("Tab", "left alone, so it can still move focus"),
                    (
                        "F1 – F4",
                        "quarter speed, authentic, four times, unthrottled",
                    ),
                    ("F5", "RESET button — a warm start, not a power cycle"),
                    ("F9", "debugger"),
                    ("F10", "this window"),
                ] {
                    ui.monospace(key);
                    ui.label(means);
                    ui.end_row();
                }
            });
    }

    fn advanced_tab(&mut self, ui: &mut egui::Ui) {
        egui::Grid::new("advanced")
            .num_columns(2)
            .spacing([16.0, 6.0])
            .show(ui, |ui| {
                self.row(ui, Field::RamFill, "RAM at power-on");
                ui.vertical(|ui| {
                    let now = self.model.config().ram_fill;
                    if ui.radio(matches!(now, RamFill::Zero), "zeroed").clicked() {
                        self.model.set(Edit::RamFill(RamFill::Zero));
                    }
                    ui.horizontal(|ui| {
                        let mut byte = match now {
                            RamFill::Pattern(b) => b,
                            _ => 0xE5,
                        };
                        if ui
                            .radio(matches!(now, RamFill::Pattern(_)), "one byte throughout")
                            .clicked()
                        {
                            self.model.set(Edit::RamFill(RamFill::Pattern(byte)));
                        }
                        if matches!(now, RamFill::Pattern(_)) {
                            let mut v = byte as u32;
                            if ui
                                .add(egui::DragValue::new(&mut v).range(0..=255).hexadecimal(2, false, true))
                                .changed()
                            {
                                byte = v as u8;
                                self.model.set(Edit::RamFill(RamFill::Pattern(byte)));
                            }
                        }
                    });
                    if ui
                        .radio(matches!(now, RamFill::Random { .. }), "random")
                        .on_hover_text("what a real machine holds at power-on, and what a program that reads uninitialised memory will trip over")
                        .clicked()
                    {
                        self.model.set(Edit::RamFill(RamFill::Random { seed: 1 }));
                    }
                });
                ui.end_row();

                self.row(ui, Field::Video, "Wide mode");
                let mut wide = self.model.config().video.allow_wide;
                if ui
                    .checkbox(&mut wide, "honour port FF bit 3")
                    .on_hover_text("32 double-width columns, which some programs switch to")
                    .changed()
                {
                    self.model.set(Edit::AllowWide(wide));
                }
                ui.end_row();

                self.row(ui, Field::Video, "Glyph first line");
                let mut first = self.model.config().video.glyph_first_line as u32;
                if ui
                    .add(egui::DragValue::new(&mut first).range(0..=4))
                    .on_hover_text(
                        "which of the twelve scanlines of a cell the eight glyph rows \
                         start on. 0 is top-aligned, which leaves the inter-line gap \
                         real hardware shows.",
                    )
                    .changed()
                {
                    self.model.set(Edit::GlyphFirstLine(first as u8));
                }
                ui.end_row();
            });
    }

    /// What Apply will do, and the buttons that do it.
    fn setup_footer(&mut self, ui: &mut egui::Ui) {
        let changes = self.model.changes();
        for c in self.model.coercions() {
            ui.colored_label(WARN, format!("{} — {}", c.what, c.why));
        }

        if changes.is_empty() {
            ui.horizontal(|ui| {
                ui.label("nothing to apply");
                ui.add_enabled(false, egui::Button::new("Apply and restart"));
            });
            return;
        }

        egui::CollapsingHeader::new(format!(
            "{} change{}",
            changes.len(),
            if changes.len() == 1 { "" } else { "s" }
        ))
        .default_open(true)
        .show(ui, |ui| {
            for c in &changes {
                ui.small(format!("{}: {} → {}", c.what, c.from, c.to));
            }
        });

        if let Err(e) = self.model.can_apply() {
            ui.colored_label(WARN, e.to_string());
        }

        let plan = self.restart_plan();
        // Inline rather than a modal, which this crate decided against for a live
        // emulator and was right about for a reason the comment does not give: egui
        // buttons are not focusable, so `wants_keyboard_input()` stays false and a modal
        // would sit there while every keystroke went into BASIC underneath it.
        if self.confirm_restart {
            if let Some(w) = plan.warning() {
                ui.colored_label(WARN, w);
            }
            ui.horizontal(|ui| {
                if !plan.dirty.is_empty() && ui.button("Write disks back, then restart").clicked() {
                    self.request = Some(Request::Restart { flush: true });
                    self.confirm_restart = false;
                }
                if ui.button("Discard and restart").clicked() {
                    self.request = Some(Request::Restart { flush: false });
                    self.confirm_restart = false;
                }
                if ui.button("Cancel").clicked() {
                    self.confirm_restart = false;
                }
            });
            return;
        }

        ui.horizontal(|ui| {
            if ui.button("Revert").clicked() {
                self.model.revert();
            }
            let can = self.model.can_apply();
            let apply = ui.add_enabled(can.is_ok(), egui::Button::new("Apply and restart"));
            if let Err(e) = &can {
                apply.on_hover_text(e.to_string());
            } else if apply.clicked() {
                if plan.needs_confirmation() {
                    self.confirm_restart = true;
                } else {
                    self.request = Some(Request::Restart { flush: false });
                }
            }
        });
    }
}
