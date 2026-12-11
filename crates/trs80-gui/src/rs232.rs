//! The Storage pane's RS-232 group: what the card is plugged into, plugging it into something
//! else, and what went each way.
//!
//! The Machine tab could fit the card, and nothing in the window could say what was on the
//! other end: that came from `--serial` alone, so a saved machine's card came back plugged
//! into nothing. The host has had the endpoint, the transcript and a way to save it all
//! along; this is where a person reaches them.

use crate::App;
use std::sync::mpsc;
use trs80_host::{Endpoint, EndpointKind, MachineView, SerialView};

/// How much of each direction the group shows. The host keeps up to a megabyte of each, and
/// a label that size laid out every frame would stall the window; Save writes all of it.
const SHOWN: usize = 16 * 1024;

/// The group's state: what is typed, what was last read, and a dial in progress.
#[derive(Default)]
pub(crate) struct Line {
    /// The endpoint as typed.
    typed: String,
    /// What the card is plugged into, in words, as last read.
    plugged: String,
    /// The end of what the machine sent, and of what came back, as last read.
    sent: String,
    got: String,
    /// The view's counts when that was read. Read again only when they move: the tab
    /// redraws every frame and the bytes are behind the mailbox.
    seen: Option<SerialView>,
    /// A `tcp:` endpoint being dialled off the window's thread, and how it was spelled.
    dialling: Option<(String, mpsc::Receiver<Result<Endpoint, String>>)>,
}

/// The end of `bytes`, as text: a carriage return is the machine's new line, and anything
/// else that is not printable is a dot, so a binary protocol cannot garble the group.
fn shown(bytes: &[u8]) -> String {
    let from = bytes.len().saturating_sub(SHOWN);
    bytes[from..]
        .iter()
        .map(|&b| match b {
            b'\r' | b'\n' => '\n',
            b'\t' => '\t',
            0x20..=0x7E => b as char,
            _ => '·',
        })
        .collect()
}

fn count(n: u64) -> String {
    match n {
        1 => "1 byte".to_string(),
        n => format!("{n} bytes"),
    }
}

impl App {
    pub(crate) fn rs232_panel(&mut self, ui: &mut egui::Ui, view: &MachineView) {
        if !view.config.ei.is_some_and(|e| e.rs232) {
            ui.label(
                "no RS-232 card: tick \"RS-232 card\" on the Machine tab, then Apply and \
                 restart, and what it is plugged into is chosen here",
            );
            return;
        }
        if self.rs232.seen != Some(view.serial) {
            let (plugged, sent, got) = self.session.with(|c| {
                (
                    c.serial.endpoint().describe(),
                    shown(c.serial.transcript()),
                    shown(c.serial.received()),
                )
            });
            self.rs232.plugged = plugged;
            self.rs232.sent = sent;
            self.rs232.got = got;
            self.rs232.seen = Some(view.serial);
        }

        ui.label(format!("plugged into {}", self.rs232.plugged));
        let dialling = self.rs232.dialling.is_some();
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.rs232.typed)
                    .desired_width(240.0)
                    .hint_text("loopback, tcp:HOST:PORT or listen:PORT"),
            );
            let spec = self.rs232.typed.trim().to_string();
            let caption = if dialling { "Connecting…" } else { "Connect" };
            if ui
                .add_enabled(
                    !dialling && !spec.is_empty(),
                    crate::widgets::click(caption),
                )
                .on_hover_text(
                    "plug the card into this: loopback ties what it sends back to what it \
                     receives, tcp: dials out, listen: waits for a caller on this computer",
                )
                .clicked()
            {
                self.rs232_connect(&spec);
            }
            if ui
                .add_enabled(
                    !dialling && view.serial.endpoint != EndpointKind::None,
                    crate::widgets::click("Unplug"),
                )
                .on_hover_text("leave the card with nothing on the other end")
                .clicked()
            {
                self.rs232_connect("none");
            }
        });

        let SerialView { sent, received, .. } = view.serial;
        ui.label(format!(
            "{} sent · {} received",
            count(sent),
            count(received)
        ));
        for (what, text, id) in [
            ("sent", &self.rs232.sent, "rs232-sent"),
            ("received", &self.rs232.got, "rs232-got"),
        ] {
            if text.is_empty() {
                continue;
            }
            ui.small(what);
            egui::ScrollArea::vertical()
                .id_salt(id)
                .max_height(120.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(text).monospace());
                });
        }
        if ui
            .add_enabled(sent > 0, crate::widgets::click("Save transcript…"))
            .on_hover_text("write everything the machine sent to a file")
            .clicked()
        {
            if let Some(path) = crate::widgets::save_file(
                "Save the RS-232 transcript",
                "Text",
                &["txt"],
                "serial.txt",
                None,
            ) {
                self.rs232_save(&path);
            }
        }
    }

    /// Plug the card into `spec`. A `tcp:` endpoint is dialled off this thread, because a
    /// host that does not answer holds a connect for as long as the system allows, and the
    /// window would stop drawing for that long; [`App::rs232_settle`] plugs it in when it
    /// answers.
    pub(crate) fn rs232_connect(&mut self, spec: &str) {
        let spec = spec.trim().to_string();
        if spec.starts_with("tcp:") {
            let (tx, rx) = mpsc::channel();
            let dial = spec.clone();
            std::thread::spawn(move || {
                let _ = tx.send(Endpoint::parse(&dial).map_err(|e| e.to_string()));
            });
            self.rs232.dialling = Some((spec, rx));
            return;
        }
        let to = spec.clone();
        let done = self.session.with(move |c| {
            c.serial
                .connect(&to)
                .map(|()| c.serial.endpoint().kind())
                .map_err(|e| e.to_string())
        });
        self.rs232_plugged(&spec, done);
    }

    /// Plug in a dialled endpoint once it has answered. Called every frame, so a dial ends
    /// whichever tab is showing.
    pub(crate) fn rs232_settle(&mut self) {
        let Some((spec, rx)) = &self.rs232.dialling else {
            return;
        };
        let answer = match rx.try_recv() {
            Ok(answer) => answer,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(format!("dialling {spec} ended without an answer"))
            }
        };
        let spec = spec.clone();
        self.rs232.dialling = None;
        let done = answer.map(|endpoint| {
            let to = spec.clone();
            self.session.with(move |c| {
                c.serial.plug(endpoint, &to);
                c.serial.endpoint().kind()
            })
        });
        self.rs232_plugged(&spec, done);
    }

    fn rs232_plugged(&mut self, spec: &str, done: Result<EndpointKind, String>) {
        self.rs232.seen = None;
        match done {
            Ok(EndpointKind::None) => self.say("RS-232 card unplugged"),
            Ok(_) => self.say(format!("RS-232 card plugged into {spec}")),
            Err(e) => self.fail(e),
        }
    }

    /// Write the transcript, and say how that went.
    pub(crate) fn rs232_save(&mut self, path: &std::path::Path) {
        let to = path.to_path_buf();
        match self.session.with(move |c| c.serial.save(&to)) {
            Ok(n) => self.say(format!(
                "wrote {} of transcript to {}",
                count(n as u64),
                path.display()
            )),
            Err(e) => self.fail(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::lamps::{self, Level, Which};
    use crate::testkit;
    use trs80_core::serial::{format, status};
    use trs80_core::{EiConfig, MachineConfig};
    use trs80_host::{EndpointKind, RunRequest, Speed};

    /// The card can be plugged in from the window, and what it sent read and saved there.
    /// It came from `--serial` alone, and the lamp could never say the card was carrying
    /// anything.
    #[test]
    fn the_storage_tab_plugs_the_card_in_and_keeps_what_it_sent() {
        let config = MachineConfig {
            ei: Some(EiConfig {
                rs232: true,
                ..EiConfig::default()
            }),
            ..MachineConfig::ei_48k()
        };
        let mut app = testkit::app(config, Speed::Paused);
        app.rs232_connect("loopback");
        assert!(testkit::said(&app).contains("plugged into loopback"));

        // 7D00  LD A,EEh / OUT (E9h),A / LD A,fmt / OUT (EAh),A / LD HL,7D20
        // 7D0B  LD A,(HL) / OR A / JR Z,7D1D / LD B,A
        // 7D10  IN A,(EAh) / AND tbe / JR Z,7D10 / LD A,B / OUT (EBh),A / INC HL / JR 7D0B
        // 7D1C  NOP   7D1D  HALT   7D20  "HI", 0
        let fmt = format::WORD_LEN | format::PARITY_INHIBIT;
        let tbe = status::TX_BUFFER_EMPTY;
        app.session.with(move |c| {
            c.machine.write_bytes(
                0x7D00,
                &[
                    0x3E, 0xEE, 0xD3, 0xE9, 0x3E, fmt, 0xD3, 0xEA, 0x21, 0x20, 0x7D, 0x7E, 0xB7,
                    0x28, 0x0E, 0x47, 0xDB, 0xEA, 0xE6, tbe, 0x28, 0xFA, 0x78, 0xD3, 0xEB, 0x23,
                    0x18, 0xEF, 0x00, 0x76, 0x00, 0x00, b'H', b'I', 0x00,
                ],
            );
            c.machine.cpu.pc = 0x7D00;
        });
        app.session.run(RunRequest::for_cycles(400_000)).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        let view = (**app.session.view()).clone();
        assert_eq!(view.serial.endpoint, EndpointKind::Loopback);
        assert_eq!(view.serial.sent, 2);
        assert_eq!(
            lamps::level(
                Which::Rs232,
                &view.config,
                &view.disk,
                &view.cassette,
                &view.serial
            ),
            Level::Live,
            "a card plugged into something is carrying it"
        );

        let said = {
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(700.0, 500.0))
                .build_ui(|ui| app.rs232_panel(ui, &view));
            harness.run();
            testkit::text(&harness, testkit::any)
        };
        assert!(said.contains("loopback plug"), "{said}");
        assert!(said.contains("HI"), "{said}");
        assert!(said.contains("2 bytes sent"), "{said}");

        let scratch = testkit::Scratch::new("rs232");
        let path = scratch.0.join("serial.txt");
        app.rs232_save(&path);
        assert_eq!(std::fs::read(&path).unwrap(), b"HI");
        assert!(testkit::said(&app).contains("wrote 2 bytes"));
        app.session.shutdown();
    }

    /// A spelling that is not an endpoint is said, and changes nothing.
    #[test]
    fn a_spelling_that_is_not_an_endpoint_is_refused() {
        let config = MachineConfig {
            ei: Some(EiConfig {
                rs232: true,
                ..EiConfig::default()
            }),
            ..MachineConfig::ei_48k()
        };
        let mut app = testkit::app(config, Speed::Paused);
        app.rs232_connect("modem");
        assert!(testkit::said(&app).contains("unknown serial endpoint"));
        assert_eq!(
            app.session.with(|c| c.serial.spec().map(str::to_string)),
            None
        );
        app.session.shutdown();
    }
}
