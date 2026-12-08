//! `trs80 doctor`: what this computer gives the emulator, in one read-only report.
//!
//! "Which settings file is this using? Which downloader? Can the chat keep a key?" had no
//! single answer. The probes existed, but each ran only inside the feature that needed it.
//! The front end gathers [`Facts`] and [`report`] lays them out. Nothing in here touches the
//! network or writes a file.

use std::path::{Path, PathBuf};

/// What the report says, gathered by the front end.
pub struct Facts<'a> {
    /// What `--version` says.
    pub version: &'a str,
    /// The settings file in use: `Ok(None)` for none, `Err` naming the file and why it could
    /// not be read.
    pub settings: Result<Option<PathBuf>, (PathBuf, String)>,
    /// Where settings would be saved.
    pub save_to: Option<PathBuf>,
    /// The disk image search path, first first.
    pub disk_dirs: &'a [PathBuf],
    /// The media search path.
    pub media_dirs: &'a [PathBuf],
    /// The user's own folder, for skills, crash reports and confirmations.
    pub user_dir: Option<PathBuf>,
    /// The sound output: what opened, or why nothing did.
    pub sound: Result<String, String>,
    /// Where the system ROM comes from.
    pub rom: String,
}

/// The report, one section per question, each under a heading line of its own.
pub fn report(f: &Facts) -> String {
    let mut out = String::from(
        "trs80 doctor: what this computer gives the emulator. Nothing is written or sent.\n",
    );
    let mut section = |heading: &str, lines: Vec<String>| {
        out.push('\n');
        out.push_str(heading);
        out.push('\n');
        for line in lines {
            out.push_str("  ");
            out.push_str(&line);
            out.push('\n');
        }
    };

    section("version", f.version.lines().map(str::to_string).collect());

    let mut settings = match &f.settings {
        Ok(Some(path)) => vec![format!("{}, read without a problem", path.display())],
        Ok(None) => vec!["none in use".to_string()],
        Err((path, why)) => vec![
            format!(
                "{} could not be read, so a run passes it over",
                path.display()
            ),
            format!("why: {why}"),
        ],
    };
    if let Some(to) = &f.save_to {
        settings.push(format!("saved to {}", to.display()));
    }
    section("settings", settings);

    let mut folders = Vec::new();
    folders.extend(search("disks", f.disk_dirs));
    folders.extend(search("media", f.media_dirs));
    folders.push(match &f.user_dir {
        Some(dir) => format!("your own folder: {} ({})", dir.display(), there(dir)),
        None => "your own folder: none (no home directory was found)".to_string(),
    });
    section("folders", folders);

    section(
        "downloads",
        vec![match crate::fetch::downloader() {
            Some(d) => format!("{}, for the RetroStore and the skills", d.name()),
            None => {
                "none of curl, wget or PowerShell was found: nothing can be downloaded".to_string()
            }
        }],
    );

    section(
        "keys",
        vec![match crate::keychain::Keychain::system() {
            Some(k) => format!(
                "{}, where the chat keeps a provider's key",
                k.store().name()
            ),
            None => "no keyring was found: the chat cannot keep a key (on Linux, install \
                     secret-tool)"
                .to_string(),
        }],
    );

    section(
        "sound",
        vec![match &f.sound {
            Ok(what) => what.clone(),
            Err(why) => why.clone(),
        }],
    );

    section("ROM", vec![f.rom.clone()]);
    out
}

/// A search path, one folder a line, saying whether each is there.
fn search(what: &str, dirs: &[PathBuf]) -> Vec<String> {
    if dirs.is_empty() {
        return vec![format!("{what}: no folder to look in")];
    }
    dirs.iter()
        .map(|d| format!("{what}: {} ({})", d.display(), there(d)))
        .collect()
}

fn there(dir: &Path) -> &'static str {
    if dir.is_dir() {
        "there"
    } else {
        "not there"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A settings file that does not read is named with why, and a missing folder is said to
    /// be missing rather than listed as though it were usable.
    #[test]
    fn the_report_names_what_is_wrong() {
        let disks = [PathBuf::from("/nowhere/disks")];
        let text = report(&Facts {
            version: "0.1.0\ncommit abc",
            settings: Err((PathBuf::from("/x/trs80.toml"), "not valid TOML".into())),
            save_to: None,
            disk_dirs: &disks,
            media_dirs: &[],
            user_dir: None,
            sound: Err("built without sound".into()),
            rom: "built in: Level II BASIC v1.3".into(),
        });
        assert!(
            text.contains("\nversion\n  0.1.0\n  commit abc\n"),
            "{text}"
        );
        assert!(text.contains("/x/trs80.toml could not be read"), "{text}");
        assert!(text.contains("why: not valid TOML"), "{text}");
        assert!(text.contains("disks: /nowhere/disks (not there)"), "{text}");
        assert!(text.contains("media: no folder to look in"), "{text}");
        assert!(
            text.contains("\nROM\n  built in: Level II BASIC v1.3\n"),
            "{text}"
        );
    }
}
