//! What the window remembers about itself between launches, apart from the machine: whether the
//! sidebar shows, which of its panes, how wide it is, and which of its sections are folded.
//!
//! It is kept in `window.toml` in the person's own folder ([`files::user_dir`]), never beside
//! `trs80.toml`. That file says what machine to run, and can arrive with a folder of games; this
//! says how one person likes the window, and is theirs alone. `trs80.toml` and its format are not
//! touched by it.
//!
//! A key it does not know is passed over, so a later build's file still reads here. A file it
//! cannot read at all is said once on stderr and the window starts as it would with none.

// The folded sections are kept from the step where the panes' sections fold. `expect` rather
// than `allow`, so the build fails once they are used and this line is due to go.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the panes' foldable sections read and write the folded list"
    )
)]

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use trs80_host::files;

/// The file's name, in the person's own folder.
pub(crate) const FILE: &str = "window.toml";

/// The narrowest and the widest the sidebar can be dragged, and how wide it starts.
pub(crate) const SIDEBAR_MIN: f32 = 300.0;
pub(crate) const SIDEBAR_MAX: f32 = 560.0;
pub(crate) const SIDEBAR_WIDTH: f32 = 330.0;

/// One of the inspector's panes, in the order the switcher shows them.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Pane {
    #[default]
    Media,
    Storage,
    Program,
    Debugger,
}

/// The window's own state, as kept between launches.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct WindowState {
    /// Whether the sidebar shows.
    pub(crate) sidebar: bool,
    /// The pane it shows. A name this build does not know reads as [`Pane::Media`].
    #[serde(deserialize_with = "lenient_pane")]
    pub(crate) pane: Pane,
    /// Its width in points, held between [`SIDEBAR_MIN`] and [`SIDEBAR_MAX`] when read.
    pub(crate) width: f32,
    /// The sections folded shut, each named "pane/section".
    pub(crate) folded: BTreeSet<String>,
}

impl Default for WindowState {
    fn default() -> Self {
        WindowState {
            sidebar: true,
            pane: Pane::Media,
            width: SIDEBAR_WIDTH,
            folded: BTreeSet::new(),
        }
    }
}

/// A pane by name, and Media for a name this build does not know, so a pane a later build adds
/// does not cost the rest of the file.
fn lenient_pane<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Pane, D::Error> {
    let name = String::deserialize(d)?;
    Ok(
        Pane::deserialize(serde::de::value::StrDeserializer::<serde::de::value::Error>::new(&name))
            .unwrap_or_default(),
    )
}

impl WindowState {
    /// Where the file is: in the person's own folder, or nowhere when the system does not say
    /// where that is.
    pub(crate) fn path() -> Option<PathBuf> {
        files::user_dir().map(|dir| dir.join(FILE))
    }

    /// The state kept at `path`, or nothing when there is no file: a first launch, which the
    /// window decides for itself. A file that cannot be read is said on stderr, and reads as the
    /// defaults.
    pub(crate) fn load(path: &Path) -> Option<WindowState> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(e) => {
                trs80_host::diag::warn(format!("reading {}: {e}", path.display()));
                return Some(WindowState::default());
            }
        };
        let mut state = match toml::from_str::<WindowState>(&text) {
            Ok(state) => state,
            Err(e) => {
                trs80_host::diag::warn(format!(
                    "{} is not as this build writes it, so the window starts as it does with \
                     none: {e}",
                    path.display()
                ));
                WindowState::default()
            }
        };
        state.width = if state.width.is_finite() {
            state.width.clamp(SIDEBAR_MIN, SIDEBAR_MAX)
        } else {
            SIDEBAR_WIDTH
        };
        Some(state)
    }

    /// Write the state to `path`, whole or not at all, through [`files::replace`], making the
    /// folder first if it is not there yet.
    pub(crate) fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let text = toml::to_string(self).map_err(std::io::Error::other)?;
        files::replace(path, text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::Scratch;

    fn kept() -> WindowState {
        WindowState {
            sidebar: false,
            pane: Pane::Debugger,
            width: 412.0,
            folded: ["storage/Drive 1".to_owned(), "debugger/Memory".to_owned()].into(),
        }
    }

    /// What is saved is what is read back.
    #[test]
    fn the_state_round_trips() {
        let dir = Scratch::new("window-state");
        let path = dir.0.join(FILE);
        kept().save(&path).unwrap();
        assert_eq!(WindowState::load(&path), Some(kept()));
    }

    /// No file is a first launch, which the window decides for itself, and nothing else is.
    #[test]
    fn no_file_is_a_first_launch() {
        let dir = Scratch::new("window-state");
        assert_eq!(WindowState::load(&dir.0.join(FILE)), None);
        std::fs::write(dir.0.join(FILE), "").unwrap();
        assert_eq!(
            WindowState::load(&dir.0.join(FILE)),
            Some(WindowState::default())
        );
    }

    /// A later build's file reads here: a key this build does not know is passed over, and so is
    /// a pane it does not know, without costing the rest of the file.
    #[test]
    fn keys_and_panes_it_does_not_know_are_passed_over() {
        let dir = Scratch::new("window-state");
        let path = dir.0.join(FILE);
        std::fs::write(
            &path,
            "sidebar = false\npane = \"timeline\"\nwidth = 400.0\nfolded = [\"media/Folder\"]\n\
             accent = \"teal\"\n\n[later]\nanything = 1\n",
        )
        .unwrap();
        let state = WindowState::load(&path).unwrap();
        assert!(!state.sidebar);
        assert_eq!(state.pane, Pane::Media);
        assert_eq!(state.width, 400.0);
        assert!(state.folded.contains("media/Folder"));
    }

    /// A width out of range is brought back into it, and a file that is not TOML at all reads as
    /// the defaults.
    #[test]
    fn a_bad_width_or_a_broken_file_reads_safely() {
        let dir = Scratch::new("window-state");
        let path = dir.0.join(FILE);
        std::fs::write(&path, "width = 9000.0\n").unwrap();
        assert_eq!(WindowState::load(&path).unwrap().width, SIDEBAR_MAX);
        std::fs::write(&path, "width = 10.0\n").unwrap();
        assert_eq!(WindowState::load(&path).unwrap().width, SIDEBAR_MIN);
        std::fs::write(&path, "this is [not toml").unwrap();
        assert_eq!(WindowState::load(&path), Some(WindowState::default()));
    }

    /// Saving goes through `files::replace`: a link planted where the file goes is replaced by
    /// the file, and what it pointed at is left alone.
    #[cfg(unix)]
    #[test]
    fn saving_replaces_a_link_rather_than_writing_through_it() {
        let dir = Scratch::new("window-state");
        let target = dir.0.join("elsewhere.txt");
        std::fs::write(&target, "untouched").unwrap();
        let path = dir.0.join(FILE);
        std::os::unix::fs::symlink(&target, &path).unwrap();
        kept().save(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "untouched");
        assert!(!std::fs::symlink_metadata(&path)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(WindowState::load(&path), Some(kept()));
    }

    /// The file sits in the person's own folder, under its own name.
    #[test]
    fn the_file_is_in_the_persons_own_folder() {
        if let (Some(path), Some(dir)) = (WindowState::path(), files::user_dir()) {
            assert_eq!(path, dir.join("window.toml"));
        }
    }
}
