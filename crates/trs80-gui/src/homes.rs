//! Every control the window had before the Lectern rework still has a home: a control of the
//! same name, or the one that took its place, in Settings' tabs, the sidebar's panes, the menus
//! or the toolbar. Nothing went missing in the move.

use crate::toolbar::{slots, Bar, Slot};

/// The controls before the rework, as `Role Name` under a heading for where they were.
const BEFORE: &str = include_str!("controls-before.txt");

/// A control's name as its home is matched: no case, no "…", no surrounding space.
fn plain(name: &str) -> String {
    name.trim().trim_end_matches('…').trim().to_lowercase()
}

/// The roles of what can be pressed, ticked, picked or typed into.
const CONTROLS: [&str; 8] = [
    "Button",
    "CheckBox",
    "RadioButton",
    "ComboBox",
    "TextInput",
    "PasswordInput",
    "SpinButton",
    "Slider",
];

/// The control in a snapshot line, `Role Name`: its name, the picker's before its choice. `None`
/// for a heading, a rule or anything that is not a control.
fn control(line: &str) -> Option<String> {
    let (role, name) = line.trim().split_once(' ')?;
    if !CONTROLS.contains(&role) {
        return None;
    }
    let name = name.split_once(": ").map_or(name, |(name, _)| name);
    Some(plain(name))
}

/// The item in a line of `menus.snapshot`: its title, before its key and why it is greyed.
fn item(line: &str) -> Option<String> {
    let line = line.trim();
    if line.is_empty() || line.starts_with("==") || line.starts_with('#') || line == "---" {
        return None;
    }
    Some(plain(line.split("  ").next().unwrap_or(line)))
}

/// Every control's name today: Settings' tabs, the panes, the menus and the toolbar.
fn homes() -> std::collections::HashSet<String> {
    let windows = [
        include_str!("settings/tabs.snapshot"),
        include_str!("panes.snapshot"),
    ];
    let controls = windows.iter().flat_map(|s| s.lines()).filter_map(control);
    let items = include_str!("menus.snapshot").lines().filter_map(item);
    let buttons = slots(Bar::default())
        .into_iter()
        .filter_map(|slot| match slot {
            Slot::Button(item) => Some(plain(item.caption)),
            _ => None,
        });
    controls.chain(items).chain(buttons).collect()
}

/// What took the place of a control whose name changed: its old name and its new, each plain.
/// Most are a tick box become a switch named by its row, or a radio button become a segment.
const RENAMED: [(&str, &str); 19] = [
    // The toolbar's Debug button is the Debugger pane, in the View menu and on ⌘4.
    ("debug", "debugger"),
    // The Display tab's button is View › Enter Full Screen, and the toolbar's Full.
    ("full screen", "enter full screen"),
    ("symbolic (comfortable)", "symbolic"),
    ("positional (for games)", "positional"),
    ("lowercase modification fitted", "lowercase modification"),
    ("expansion interface fitted", "expansion interface"),
    ("real-time clock 40 hz interrupt", "real-time clock"),
    ("no printer card", "none"),
    (
        "card fitted, nothing listening (lprint waits for ever)",
        "fitted",
    ),
    ("card fitted, bytes captured", "capturing"),
    ("rs-232 card fitted", "rs-232 card"),
    ("floppy controller fitted", "floppy controller"),
    ("drive 0 on the cable", "drive 0"),
    ("drive 1 on the cable", "drive 1"),
    ("drive 2 on the cable", "drive 2"),
    ("drive 3 on the cable", "drive 3"),
    // The glyph's first line, whose field was read out by its value.
    ("0", "glyph first line"),
    ("write all disks back", "write back"),
    ("speaker (games use the tape port for sound)", "speaker"),
];

/// Every control before the rework, by its name or the name of what took its place, is a control
/// of Settings, a pane, a menu or the toolbar today; and every rename is used, so the table holds
/// no name that was never there.
#[test]
fn every_old_control_has_a_home() {
    let homes = homes();
    let mut lost = Vec::new();
    let mut place = "";
    for line in BEFORE.lines() {
        if line.starts_with("== ") {
            place = line;
            continue;
        }
        let Some(old) = control(line) else { continue };
        let now = RENAMED
            .iter()
            .find(|(was, _)| *was == old)
            .map_or(old.as_str(), |(_, is)| is);
        if !homes.contains(now) {
            lost.push(format!("{place} {} (looked for {now:?})", line.trim()));
        }
    }
    assert!(lost.is_empty(), "no home for:\n{}", lost.join("\n"));
    let before: Vec<String> = BEFORE.lines().filter_map(control).collect();
    for (was, _) in RENAMED {
        assert!(
            before.iter().any(|b| b == was),
            "{was:?} was never a control"
        );
    }
}
