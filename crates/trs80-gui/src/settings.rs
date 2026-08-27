//! The settings side panel: what machine to build, and what is in it.
//!
//! Split out of `lib.rs` because it was the larger half of a 934-line file and the one
//! most likely to grow — every piece of hardware the emulator learns about wants a row
//! here. Still `impl App`: the panel reads and writes the same pending configuration the
//! window holds, and separating that state is a different change from separating the
//! code that draws it.

use crate::keymap::KeyMode;
use crate::{App, WARN};
use eframe::egui;
use egui::Color32;
use trs80_core::{CharGen, CharSet, Doubler, Machine, RamSize, RomSet};
use trs80_host::{MachineView, Speed};

impl App {
    pub(crate) fn settings_panel(&mut self, ui: &mut egui::Ui, view: &MachineView) {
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
        // A restart replaces the machine wholesale, so every disk and tape comes out and
        // anything written to a disk and not yet flushed is gone — `DiskHost` keeps the
        // path but `disk_view` gates each slot on the drive still holding the image, so
        // the write-back can no longer find it. The "modified" badge warning about
        // exactly that disappears with the drive row.
        let dirty: Vec<usize> = {
            let d = self.session.with(|ctx| trs80_host::disk_view(ctx));
            (0..4)
                .filter(|i| d.drives[*i].as_ref().is_some_and(|s| s.dirty))
                .collect()
        };
        let restart = if self.confirm_restart {
            let list: Vec<String> = dirty.iter().map(|d| d.to_string()).collect();
            ui.colored_label(
                WARN,
                format!(
                    "Drive {} {} unwritten changes. Restarting discards them.",
                    list.join(", "),
                    if dirty.len() == 1 { "has" } else { "have" }
                ),
            );
            let mut go = false;
            ui.horizontal(|ui| {
                if ui.button("Discard and restart").clicked() {
                    go = true;
                }
                if ui.button("Cancel").clicked() {
                    self.confirm_restart = false;
                }
            });
            if go {
                self.confirm_restart = false;
            }
            go
        } else if ui.button("Restart machine").clicked() {
            if dirty.is_empty() {
                true
            } else {
                self.confirm_restart = true;
                false
            }
        } else {
            false
        };
        if restart {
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
        self.disk_panel(ui, view);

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
}
