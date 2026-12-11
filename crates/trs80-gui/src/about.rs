//! Which build this is, where to say something is wrong, and what to paste when saying it.
//!
//! The window carried no version at all: the title is the fixed "TRS-80 Model I", and
//! nothing in it said which build it was, where to report a problem, or which ROM it was
//! running. The pieces are functions rather than a panel: the About panel, the Help menu's Copy
//! Diagnostics and the Licences window call them.
//!
//! About is the system's own panel on macOS, filled from [`about_text`], and a small window of
//! its own on Windows and Linux with the same lines. Licences shows the project's licence and
//! `NOTICE.md`, compiled in, so they travel with every binary.

use crate::App;
use trs80_core::MachineConfig;

/// Where a problem is reported.
pub(crate) const REPORT_AT: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/issues");

/// Who this is and which build, a line each: the name, then the version lines as the command
/// line's `--version` gives them (version, commit, features and target).
pub(crate) fn about_lines(version: &str) -> Vec<String> {
    let mut lines = vec!["TRS-80 Model I emulator".to_string()];
    lines.extend(version.lines().map(str::to_string));
    lines
}

/// The system ROM, named by where it came from and the start of its SHA-256, so two people
/// can tell whether they run the same one without passing the image around.
pub(crate) fn rom_line(source: &str, system: &[u8]) -> String {
    let digest = trs80_core::sha256::hex(system);
    format!(
        "{source}, {} bytes, sha256 {}…",
        system.len(),
        &digest[..digest.len().min(16)]
    )
}

/// What "Copy diagnostics" puts on the clipboard: the build, this computer as `trs80 doctor`
/// reports it, the machine, the ROM and the machine's state. Never a key, a token or a
/// prompt: nothing here reads the keychain or the chat.
pub(crate) fn diagnostics(
    version: &str,
    doctor: &str,
    machine: &MachineConfig,
    rom: &str,
    state: &str,
) -> String {
    let mut out = String::new();
    let mut section = |heading: &str, body: &str| {
        out.push_str("## ");
        out.push_str(heading);
        out.push('\n');
        out.push_str(body.trim_end());
        out.push_str("\n\n");
    };
    section("build", &about_lines(version).join("\n"));
    section("this computer", doctor);
    section("machine", &format!("{}\n{machine:#?}", machine.describe()));
    section("ROM", rom);
    section("state", state);
    out
}

impl App {
    /// The diagnostics text for this window, gathered now.
    pub(crate) fn diagnostics(&self) -> String {
        let view = self.session.view();
        let disk_dirs = {
            let base = trs80_host::DosLibrary::from_env();
            match self.disk_dir.trim() {
                "" => base,
                dir => base.with_dir(std::path::PathBuf::from(dir)),
            }
        };
        let media = self.library();
        let doctor = trs80_host::doctor::report(&trs80_host::doctor::Facts {
            version: self.version,
            settings: Ok(self.save_to.clone().filter(|p| p.is_file())),
            save_to: self.save_to.clone(),
            disk_dirs: disk_dirs.dirs(),
            media_dirs: media.dirs(),
            user_dir: trs80_host::files::user_dir(),
            sound: Ok(if view.cassette.audio_on {
                "the speaker is on".to_string()
            } else {
                "the speaker is off".to_string()
            }),
            rom: self.rom_source(),
        });
        let rom = rom_line(&self.rom_source(), &self.roms.system);
        let state = match trs80_agent::Agent::new(self.session.clone(), &self.roms) {
            Ok(mut agent) => agent
                .dispatch(trs80_agent::Request::Trs80State(trs80_agent::StateReq {
                    what: Some(vec!["all".into()]),
                    ..Default::default()
                }))
                .map_or_else(|e| format!("could not be read: {e}"), |r| r.to_text()),
            Err(e) => format!("could not be read: {e}"),
        };
        diagnostics(self.version, &doctor, &view.config, &rom, &state)
    }

    /// Where the system ROM came from, as the settings the window started from say.
    fn rom_source(&self) -> String {
        let roms = &self.started.roms;
        match (&roms.system, &roms.system_image) {
            (Some([a, b]), _) => {
                format!("{} and {}: {}", a.display(), b.display(), self.rom_named())
            }
            (None, Some(image)) => format!("{}: {}", image.display(), self.rom_named()),
            (None, None) => "built in: Level II BASIC v1.3".to_string(),
        }
    }

    /// What the system ROM the window started with is, read from its files the first time
    /// it is asked and kept: they are read at startup and do not change until a restart.
    pub(crate) fn rom_named(&self) -> &str {
        self.rom_named.get_or_init(|| {
            let roms = &self.started.roms;
            trs80_host::settings::system_rom_name(
                roms.system
                    .as_ref()
                    .map(|[a, b]| [a.as_path(), b.as_path()]),
                roms.system_image.as_deref(),
            )
        })
    }
}

/// The project's licence, as the repository holds it.
const LICENSE: &str = include_str!("../../../LICENSE");
/// What the repository and every binary carry that is not the project's work.
const NOTICE: &str = include_str!("../../../NOTICE.md");

/// What the About panel and window say.
pub(crate) struct AboutText {
    pub(crate) name: &'static str,
    /// The version, with the commit as build metadata when the build knows it.
    pub(crate) version: String,
    /// The rest of `--version`'s lines: the commit, the features, and the system and processor.
    pub(crate) build: Vec<String>,
    /// The copyright lines: the project's, its licence, and the ROM inside.
    pub(crate) copyright: Vec<String>,
    pub(crate) report: &'static str,
}

/// The About text for a build whose `--version` reads `version`. Nothing in it is read from
/// this computer: no folder, no setting, no key.
pub(crate) fn about_text(version: &str) -> AboutText {
    let copyright = LICENSE
        .lines()
        .find_map(|l| l.strip_prefix("Copyright (c) "))
        .map_or_else(|| "RetroStack".to_string(), |who| format!("© {who}"));
    AboutText {
        name: "TRS-80 Model I",
        version: trs80_host::diag::version(),
        build: version.lines().skip(1).map(str::to_string).collect(),
        copyright: vec![
            copyright,
            "Released under the MIT License".to_string(),
            format!("Includes Level II BASIC v1.3 and six character sets: {ROM_NOTICE}"),
        ],
        report: REPORT_AT,
    }
}

/// How `NOTICE.md` words what every binary carries; a test keeps the two in step.
const ROM_NOTICE: &str = "Radio Shack / Tandy firmware and RetroStack's character sets";

impl App {
    /// The About window, where the system has no About panel of its own.
    pub(crate) fn about_window(&mut self, ctx: &egui::Context) {
        if !self.show_about {
            return;
        }
        let about = about_text(self.version);
        let mut licences = false;
        let mut draw = |ui: &mut egui::Ui| {
            ui.heading(about.name);
            ui.label(&about.version);
            for line in &about.build {
                ui.label(line);
            }
            ui.add_space(8.0);
            for line in &about.copyright {
                ui.small(line);
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label("Report a problem at");
                ui.hyperlink(about.report);
            });
            licences = ui.button("Licences").clicked();
        };
        let id = egui::ViewportId::from_hash_of("trs80-about");
        let builder = egui::ViewportBuilder::default()
            .with_title("About TRS-80")
            .with_inner_size([440.0, 320.0])
            .with_resizable(false);
        ctx.show_viewport_immediate(id, builder, |ctx, class| {
            if class == egui::ViewportClass::Embedded {
                let mut open = true;
                egui::Window::new("About TRS-80")
                    .open(&mut open)
                    .collapsible(false)
                    .show(ctx, |ui| draw(ui));
                self.show_about = open;
            } else {
                egui::CentralPanel::default().show(ctx, |ui| draw(ui));
                if ctx.input(|i| i.viewport().close_requested()) {
                    self.show_about = false;
                }
            }
        });
        self.show_licences |= licences;
    }

    /// The Licences window: the project's licence and `NOTICE.md`, as they are compiled in.
    pub(crate) fn licences_window(&mut self, ctx: &egui::Context) {
        if !self.show_licences {
            return;
        }
        let draw = |ui: &mut egui::Ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (title, text) in [("LICENSE", LICENSE), ("NOTICE.md", NOTICE)] {
                    ui.label(egui::RichText::new(title).strong());
                    ui.label(egui::RichText::new(text).monospace());
                    ui.add_space(12.0);
                }
            });
        };
        let id = egui::ViewportId::from_hash_of("trs80-licences");
        let builder = egui::ViewportBuilder::default()
            .with_title("Licences")
            .with_inner_size([640.0, 520.0]);
        ctx.show_viewport_immediate(id, builder, |ctx, class| {
            if class == egui::ViewportClass::Embedded {
                let mut open = true;
                egui::Window::new("Licences")
                    .open(&mut open)
                    .default_size([640.0, 520.0])
                    .show(ctx, draw);
                self.show_licences = open;
            } else {
                egui::CentralPanel::default().show(ctx, draw);
                if ctx.input(|i| i.viewport().close_requested()) {
                    self.show_licences = false;
                }
            }
        });
    }

    /// Copy Diagnostics: the diagnostics text on the clipboard, to paste into a report.
    pub(crate) fn copy_diagnostics(&mut self, ctx: &egui::Context) {
        ctx.copy_text(self.diagnostics());
        self.say("diagnostics copied, to paste into a report");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit;
    use trs80_host::Speed;

    /// The diagnostics say which build, which machine, which ROM and what state, under a
    /// heading each, so a report carries what a maintainer asks for first.
    #[test]
    fn the_diagnostics_carry_the_build_the_machine_the_rom_and_the_state() {
        let app = testkit::app(MachineConfig::ei_48k(), Speed::Paused);
        let text = app.diagnostics();
        for heading in [
            "## build",
            "## this computer",
            "## machine",
            "## ROM",
            "## state",
        ] {
            assert!(text.contains(heading), "{heading} missing: {text}");
        }
        assert!(text.contains(env!("CARGO_PKG_VERSION")), "{text}");
        assert!(
            text.contains("built in: Level II BASIC v1.3, 12288 bytes, sha256 "),
            "{text}"
        );
        assert!(text.contains("48K"), "{text}");
        app.session.shutdown();
    }

    /// The About text names the build, its commit, features, system and processor, carries the
    /// copyright lines and where to report a problem, and nothing read from this computer.
    #[test]
    fn the_about_text_says_which_build_and_whose_and_nothing_private() {
        let version = "trs80 0.2.0\ncommit 0123456789ab\nfeatures gui, audio\ntarget macos-aarch64";
        let about = about_text(version);
        assert_eq!(about.name, "TRS-80 Model I");
        assert!(about.version.starts_with(env!("CARGO_PKG_VERSION")));
        assert_eq!(
            about.build,
            [
                "commit 0123456789ab",
                "features gui, audio",
                "target macos-aarch64"
            ]
        );
        assert!(
            about.copyright[0].starts_with("© 2026 RetroStack"),
            "{:?}",
            about.copyright
        );
        assert!(about.copyright[1].contains("MIT"));
        assert!(about.copyright[2].contains("Tandy"));
        assert_eq!(about.report, REPORT_AT);
        let all = [
            about.version.clone(),
            about.build.join("\n"),
            about.copyright.join("\n"),
        ]
        .join("\n");
        let private = [
            std::env::var("HOME").ok(),
            trs80_host::files::user_dir().map(|d| d.display().to_string()),
        ];
        for p in private.into_iter().flatten().filter(|p| !p.is_empty()) {
            assert!(!all.contains(&p), "{p} is in the About text");
        }
    }

    /// The copyright line comes from the licence, and the ROM line in the words `NOTICE.md`
    /// uses, so neither can drift from the files it repeats.
    #[test]
    fn the_copyright_lines_repeat_the_licence_and_the_notice() {
        assert!(LICENSE.contains("Copyright (c) 2026 RetroStack"));
        let notice: String = NOTICE.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            notice.contains(ROM_NOTICE),
            "NOTICE.md no longer says {ROM_NOTICE:?}"
        );
    }

    /// The About window, where it is drawn by the window, shows the lines and opens the
    /// Licences, which show the licence and the notice.
    #[test]
    fn the_about_window_opens_the_licences() {
        use egui_kittest::kittest::Queryable;
        let mut app = testkit::app(MachineConfig::base_16k(), Speed::Paused);
        app.show_about = true;
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(900.0, 700.0))
            .build_state(
                |ctx, app: &mut App| {
                    app.about_window(ctx);
                    app.licences_window(ctx);
                },
                app,
            );
        h.run();
        h.get_by_label("TRS-80 Model I");
        h.get_by_label_contains("Released under the MIT License");
        h.get_by_label(REPORT_AT);
        h.get_by_label("Licences").click();
        h.run();
        assert!(h.state().show_licences);
        h.get_by_label_contains("Permission is hereby granted");
        h.get_by_label_contains("Third-party content");
        h.state().session.shutdown();
    }

    /// Each Help item does what it names: the key list opens on Settings' Input tab, Report a
    /// Problem asks for the issues page, Copy Diagnostics copies the diagnostics, and Licences
    /// and About open their windows.
    #[test]
    fn the_help_menu_opens_what_it_names() {
        use crate::commands::Command;
        let app = testkit::app(MachineConfig::base_16k(), Speed::Paused);
        let mut h = egui_kittest::Harness::builder().build_state(
            |ctx, (app, chosen): &mut (App, Option<Command>)| {
                if let Some(command) = chosen.take() {
                    let view = (**app.session.view()).clone();
                    app.run(command, &view, ctx);
                }
            },
            (app, None),
        );
        let mut choose = |command| {
            h.state_mut().1 = Some(command);
            h.step();
            h.output().platform_output.commands.clone()
        };
        choose(Command::KeyboardReference);
        let opened = choose(Command::ReportProblem);
        assert!(
            opened
                .iter()
                .any(|c| matches!(c, egui::OutputCommand::OpenUrl(u) if u.url == REPORT_AT)),
            "{opened:?}"
        );
        let copied = choose(Command::CopyDiagnostics);
        assert!(
            copied
                .iter()
                .any(|c| matches!(c, egui::OutputCommand::CopyText(t) if t.contains("## build"))),
            "{copied:?}"
        );
        choose(Command::Licences);
        choose(Command::About);
        let app = &h.state().0;
        assert!(app.show_settings && app.tab == crate::settings::window::Tab::Input);
        assert!(app.show_licences && app.show_about);
        app.session.shutdown();
    }
}
