//! One name for each thing, on every front end: the desktop window, the Android app and the iOS
//! app call it by the same words, ignoring case, and none of them still says a name that was
//! retired. The three were written apart, and drifted: Setup and Settings, Continue and Resume,
//! Scanlines and Scanline Gaps.
//!
//! What each draws: the desktop's menus, Settings' tabs and the sidebar's panes, as their
//! snapshots hold them; Android's string resources; iOS's string catalogue.

use std::path::Path;

/// What all three call by these names.
const SHARED: &[&str] = &[
    // The windows, pages and panes.
    "Settings",
    "General",
    "Machine",
    "Display",
    "Chat",
    "About",
    "Licences",
    "Media",
    "Storage",
    "Debugger",
    "Assembler",
    "Library",
    "RetroStore",
    // The commands.
    "Pause",
    "Resume",
    "Reset",
    "Power Cycle",
    "Save State",
    "Load State",
    "Write Disks Back",
    "Quarter Speed",
    "Authentic Speed",
    "Four Times",
    "Unthrottled",
    "Keyboard Reference",
    "Copy Diagnostics",
    "Report a Problem",
    "Apply and Restart",
    // The settings and the panes' groups.
    "Green Phosphor",
    "Scanline Gaps",
    "Start From",
    "Expansion Interface",
    "Real-Time Clock",
    "RS-232 Card",
    "Lowercase Modification",
    "Wide Mode",
    "Floppy Controller",
    "Doubler",
    "Write Back",
    "Speaker",
    "Drives",
    "Cassette",
    "Printer",
    "Registers",
    "Memory",
];

/// Names that were retired, each with the one that took its place.
const RETIRED: &[(&str, &str)] = &[
    ("Setup", "Settings"),
    ("Preferences", "Settings"),
    ("Continue", "Resume"),
    ("Keyboard Shortcuts", "Keyboard Reference"),
    ("Licenses", "Licences"),
    ("Green Screen", "Green Phosphor"),
    ("Scanlines", "Scanline Gaps"),
];

/// A file of the repository, by its path from the root.
fn repository(path: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// What the desktop window draws.
fn desktop() -> String {
    [
        include_str!("menus.snapshot"),
        include_str!("settings/tabs.snapshot"),
        include_str!("panes.snapshot"),
    ]
    .join("\n")
}

/// What the Android app draws: its string resources' text.
fn android() -> String {
    let xml = repository("android/app/src/main/res/values/strings.xml");
    xml.split("<string name=\"")
        .skip(1)
        .filter_map(|s| {
            s.split_once('>')?
                .1
                .split_once("</string>")
                .map(|(text, _)| text)
        })
        .map(|text| text.replace("\\'", "'").replace("&amp;", "&"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// What the iOS app draws: its string catalogue's keys, which are the text.
fn ios() -> String {
    let catalogue = repository("ios/TRS80/Localizable.xcstrings");
    catalogue
        .lines()
        .filter_map(|line| {
            line.strip_prefix("    \"")?
                .split_once("\" : ")
                .map(|(key, _)| key)
        })
        .map(|key| key.replace("\\\"", "\""))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether `text` says `term` as words of their own, ignoring case.
fn says(text: &str, term: &str) -> bool {
    let (text, term) = (text.to_lowercase(), term.to_lowercase());
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    text.match_indices(&term).any(|(at, _)| {
        !word(text[..at].chars().next_back()) && !word(text[at + term.len()..].chars().next())
    })
}

fn apps() -> [(&'static str, String); 3] {
    [
        ("the desktop", desktop()),
        ("Android", android()),
        ("iOS", ios()),
    ]
}

#[test]
fn every_front_end_calls_each_thing_by_the_same_name() {
    let apps = apps();
    for (app, text) in &apps {
        assert!(text.lines().count() > 50, "{app}'s words were not found");
    }
    for term in SHARED {
        for (app, text) in &apps {
            assert!(says(text, term), "{app} never says \"{term}\"");
        }
    }
}

#[test]
fn no_front_end_says_a_retired_name() {
    for (app, text) in &apps() {
        for (old, new) in RETIRED {
            assert!(
                !says(text, old),
                "{app} still says \"{old}\": it is \"{new}\" now"
            );
        }
    }
}

#[test]
fn a_term_is_matched_as_words_of_its_own_ignoring_case() {
    assert!(says("Apply and restart", "Apply and Restart"));
    assert!(says("Settings…", "Settings"));
    assert!(!says("Setups", "Setup"));
    assert!(!says("Drive 0", "Drives"));
    assert!(!says("reset", "Setup"));
}
