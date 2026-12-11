//! The Machine tab: what the machine is, in four sections, each a piece of its hardware.

use super::*;

/// The drive sizes worth naming, and what each one was.
///
/// A free number could express all of them and named none: `tracks` is the mechanical
/// head stop, so the choice is "which drive is on the cable", not a measurement. The
/// list is not exhaustive by accident — a config carrying anything else still displays
/// its own value through [`track_label`], it simply is not one of the offered options.
use trs80_core::DRIVE_TRACKS as TRACK_CHOICES;

fn track_label(tracks: u8) -> String {
    let what = match tracks {
        35 => " — what TRSDOS formats",
        40 => " — most Model I drives",
        77 => " — 8-inch",
        80 => " — quad density, 96 tpi",
        _ => "",
    };
    format!("{tracks} tracks{what}")
}

impl App {
    pub(super) fn settings_machine_tab(&mut self, ui: &mut egui::Ui) {
        self.settings_machine_section(ui);
        self.settings_memory_section(ui);
        self.settings_ei_section(ui);
        self.settings_drives_section(ui);
    }

    /// What the machine starts from, how much RAM it has, and the keyboard modification.
    pub(super) fn settings_machine_section(&mut self, ui: &mut egui::Ui) {
        section(ui, "The machine", None, |rows| {
            rows.row(
                self.settings_label(Field::Preset, "Start from"),
                "a machine: how much RAM and what is on the bus. Modifications like the \
                 lowercase mod are kept.",
                |ui| {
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
                        let shown = current.clone();
                        let matched = self.model.matched_preset();
                        let picked = egui::ComboBox::from_id_salt("preset")
                            .selected_text(current)
                            .width(300.0)
                            .show_ui(ui, |ui| {
                                for name in MachineConfig::PRESETS {
                                    let cfg = MachineConfig::preset(name).unwrap();
                                    let text = format!("{name} — {}", cfg.describe());
                                    if crate::choice(ui, matched == Some(*name), text).clicked() {
                                        self.model.set(Edit::Preset(name));
                                    }
                                }
                            })
                            .response;
                        crate::named(&picked, "Start from", &shown);
                        picked
                    })
                    .inner
                },
            );
            rows.row(
                self.settings_label(Field::Ram, "RAM"),
                "everything above 0x7FFF is on the Expansion Interface bus",
                |ui| {
                    let now = self.model.config().ram;
                    let (r, picked) = enum_combo(
                        ui,
                        "ram",
                        now,
                        RamSize::ALL,
                        |r| r.name().to_string(),
                        "RAM",
                    );
                    if let Some(ram) = picked {
                        self.model.set(Edit::Ram(ram));
                    }
                    r
                },
            );
            let lowercase = format!(
                "{}. Fits any machine, which is why it is not a preset.",
                trs80_core::config::LOWERCASE_MOD_IS
            );
            rows.row(
                self.settings_label(Field::Lowercase, "Lowercase modification"),
                &lowercase,
                |ui| {
                    let now = self.model.config().lowercase_mod;
                    let (r, ticked) = tick(ui, now, "fitted", "Lowercase modification fitted");
                    if let Some(on) = ticked {
                        self.model.set(Edit::Lowercase(on));
                    }
                    r
                },
            );
        });
    }

    /// What RAM holds at power-on.
    pub(super) fn settings_memory_section(&mut self, ui: &mut egui::Ui) {
        section(ui, "Memory at power-on", None, |rows| {
            rows.row(
                self.settings_label(Field::RamFill, "RAM at power-on"),
                "",
                |ui| {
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
                                    .add(
                                        egui::DragValue::new(&mut v)
                                            .range(0..=255)
                                            .hexadecimal(2, false, true),
                                    )
                                    .changed()
                                {
                                    byte = v as u8;
                                    self.model.set(Edit::RamFill(RamFill::Pattern(byte)));
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            let seed = match now {
                                RamFill::Random { seed } => seed,
                                _ => 1,
                            };
                            // Clicked while already random it keeps the seed: a machine loaded with
                            // seed 42 was set back to 1, and nothing could set another.
                            if ui
                                .radio(matches!(now, RamFill::Random { .. }), "random")
                                .on_hover_text(
                                    "what a real machine holds at power-on, and what a program \
                                 that reads uninitialised memory will trip over",
                                )
                                .clicked()
                            {
                                self.model.set(Edit::RamFill(RamFill::Random { seed }));
                            }
                            if matches!(now, RamFill::Random { .. }) {
                                let mut v = seed;
                                let r = ui.add(egui::DragValue::new(&mut v)).on_hover_text(
                                    "the same seed fills RAM the same way at every power-on",
                                );
                                r.widget_info(|| {
                                    let mut info = egui::WidgetInfo::labeled(
                                        egui::WidgetType::DragValue,
                                        r.enabled(),
                                        "Random seed",
                                    );
                                    info.value = Some(v as f64);
                                    info
                                });
                                if r.changed() {
                                    self.model.set(Edit::RamFill(RamFill::Random { seed: v }));
                                }
                            }
                        });
                    })
                    .response
                },
            );
        });
    }

    /// The Expansion Interface and the cards on it, and what is wrong with them.
    pub(super) fn settings_ei_section(&mut self, ui: &mut egui::Ui) {
        // Every card stays visible and enabled with the interface unticked, because
        // ticking one fits the interface for you — which is the route the disk panel's
        // own help text sends a newcomer down. Hiding them would close it.
        section(ui, "Expansion Interface", None, |rows| {
            let carries = format!("{} all live on it", trs80_core::config::EI_CARRIES);
            rows.row(
                self.settings_label(Field::Ei, "Expansion Interface"),
                &carries,
                |ui| {
                    let now = self.model.config().has_ei();
                    let (r, ticked) = tick(ui, now, "fitted", "Expansion Interface fitted");
                    if let Some(on) = ticked {
                        self.model.set(Edit::Ei(on));
                    }
                    r
                },
            );
            rows.row(
                self.settings_label(Field::Rtc, "Real-time clock"),
                "without it, and without the controller, the Z80's INT line has no source at all",
                |ui| {
                    let now = self.model.config().ei.is_some_and(|e| e.rtc);
                    let (r, ticked) = tick(
                        ui,
                        now,
                        "40 Hz interrupt",
                        "Real-time clock 40 Hz interrupt",
                    );
                    if let Some(on) = ticked {
                        self.model.set(Edit::Rtc(on));
                    }
                    r
                },
            );
            rows.row(
                self.settings_label(Field::Printer, "Parallel printer"),
                "",
                |ui| {
                    ui.vertical(|ui| {
                        let now = self.model.printer();
                        for p in [Printer::None, Printer::Fitted, Printer::Capturing] {
                            if ui.radio(now == p, p.describe()).clicked() && now != p {
                                self.model.set(Edit::Printer(p));
                            }
                        }
                    })
                    .response
                },
            );
            // Fitting the card here only fits the card. What it is plugged into is on the
            // Storage pane, which changes it without a restart.
            rows.row(
                self.settings_label(Field::Rs232, "RS-232 card"),
                "the card itself, on ports E8–EB. What is on the other end is chosen on \
                 the Storage pane, or with --serial on the command line",
                |ui| {
                    let now = self.model.config().ei.is_some_and(|e| e.rs232);
                    let (r, ticked) = tick(ui, now, "fitted", "RS-232 card fitted");
                    if let Some(on) = ticked {
                        self.model.set(Edit::Rs232(on));
                    }
                    r
                },
            );
            rows.row(
                self.settings_label(Field::Controller, "Floppy controller"),
                "",
                |ui| {
                    let now = self.model.disk().fitted;
                    let (r, ticked) = tick(ui, now, "fitted", "Floppy controller fitted");
                    if let Some(on) = ticked {
                        self.model.set(Edit::Controller(on));
                    }
                    r
                },
            );
            if self.model.disk().fitted {
                rows.row(
                    self.settings_label(Field::Doubler, "Doubler"),
                    "double density, and the only route to side 1",
                    |ui| {
                        let now = self.model.disk().doubler;
                        let name = |d: Doubler| d.describe().to_string();
                        let (r, picked) =
                            enum_combo(ui, "doubler", now, Doubler::ALL, name, "Doubler");
                        if let Some(d) = picked {
                            self.model.set(Edit::Doubler(d));
                        }
                        r
                    },
                );
            }
        });

        self.settings_warnings_about(ui, |f| f == Field::Ei);
    }

    /// The floppy controller, its doubler and its drives, while the interface has one.
    pub(super) fn settings_drives_section(&mut self, ui: &mut egui::Ui) {
        if self.model.disk().fitted {
            section(ui, "Drives", None, |rows| {
                // Four checkboxes, not a count. The slider this replaces could not
                // express drives 0 and 2 — a perfectly legal cable — and touching it
                // silently moved a disk off drive 2 onto a drive that no longer
                // existed.
                for n in 0..4 {
                    rows.row(
                        self.settings_label(Field::Drive(n), &format!("Drive {n}")),
                        "",
                        |ui| {
                            ui.horizontal(|ui| {
                                let spec = self.model.disk().drives[n];
                                let cable = format!("Drive {n} on the cable");
                                let (_, ticked) = tick(ui, spec.present, "on the cable", &cable);
                                if let Some(on) = ticked {
                                    self.model.set(Edit::DrivePresent(n, on));
                                }
                                if ticked.unwrap_or(spec.present) {
                                    let name = format!("Drive {n} tracks");
                                    let (r, picked) = enum_combo(
                                        ui,
                                        ("tracks", n),
                                        spec.tracks,
                                        TRACK_CHOICES,
                                        track_label,
                                        &name,
                                    );
                                    r.on_hover_text(
                                        "how far the head can seek. A 40-track disk in a \
                                     35-track drive genuinely cannot read its outer \
                                     tracks, exactly as it could not in 1979.",
                                    );
                                    if let Some(tracks) = picked {
                                        self.model.set(Edit::DriveTracks(n, tracks));
                                    }
                                }
                            })
                            .response
                        },
                    );
                }
            });
        }

        self.settings_warnings_about(ui, |f| matches!(f, Field::Controller | Field::Drive(_)));
    }
}
