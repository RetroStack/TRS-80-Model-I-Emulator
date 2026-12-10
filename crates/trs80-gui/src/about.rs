//! Which build this is, where to say something is wrong, and what to paste when saying it.
//!
//! The window carried no version at all: the title is the fixed "TRS-80 Model I", and
//! nothing in it said which build it was, where to report a problem, or which ROM it was
//! running. The pieces are functions rather than a panel, so the General tab's About group
//! only calls them and a later About window or Help menu can call them too.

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

    /// The General tab's About group.
    pub(crate) fn about_group(&mut self, ui: &mut egui::Ui) {
        for line in about_lines(self.version) {
            ui.label(line);
        }
        ui.horizontal(|ui| {
            ui.label("Report a problem at");
            ui.hyperlink(REPORT_AT);
        });
        if ui
            .button("Copy diagnostics")
            .on_hover_text(
                "the build, this computer, the machine, its ROM and its state, to paste into a \
                 report. Never a key, a token or anything said to the chat",
            )
            .clicked()
        {
            let text = self.diagnostics();
            ui.ctx().copy_text(text);
            self.say("diagnostics copied, to paste into a report");
        }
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
}
