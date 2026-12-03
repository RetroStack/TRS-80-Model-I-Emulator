//! The Storage tab's Printer group: what the machine printed, to read, save and clear.
//!
//! The Machine tab has offered a printer set to capture for as long as it has had a printer
//! at all, and nothing in the window read a byte of what it captured: LPRINT output went into
//! the event queue, and from there nowhere. The host keeps it now (`trs80_host::printer`), and
//! this is where a person reads it.

use crate::settings::model::Printer;
use crate::App;
use trs80_host::MachineView;

/// How much of the printout the group shows. The host keeps up to a megabyte, and a label
/// that size laid out on every frame would stall the window; Save writes all of it.
const SHOWN: usize = 32 * 1024;

/// The printout as last read from the machine thread, and the count it was read at. Read
/// again only when the view's count moves: the tab redraws every frame and the printout is
/// behind the mailbox.
#[derive(Default)]
pub(crate) struct Printout {
    text: String,
    cut: bool,
    seen: Option<(usize, u64)>,
}

impl App {
    pub(crate) fn printer_panel(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        ui.heading("Printer");
        match Printer::of(&view.config) {
            Printer::None => {
                ui.label(
                    "no printer card: fit the printer port on the Machine tab, set it to \
                     capture, and what the machine prints appears here",
                );
                return;
            }
            Printer::Fitted => {
                ui.label(
                    "the port is fitted but nothing is listening, so LPRINT waits for ever: \
                     set the printer to capture on the Machine tab, and what the machine \
                     prints appears here",
                );
                return;
            }
            Printer::Capturing => {}
        }

        let now = (view.printer.held, view.printer.dropped);
        if self.printout.seen != Some(now) {
            let text = self.session.with(|c| c.printer.text());
            let cut = text.len() > SHOWN;
            self.printout.text = if cut {
                let mut from = text.len() - SHOWN;
                while !text.is_char_boundary(from) {
                    from += 1;
                }
                text[from..].to_string()
            } else {
                text
            };
            self.printout.cut = cut;
            self.printout.seen = Some(now);
        }

        let (held, dropped) = now;
        let mut count = match held {
            0 => "nothing printed yet".to_string(),
            1 => "1 byte printed".to_string(),
            n => format!("{n} bytes printed"),
        };
        if dropped > 0 {
            count.push_str(&format!(", and {dropped} before them no longer kept"));
        }
        if self.printout.cut {
            count.push_str(" · showing the end; Save writes all of it");
        }
        ui.label(count);
        if !self.printout.text.is_empty() {
            egui::ScrollArea::vertical()
                .id_salt("printout")
                .max_height(180.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(&self.printout.text).monospace());
                });
        }

        ui.horizontal(|ui| {
            let any = held > 0;
            if ui
                .add_enabled(any, egui::Button::new("Save…"))
                .on_hover_text("write the printout to a text file")
                .clicked()
            {
                if let Some(path) =
                    App::browse_new("Save the printout", "Text", &["txt"], "printout.txt")
                {
                    let to = path.clone();
                    match self.session.with(move |c| c.printer.save(&to)) {
                        Ok(n) => self.say(format!("wrote {n} printed bytes to {}", path.display())),
                        Err(e) => self.fail(e.to_string()),
                    }
                }
            }
            if ui
                .add_enabled(any, egui::Button::new("Clear"))
                .on_hover_text("throw the printout away, as tearing off the paper does")
                .clicked()
            {
                self.session.with(|c| c.printer.clear());
                self.printout = Printout::default();
                self.say("printout cleared");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::testkit;
    use trs80_core::{MachineConfig, MachineEvent, PrinterConfig};
    use trs80_host::{RunRequest, Speed};

    /// What a program prints can be read in the window. The Machine tab offered a printer
    /// set to capture, and nothing here read a byte of it: LPRINT output vanished while the
    /// printer lamp burned as though it had gone somewhere.
    #[test]
    fn the_storage_tab_shows_what_was_printed() {
        let config = MachineConfig {
            printer: PrinterConfig::Capture,
            ..MachineConfig::ei_32k()
        };
        let mut app = testkit::app(config, Speed::Paused);
        // 7D00  LD HL,7D10 / LD A,(HL) / OR A / JR Z,7D0E / LD (37E8h),A / INC HL / JR 7D03
        // 7D0E  HALT        7D10  "HI", CR, 0
        app.session.with(|c| {
            c.machine.write_bytes(
                0x7D00,
                &[
                    0x21, 0x10, 0x7D, 0x7E, 0xB7, 0x28, 0x06, 0x32, 0xE8, 0x37, 0x23, 0x18, 0xF6,
                    0x00, 0x76, 0x00, b'H', b'I', 0x0D, 0x00,
                ],
            );
            c.machine.cpu.pc = 0x7D00;
        });
        app.session.run(RunRequest::for_cycles(50_000)).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        let view = (**app.session.view()).clone();

        let said = {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(700.0, 500.0))
                .build_ui(|ui| app.printer_panel(ui, &view));
            harness.run();
            testkit::text(&harness, testkit::any)
        };
        assert!(said.contains("HI"), "{said}");
        assert!(said.contains("3 bytes"), "{said}");
        // Kept for the window without being taken from anyone else: the agent's events read
        // still sees the bytes.
        let events = app.session.take_events();
        assert!(
            events.contains(&MachineEvent::PrinterByte(b'H')),
            "{events:?}"
        );
        app.session.shutdown();
    }

    /// With no printer to capture, the group says where to fit one rather than showing an
    /// empty page.
    #[test]
    fn without_a_capturing_printer_it_says_where_to_fit_one() {
        let mut app = testkit::app(MachineConfig::base_16k(), Speed::Paused);
        let view = (**app.session.view()).clone();
        let said = {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(700.0, 500.0))
                .build_ui(|ui| app.printer_panel(ui, &view));
            harness.run();
            testkit::text(&harness, testkit::any)
        };
        assert!(said.contains("Machine tab"), "{said}");
        app.session.shutdown();
    }
}
