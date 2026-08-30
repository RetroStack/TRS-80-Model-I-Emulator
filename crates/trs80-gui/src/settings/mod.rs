//! The settings side panel: what machine to build, and what is in it.
//!
//! Split out of `lib.rs` because it was the larger half of a 934-line file and the one
//! most likely to grow — every piece of hardware the emulator learns about wants a row
//! here. Still `impl App`: the panel reads and writes the same pending configuration the
//! window holds, and separating that state is a different change from separating the
//! code that draws it.

pub mod model;
pub mod restart;
pub mod setup;

use crate::keymap::KeyMode;
use crate::{App, WARN};
use eframe::egui;
use trs80_host::{MachineView, Speed};

impl App {
    pub(crate) fn settings_panel(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        // What the machine *is* is set in the setup window, because changing any of it
        // means building a new machine. What the machine is *doing* is here, so it can be
        // watched against the screen rather than through a window sitting over it.
        ui.horizontal(|ui| {
            if ui
                .button("Machine setup…")
                .on_hover_text(
                    "RAM, the Expansion Interface, drives, ROMs — anything that needs a restart",
                )
                .clicked()
            {
                self.show_setup = true;
            }
            let pending = self.model.changes().len();
            if pending > 0 {
                ui.colored_label(WARN, format!("● {pending}"))
                    .on_hover_text("changes waiting for a restart");
            }
        });
        ui.small(self.model.config().describe());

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
