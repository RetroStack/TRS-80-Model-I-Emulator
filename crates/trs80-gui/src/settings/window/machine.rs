//! The Machine tab: what the machine is, in three parts: Model, Expansion and Drives.

use super::*;
// The form kit's section, which takes the place of the old heading-and-grid one here.
use crate::form::{section, switch};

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
        match self.parts.of(Tab::Machine) {
            Some(Part::Expansion) => self.settings_expansion_part(ui),
            Some(Part::Drives) => self.settings_drives_part(ui),
            _ => self.settings_model_part(ui),
        }
    }

    /// What the machine starts from, how much RAM it has, the keyboard modification, and what
    /// RAM holds at power-on.
    pub(super) fn settings_model_part(&mut self, ui: &mut egui::Ui) {
        let focus = crate::Focus::Takes;
        section(ui, Some("The Machine"), None, focus, |rows| {
            rows.staged(
                "Start From",
                self.model.differs(Field::Preset),
                Some(
                    "A machine: how much RAM and what is on the bus. Modifications like the \
                     lowercase mod are kept.",
                ),
                |ui, _| {
                    let current = self
                        .model
                        .matched_preset()
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| match self.model.diverged_from() {
                            Some(from) => format!("{from} + changes"),
                            None => String::from("Custom"),
                        });
                    // `from_id_salt`, not `from_label`: `from_label` derives the widget id from
                    // the label text, so two combos with the same label would share an id and
                    // open together.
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
                    crate::named(&picked, "Start From", &shown);
                    picked
                },
            );
            rows.staged(
                "RAM",
                self.model.differs(Field::Ram),
                Some("Everything above 0x7FFF is on the Expansion Interface bus."),
                |ui, _| {
                    let now = self.model.config().ram;
                    let name = |r: RamSize| r.name().to_string();
                    let (r, picked) = enum_combo(ui, "ram", now, RamSize::ALL, name, "RAM");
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
            let name = "Lowercase Modification";
            rows.staged(
                name,
                self.model.differs(Field::Lowercase),
                Some(&lowercase),
                |ui, _| {
                    let mut on = self.model.config().lowercase_mod;
                    let r = switch(ui, &mut on, name, focus);
                    if r.changed() {
                        self.model.set(Edit::Lowercase(on));
                    }
                    r
                },
            );
        });

        section(ui, Some("Memory at Power-On"), None, focus, |rows| {
            let now = self.model.config().ram_fill;
            rows.staged(
                "RAM at Power-On",
                self.model.differs(Field::RamFill),
                Some(
                    "Random is what a real machine holds at power-on, and what a program that \
                     reads uninitialised memory will trip over.",
                ),
                |ui, _| {
                    #[derive(Clone, Copy, PartialEq)]
                    enum Fill {
                        Zero,
                        Byte,
                        Random,
                    }
                    let mut fill = match now {
                        RamFill::Zero => Fill::Zero,
                        RamFill::Pattern(_) => Fill::Byte,
                        RamFill::Random { .. } => Fill::Random,
                    };
                    let choices = [
                        (Fill::Zero, "Zeroed"),
                        (Fill::Byte, "One Byte Throughout"),
                        (Fill::Random, "Random"),
                    ];
                    if crate::form::segmented(ui, &mut fill, &choices, focus) {
                        // A byte or a seed already chosen is kept when its choice is picked
                        // again: a machine loaded with seed 42 was set back to 1.
                        self.model.set(Edit::RamFill(match fill {
                            Fill::Zero => RamFill::Zero,
                            Fill::Byte => RamFill::Pattern(0xE5),
                            Fill::Random => RamFill::Random { seed: 1 },
                        }));
                    }
                },
            );
            match now {
                RamFill::Pattern(byte) => {
                    rows.row("Fill Byte", None, |ui, said| {
                        let mut v = byte as u32;
                        let drag = egui::DragValue::new(&mut v)
                            .range(0..=255)
                            .hexadecimal(2, false, true);
                        let r = ui.add(drag).labelled_by(said.id);
                        if r.changed() {
                            self.model.set(Edit::RamFill(RamFill::Pattern(v as u8)));
                        }
                    });
                }
                RamFill::Random { seed } => {
                    let about = "The same seed fills RAM the same way at every power-on.";
                    rows.row("Random Seed", Some(about), |ui, said| {
                        let mut v = seed;
                        let r = ui.add(egui::DragValue::new(&mut v)).labelled_by(said.id);
                        if r.changed() {
                            self.model.set(Edit::RamFill(RamFill::Random { seed: v }));
                        }
                    });
                }
                RamFill::Zero => {}
            }
        });
    }

    /// The Expansion Interface and the cards on it, and what is wrong with them.
    pub(super) fn settings_expansion_part(&mut self, ui: &mut egui::Ui) {
        let focus = crate::Focus::Takes;
        // Every card stays visible and enabled with the interface switched off, because
        // switching one on fits the interface for you — which is the route the disk panel's
        // own help text sends a newcomer down. Hiding them would close it.
        // No heading: the part's name says what this is, and its first row's name again.
        section(ui, None, None, focus, |rows| {
            let carries = format!("{} all live on it.", trs80_core::config::EI_CARRIES);
            let name = "Expansion Interface";
            rows.staged(
                name,
                self.model.differs(Field::Ei),
                Some(&carries),
                |ui, _| {
                    let mut on = self.model.config().has_ei();
                    let r = switch(ui, &mut on, name, focus);
                    if r.changed() {
                        self.model.set(Edit::Ei(on));
                    }
                    r
                },
            );
            let name = "Real-Time Clock";
            rows.staged(
                name,
                self.model.differs(Field::Rtc),
                Some(
                    "A 40 Hz interrupt. Without it, and without the floppy controller, the Z80's \
                     INT line has no source at all.",
                ),
                |ui, _| {
                    let mut on = self.model.config().ei.is_some_and(|e| e.rtc);
                    let r = switch(ui, &mut on, name, focus);
                    if r.changed() {
                        self.model.set(Edit::Rtc(on));
                    }
                    r
                },
            );
            let printers = [Printer::None, Printer::Fitted, Printer::Capturing];
            let about = printers.map(|p| p.describe()).join("; ");
            let about = format!("{about}. What it printed is on the Storage pane.");
            rows.staged(
                "Parallel Printer",
                self.model.differs(Field::Printer),
                Some(&about),
                |ui, _| {
                    let now = self.model.printer();
                    let mut picked = now;
                    let choices = [
                        (Printer::None, "None"),
                        (Printer::Fitted, "Fitted"),
                        (Printer::Capturing, "Capturing"),
                    ];
                    if crate::form::segmented(ui, &mut picked, &choices, focus) {
                        self.model.set(Edit::Printer(picked));
                    }
                },
            );
            // Fitting the card here only fits the card. What it is plugged into is on the
            // Storage pane, which changes it without a restart.
            let name = "RS-232 Card";
            rows.staged(
                name,
                self.model.differs(Field::Rs232),
                Some(
                    "The card itself, on ports E8–EB. What is on the other end is chosen on the \
                     Storage pane, or with --serial on the command line.",
                ),
                |ui, _| {
                    let mut on = self.model.config().ei.is_some_and(|e| e.rs232);
                    let r = switch(ui, &mut on, name, focus);
                    if r.changed() {
                        self.model.set(Edit::Rs232(on));
                    }
                    r
                },
            );
        });
        self.settings_warnings_about(ui, |f| f == Field::Ei);
    }

    /// The floppy controller, its doubler and its drives.
    pub(super) fn settings_drives_part(&mut self, ui: &mut egui::Ui) {
        let focus = crate::Focus::Takes;
        let fitted = self.model.disk().fitted;
        let footer = (!fitted).then_some("The drives are chosen here once a controller is fitted.");
        section(ui, None, footer, focus, |rows| {
            let name = "Floppy Controller";
            rows.staged(
                name,
                self.model.differs(Field::Controller),
                None,
                |ui, _| {
                    let mut on = fitted;
                    let r = switch(ui, &mut on, name, focus);
                    if r.changed() {
                        self.model.set(Edit::Controller(on));
                    }
                    r
                },
            );
            if fitted {
                rows.staged(
                    "Doubler",
                    self.model.differs(Field::Doubler),
                    Some("Double density, and the only route to side 1."),
                    |ui, _| {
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

        if fitted {
            let footer = "How far each drive's head can seek. A 40-track disk in a 35-track \
                          drive cannot read its outer tracks, exactly as it could not in 1979.";
            section(ui, Some("Drives"), Some(footer), focus, |rows| {
                // Four switches, not a count. The slider this replaces could not express
                // drives 0 and 2 — a perfectly legal cable — and touching it silently moved a
                // disk off drive 2 onto a drive that no longer existed.
                for n in 0..4 {
                    let title = format!("Drive {n}");
                    rows.staged(
                        &title,
                        self.model.differs(Field::Drive(n)),
                        None,
                        |ui, _| {
                            let spec = self.model.disk().drives[n];
                            let mut present = spec.present;
                            if switch(ui, &mut present, &title, focus).changed() {
                                self.model.set(Edit::DrivePresent(n, present));
                            }
                            if present {
                                let name = format!("Drive {n} tracks");
                                let (_, picked) = enum_combo(
                                    ui,
                                    ("tracks", n),
                                    spec.tracks,
                                    TRACK_CHOICES,
                                    track_label,
                                    &name,
                                );
                                if let Some(tracks) = picked {
                                    self.model.set(Edit::DriveTracks(n, tracks));
                                }
                            }
                        },
                    );
                }
            });
        }
        self.settings_warnings_about(ui, |f| matches!(f, Field::Controller | Field::Drive(_)));
    }
}
