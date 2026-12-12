//! The two-handed game pad drawn over the screen: what it is mapped to, and where the
//! thumb is pointing.
//!
//! # Why the geometry is here rather than in the app
//!
//! Because it is the part with decisions in it. Where the dead zone ends, how wide a sector
//! is, whether a thumb resting on a boundary chatters the matrix on and off forty times a
//! second — those are answers that can be wrong, and a wrong one is a game that stutters for
//! reasons nobody can see. Written twice in two languages they would be wrong differently on
//! each platform, and neither copy could be tested without a device.
//!
//! So only raw gestures cross the boundary: where the thumb is, and whether a button is
//! down. Everything that turns that into keys is here, where `cargo test` can reach it.
//!
//! # What it is mapped to
//!
//! The joystick is the four arrow keys and the two buttons are `SPACE` and `CLEAR`, with the
//! bottom button first because that is where a thumb rests. All of it is reassignable, and
//! the picker offers only keys the matrix actually has — [`assignable`] is generated from the
//! same table the drawn keyboard is, so the two cannot disagree about what exists.

use crate::keys;
use std::ops::RangeInclusive;
use trs80_core::Key;

/// Which four keys the joystick posts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Stick {
    pub up: u8,
    pub down: u8,
    pub left: u8,
    pub right: u8,
}

impl Default for Stick {
    fn default() -> Stick {
        Stick {
            up: Key::Up as u8,
            down: Key::Down as u8,
            left: Key::Left as u8,
            right: Key::Right as u8,
        }
    }
}

/// One of the buttons under the right thumb.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Button {
    pub code: u8,
    /// What is printed on it. Defaults to the cap's own legend, and can be anything.
    pub label: String,
}

impl Button {
    fn new(key: Key) -> Button {
        Button {
            code: key as u8,
            label: keys::label_of(key as u8).unwrap_or("?").to_string(),
        }
    }
}

/// How many buttons the right hand may have.
///
/// Six, drawn never more than two high, so a thumb reaches each without looking: enough for a
/// game that wants fire, jump and a few keys of its own, which four was not. The apps learn it
/// from the pad's JSON rather than writing it down again.
pub const MAX_BUTTONS: usize = 6;

/// How long a button's label may be, in characters: what fits across a button.
pub const LABEL_MAX: usize = 6;

/// The pad, as it is configured.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Pad {
    pub on: bool,
    /// Stick on the right and buttons on the left.
    pub left_handed: bool,
    /// 20..=100. Below about 20 it is invisible over a dark game.
    pub opacity: u8,
    /// 70..=140 percent of the default size.
    pub scale: u8,
    /// Whether a thumb between two directions holds both.
    pub diagonals: bool,
    /// 10..=50 percent of the stick's radius.
    pub dead_zone: u8,
    pub stick: Stick,
    /// `buttons[0]` is the one where the thumb rests.
    pub buttons: Vec<Button>,
    /// What each control of a game controller does.
    pub controller: Controller,
    /// Every saved mapping, by name: at least one, and at most [`MAX_PROFILES`].
    pub profiles: Vec<Profile>,
    /// Which of them is in use. The stick, the buttons, the diagonals and the controller above are
    /// always that profile's: an edit to them is an edit to it, so nothing is ever unsaved.
    pub profile: usize,
}

/// What a profile holds: everything that says which key each control posts, and whether the stick
/// holds two at once. How the pad looks and feels — shown or not, which hand, its opacity, size
/// and dead zone — is the person's rather than the game's, and stays the same across profiles.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Mapping {
    pub diagonals: bool,
    pub stick: Stick,
    pub buttons: Vec<Button>,
    pub controller: Controller,
}

/// A mapping kept under a name, to switch to: one for each game that wants its own keys.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Profile {
    pub name: String,
    pub mapping: Mapping,
}

/// How many profiles there may be.
pub const MAX_PROFILES: usize = 16;

/// How long a profile's name may be, in characters.
pub const PROFILE_NAME_MAX: usize = 24;

/// What the one profile a first run has, and every pad from before profiles became, is called.
pub const FIRST_PROFILE: &str = "Default";

/// How opaque the pad is drawn, in percent. The apps' sliders and clamps are held to these by
/// their contract tests.
pub const OPACITY: RangeInclusive<u8> = 20..=100;
/// How large it is drawn, in percent.
pub const SCALE: RangeInclusive<u8> = 70..=140;
/// How far the stick must move before it counts, in percent of its reach.
pub const DEAD_ZONE: RangeInclusive<u8> = 10..=50;

impl Default for Pad {
    fn default() -> Pad {
        let mut pad = Pad {
            on: false,
            left_handed: false,
            opacity: 65,
            scale: 100,
            diagonals: true,
            dead_zone: 25,
            stick: Stick::default(),
            // Bottom first: SPACE is fire on nearly every TRS-80 game, and it belongs under
            // the thumb rather than above it.
            buttons: vec![Button::new(Key::Space), Button::new(Key::Clear)],
            controller: Controller::default(),
            profiles: Vec::new(),
            profile: 0,
        };
        pad.profiles = vec![Profile {
            name: FIRST_PROFILE.into(),
            mapping: pad.mapping(),
        }];
        pad
    }
}

/// How far past the edge of a sector a thumb may drift before the direction changes.
///
/// Without it, a thumb held exactly on a boundary flips between two directions every frame,
/// which the ROM's matrix scan sees as a key being hammered.
const SLOP_DEGREES: f32 = 7.0;

/// How much less pressure it takes to *stay* out of the dead zone than to leave it.
///
/// Same reason, on the other axis: a thumb resting at the edge of the dead zone would
/// otherwise switch the whole stick on and off.
const HOLD: f32 = 0.7;

impl Pad {
    /// Which keys are down, given where the thumb is and what was down before.
    ///
    /// `dx` and `dy` are the thumb's offset from the centre of the stick, as a fraction of
    /// its radius, in screen coordinates — so `dy` is **negative upwards**, which is what
    /// every touch API on both platforms hands over.
    ///
    /// The result is a bitmask of matrix positions, which is how the rest of this file talks
    /// about held keys: positions are `row * 8 + bit`, 0..=56, so a `u64` is exact.
    pub fn stick_mask(&self, dx: f32, dy: f32, was: u64) -> u64 {
        let r = (dx * dx + dy * dy).sqrt();
        if !r.is_finite() {
            return 0;
        }
        let dead = (self.dead_zone as f32 / 100.0).clamp(0.0, 1.0);
        let threshold = if was == 0 { dead } else { dead * HOLD };
        if r < threshold {
            return 0;
        }

        let sectors = self.sectors();
        let step = 360.0 / sectors.len() as f32;
        // 0 is right and angles grow anticlockwise, which is the usual convention once `dy`
        // is flipped out of screen coordinates.
        let angle = (-dy).atan2(dx).to_degrees();

        // Still pointing near enough at the last direction? Then keep it.
        if was != 0 {
            if let Some(prev) = sectors.iter().position(|&m| m == was) {
                let centre = prev as f32 * step;
                if wrapped(angle - centre).abs() <= step / 2.0 + SLOP_DEGREES {
                    return was;
                }
            }
        }

        let idx = (angle / step).round() as i32;
        sectors[idx.rem_euclid(sectors.len() as i32) as usize]
    }

    /// The directions, anticlockwise from right, as masks.
    fn sectors(&self) -> Vec<u64> {
        let (u, d, l, r) = (
            bit(self.stick.up),
            bit(self.stick.down),
            bit(self.stick.left),
            bit(self.stick.right),
        );
        if self.diagonals {
            vec![r, r | u, u, u | l, l, l | d, d, d | r]
        } else {
            vec![r, u, l, d]
        }
    }

    #[cfg(test)]
    /// Every matrix position this pad can post, for the app to draw held.
    pub fn codes(&self) -> Vec<u8> {
        let mut out = vec![
            self.stick.up,
            self.stick.down,
            self.stick.left,
            self.stick.right,
        ];
        out.extend(self.buttons.iter().map(|b| b.code));
        out
    }

    #[cfg(test)]
    /// What is wrong with this pad, if anything. For a settings sheet checking a change
    /// before it stores it.
    pub fn validate(&self) -> Result<(), String> {
        for code in self.codes() {
            if keys::from_code(code).is_none() {
                return Err(format!("no key at matrix position {code}"));
            }
        }
        if self.buttons.is_empty() {
            return Err("a pad with no buttons cannot fire".into());
        }
        if self.buttons.len() > MAX_BUTTONS {
            return Err(format!("at most {MAX_BUTTONS} buttons"));
        }
        Ok(())
    }

    /// Put right anything that is not, and say what had to change.
    ///
    /// **This is why a stored pad can never be unusable.** The blob comes from a preference
    /// store, which means it may have been written by an older version, hand-edited, or
    /// truncated. Refusing it would leave somebody with an overlay that does nothing and no
    /// way to find out why; falling back per field leaves them with a working pad and a note.
    pub fn repair(&mut self) -> Vec<String> {
        let mut mapping = self.mapping();
        let mut fixed = mapping.repair();
        self.set_mapping(mapping);

        for (value, range, what) in [
            (&mut self.opacity, OPACITY, "opacity"),
            (&mut self.scale, SCALE, "size"),
            (&mut self.dead_zone, DEAD_ZONE, "dead zone"),
        ] {
            let (lo, hi) = (*range.start(), *range.end());
            if !range.contains(&*value) {
                fixed.push(format!("{what} was {value}, outside {lo} to {hi}"));
                *value = (*value).clamp(lo, hi);
            }
        }

        // A pad from before profiles has none: its mapping becomes the first, which is what it
        // was, with nothing to say about it.
        if self.profiles.is_empty() {
            self.profiles.push(Profile {
                name: FIRST_PROFILE.into(),
                mapping: self.mapping(),
            });
            self.profile = 0;
        }
        if self.profiles.len() > MAX_PROFILES {
            fixed.push(format!(
                "there were {} profiles, and a pad keeps at most {MAX_PROFILES}",
                self.profiles.len()
            ));
            self.profiles.truncate(MAX_PROFILES);
        }
        if self.profile >= self.profiles.len() {
            fixed.push(format!(
                "profile {} was chosen, of {}, so the first is",
                self.profile + 1,
                self.profiles.len()
            ));
            self.profile = 0;
        }
        let mut seen: Vec<String> = Vec::new();
        for (i, p) in self.profiles.iter_mut().enumerate() {
            let mut name: String = p.name.chars().filter(|c| !c.is_control()).collect();
            name = name
                .trim()
                .chars()
                .take(PROFILE_NAME_MAX)
                .collect::<String>()
                .trim()
                .to_string();
            if name.is_empty() {
                name = format!("Profile {}", i + 1);
            }
            let base = name.clone();
            let mut n = 2;
            while seen.iter().any(|s| s.eq_ignore_ascii_case(&name)) {
                name = format!("{base} ({n})");
                n += 1;
            }
            if name != p.name {
                fixed.push(format!("the profile \"{}\" was renamed \"{name}\"", p.name));
                p.name = name.clone();
            }
            seen.push(name);
        }
        // The one in use is what the pad is, so its mapping is the one just repaired above. The
        // others are repaired as they are, and say which profile they are in.
        let live = self.mapping();
        for (i, p) in self.profiles.iter_mut().enumerate() {
            if i == self.profile {
                p.mapping = live.clone();
            } else {
                for note in p.mapping.repair() {
                    fixed.push(format!("in the \"{}\" profile, {note}", p.name));
                }
            }
        }
        fixed
    }

    /// The key a controller's `control` posts while it is "same as the pad": what the drawn pad's
    /// matching control posts, or nothing.
    pub fn follows(&self, control: usize) -> Option<u8> {
        match same_as(control) {
            Follows::Stick(Dir::Up) => Some(self.stick.up),
            Follows::Stick(Dir::Down) => Some(self.stick.down),
            Follows::Stick(Dir::Left) => Some(self.stick.left),
            Follows::Stick(Dir::Right) => Some(self.stick.right),
            Follows::Button(i) => self.buttons.get(i).map(|b| b.code),
            Follows::Nothing => None,
        }
    }

    /// What the profile in use holds, read from the pad.
    pub fn mapping(&self) -> Mapping {
        Mapping {
            diagonals: self.diagonals,
            stick: self.stick,
            buttons: self.buttons.clone(),
            controller: self.controller,
        }
    }

    /// Take a mapping as the pad's own.
    pub fn set_mapping(&mut self, m: Mapping) {
        self.diagonals = m.diagonals;
        self.stick = m.stick;
        self.buttons = m.buttons;
        self.controller = m.controller;
    }

    /// Keep `before`'s profiles, with the edit this pad holds written into the one in use. An edit
    /// from a sheet carries no list of profiles, and has to land in the profile it was made in.
    pub fn keep_profiles(&mut self, before: &Pad) {
        self.profiles = before.profiles.clone();
        self.profile = before.profile.min(self.profiles.len().saturating_sub(1));
        let live = self.mapping();
        if let Some(p) = self.profiles.get_mut(self.profile) {
            p.mapping = live;
        }
    }

    /// A name for a profile, as given, or why it cannot be one. `except` is the profile being
    /// renamed, whose own name is not in the way.
    fn profile_name(&self, given: &str, except: Option<usize>) -> Result<String, String> {
        let name = given.trim();
        if name.is_empty() {
            return Err("a profile needs a name".into());
        }
        if name.chars().any(char::is_control) {
            return Err("a profile's name cannot hold a line break or a tab".into());
        }
        if name.chars().count() > PROFILE_NAME_MAX {
            return Err(format!(
                "a profile's name is at most {PROFILE_NAME_MAX} characters"
            ));
        }
        let taken = (self.profiles.iter().enumerate())
            .any(|(i, p)| Some(i) != except && p.name.eq_ignore_ascii_case(name));
        if taken {
            return Err(format!("a profile named \"{name}\" already exists"));
        }
        Ok(name.to_string())
    }

    /// A new profile, holding what the one in use holds, and switched to.
    pub fn new_profile(&mut self, name: &str) -> Result<String, String> {
        if self.profiles.len() >= MAX_PROFILES {
            return Err(format!(
                "there are {MAX_PROFILES} profiles already, the most a pad keeps"
            ));
        }
        let name = self.profile_name(name, None)?;
        let from = self.profiles[self.profile].name.clone();
        self.profiles.push(Profile {
            name: name.clone(),
            mapping: self.mapping(),
        });
        self.profile = self.profiles.len() - 1;
        Ok(format!("made the \"{name}\" profile from \"{from}\""))
    }

    /// Switch to profile `index`: its mapping becomes the pad's.
    pub fn switch_profile(&mut self, index: usize) -> Result<String, String> {
        let p = self
            .profiles
            .get(index)
            .ok_or_else(|| no_profile(index))?
            .clone();
        self.profile = index;
        self.set_mapping(p.mapping);
        Ok(format!("switched to the \"{}\" profile", p.name))
    }

    /// Give profile `index` another name.
    pub fn rename_profile(&mut self, index: usize, name: &str) -> Result<String, String> {
        if index >= self.profiles.len() {
            return Err(no_profile(index));
        }
        let name = self.profile_name(name, Some(index))?;
        let was = std::mem::replace(&mut self.profiles[index].name, name.clone());
        Ok(format!("renamed the \"{was}\" profile to \"{name}\""))
    }

    /// Throw profile `index` away. The last one cannot go: a pad always posts something. Deleting
    /// the one in use switches to the one before it.
    pub fn delete_profile(&mut self, index: usize) -> Result<String, String> {
        if index >= self.profiles.len() {
            return Err(no_profile(index));
        }
        if self.profiles.len() == 1 {
            return Err("the last profile cannot be deleted".into());
        }
        let gone = self.profiles.remove(index);
        if index < self.profile || (index == self.profile && index == self.profiles.len()) {
            self.profile -= 1;
        }
        if index == self.profile || self.profile >= self.profiles.len() {
            self.profile = self.profile.min(self.profiles.len() - 1);
        }
        let mapping = self.profiles[self.profile].mapping.clone();
        self.set_mapping(mapping);
        Ok(format!("deleted the \"{}\" profile", gone.name))
    }

    pub fn to_json(&self) -> String {
        let mut object = serde_json::Map::new();
        object.insert("on".into(), self.on.into());
        object.insert("leftHanded".into(), self.left_handed.into());
        object.insert("opacity".into(), self.opacity.into());
        object.insert("scale".into(), self.scale.into());
        object.insert("deadZone".into(), self.dead_zone.into());
        self.mapping().write(&mut object);
        let profiles: Vec<serde_json::Value> = (self.profiles.iter())
            .map(|p| {
                let mut one = serde_json::Map::new();
                one.insert("name".into(), p.name.clone().into());
                p.mapping.write(&mut one);
                serde_json::Value::Object(one)
            })
            .collect();
        object.insert("profiles".into(), profiles.into());
        object.insert("profile".into(), self.profile.into());
        // What the sheet may offer, so neither app writes the limits down again. Read only: a
        // stored pad's are ignored. Written as JSON here, where the apps' contract tests look for
        // the keys they read.
        //
        // `follows` is the key each controller control posts while it is "same as the pad", or -1
        // for none, so the sheet can say "Same as the pad (SPACE)" without deciding it again.
        let limits = serde_json::json!({
            "maxButtons": MAX_BUTTONS,
            "labelMax": LABEL_MAX,
            "maxProfiles": MAX_PROFILES,
            "follows": (0..CONTROL_COUNT).map(|c| self.follows(c).map_or(-1, i64::from)).collect::<Vec<_>>(),
        });
        if let serde_json::Value::Object(fields) = limits {
            object.extend(fields);
        }
        serde_json::Value::Object(object).to_string()
    }

    /// A button whose key was changed keeps its label only if the label was the person's own.
    ///
    /// A label still reading the old key's legend was never chosen, so it follows the key: a
    /// button moved from SPACE to ENTER says ENTER. One somebody typed, "FIRE", stays FIRE.
    /// Decided here rather than in each app's picker, which overwrote every label with the key's.
    pub fn carry_labels(&mut self, before: &Pad) {
        for (now, was) in self.buttons.iter_mut().zip(&before.buttons) {
            let legend = keys::label_of(was.code);
            if now.code != was.code && now.label == was.label && legend == Some(was.label.as_str())
            {
                now.label = keys::label_of(now.code).unwrap_or("?").to_string();
            }
        }
    }

    /// Read a stored pad back, taking whatever is there and defaulting the rest.
    ///
    /// Never fails, for the reason [`Pad::repair`] gives. A blob that is not even JSON is a
    /// fresh default pad, which is the same thing a first run gets.
    pub fn from_json(text: &str) -> Pad {
        Pad::from_json_noted(text).0
    }

    /// [`Pad::from_json`], and what the repair had to put right, for the person to be told.
    ///
    /// The notes were thrown away here and the repair run again on the repaired pad, which found
    /// nothing, so "the saved game pad was put right" could never be said.
    pub fn from_json_noted(text: &str) -> (Pad, Vec<String>) {
        let d = Pad::default();
        let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else {
            return (d, Vec::new());
        };
        let b = |k: &str, or: bool| v.get(k).and_then(|x| x.as_bool()).unwrap_or(or);
        let n = |k: &str, or: u8| {
            v.get(k)
                .and_then(|x| x.as_u64())
                .map(|x| x.min(255) as u8)
                .unwrap_or(or)
        };
        // None in a pad from before profiles: the repair makes its mapping the first.
        let profiles = (v.get("profiles").and_then(|x| x.as_array()))
            .map(|list| {
                list.iter()
                    .map(|p| Profile {
                        name: p.get("name").and_then(|x| x.as_str()).unwrap_or("").into(),
                        mapping: Mapping::read(p),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut pad = Pad {
            on: b("on", d.on),
            left_handed: b("leftHanded", d.left_handed),
            opacity: n("opacity", d.opacity),
            scale: n("scale", d.scale),
            dead_zone: n("deadZone", d.dead_zone),
            profiles,
            profile: v
                .get("profile")
                .and_then(|x| x.as_u64())
                .map_or(0, |x| x.min(usize::MAX as u64) as usize),
            ..d
        };
        pad.set_mapping(Mapping::read(&v));
        let fixed = pad.repair();
        (pad, fixed)
    }
}

/// No profile at `index`, as a refusal says it.
fn no_profile(index: usize) -> String {
    format!("no profile numbered {}", index + 1)
}

impl Mapping {
    /// Put right a mapping read back from storage, and say what had to change: a key that is no
    /// key, too many buttons or none, a label that does not fit. See [`Pad::repair`].
    pub fn repair(&mut self) -> Vec<String> {
        let mut fixed = Vec::new();
        let d = Pad::default();

        let check = |code: &mut u8, what: &str, fallback: u8, fixed: &mut Vec<String>| {
            if keys::from_code(*code).is_none() {
                fixed.push(format!("{what} was set to {code}, which is not a key"));
                *code = fallback;
            }
        };
        check(&mut self.stick.up, "up", d.stick.up, &mut fixed);
        check(&mut self.stick.down, "down", d.stick.down, &mut fixed);
        check(&mut self.stick.left, "left", d.stick.left, &mut fixed);
        check(&mut self.stick.right, "right", d.stick.right, &mut fixed);

        if self.buttons.len() > MAX_BUTTONS {
            fixed.push(format!(
                "there were {} buttons, and a pad has at most {MAX_BUTTONS}",
                self.buttons.len()
            ));
            self.buttons.truncate(MAX_BUTTONS);
        }
        for (i, b) in self.buttons.iter_mut().enumerate() {
            // Named as the sheet names them: by number, from the one under the thumb.
            let which = format!("button {}", i + 1);
            if keys::from_code(b.code).is_none() {
                fixed.push(format!("{which} was set to {}, which is not a key", b.code));
                *b = d
                    .buttons
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| Button::new(Key::Space));
            }
            let label = b.label.trim();
            if label.is_empty() {
                // Nothing printed on it: the key's own legend, as a new button has.
                b.label = keys::label_of(b.code).unwrap_or("?").to_string();
            } else if label.chars().count() > LABEL_MAX {
                let cut: String = label.chars().take(LABEL_MAX).collect();
                fixed.push(format!(
                    "{which}'s label \"{label}\" was cut to \"{cut}\", {LABEL_MAX} characters"
                ));
                b.label = cut;
            } else if label.len() != b.label.len() {
                b.label = label.to_string();
            }
        }
        if self.buttons.is_empty() {
            fixed.push("there were no buttons".into());
            self.buttons = d.buttons.clone();
        }

        for (control, binding) in self.controller.bindings.iter_mut().enumerate() {
            if let Binding::Key(code) = *binding {
                if keys::from_code(code).is_none() {
                    fixed.push(format!(
                        "the controller's {} was set to {code}, which is not a key",
                        CONTROL_NAMES[control]
                    ));
                    *binding = Binding::Same;
                }
            }
        }
        fixed
    }

    /// The mapping's part of a pad's JSON, as `object` fields.
    fn write(&self, object: &mut serde_json::Map<String, serde_json::Value>) {
        let v = serde_json::json!({
            "diagonals": self.diagonals,
            "stick": {
                "up": self.stick.up,
                "down": self.stick.down,
                "left": self.stick.left,
                "right": self.stick.right,
            },
            "buttons": self.buttons
                .iter()
                .map(|b| serde_json::json!({"code": b.code, "label": b.label}))
                .collect::<Vec<_>>(),
            "controller": self.controller.bindings.iter().map(|b| b.number()).collect::<Vec<_>>(),
        });
        if let serde_json::Value::Object(fields) = v {
            object.extend(fields);
        }
    }

    /// Read a mapping out of `v`, a pad or one of its profiles, defaulting what is missing.
    fn read(v: &serde_json::Value) -> Mapping {
        let d = Pad::default();
        let stick = v.get("stick");
        let s = |k: &str, or: u8| {
            stick
                .and_then(|s| s.get(k))
                .and_then(|x| x.as_u64())
                .map(|x| x.min(255) as u8)
                .unwrap_or(or)
        };
        let buttons: Vec<Button> = v
            .get("buttons")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| {
                        // Held back at 255, which is no key, as the stick's are, so the
                        // repair catches it: cut to its low byte, 312 was 56, SHIFT.
                        let code = item.get("code")?.as_u64()?.min(255) as u8;
                        let label = item
                            .get("label")
                            .and_then(|x| x.as_str())
                            .map(|x| x.to_string())
                            .or_else(|| keys::label_of(code).map(|l| l.to_string()))
                            .unwrap_or_else(|| "?".into());
                        Some(Button { code, label })
                    })
                    .collect()
            })
            .filter(|v: &Vec<Button>| !v.is_empty())
            .unwrap_or_else(|| d.buttons.clone());
        // A control missing from the end of a stored list, as every pad from before the controller
        // could be bound has, is "same as the pad", which is what such a pad did.
        let mut controller = Controller::default();
        if let Some(list) = v.get("controller").and_then(|x| x.as_array()) {
            for (binding, item) in controller.bindings.iter_mut().zip(list) {
                *binding = item.as_i64().map_or(Binding::Same, Binding::of_number);
            }
        }
        Mapping {
            diagonals: v
                .get("diagonals")
                .and_then(|x| x.as_bool())
                .unwrap_or(d.diagonals),
            stick: Stick {
                up: s("up", d.stick.up),
                down: s("down", d.stick.down),
                left: s("left", d.stick.left),
                right: s("right", d.stick.right),
            },
            buttons,
            controller,
        }
    }
}

// ---- a game controller ------------------------------------------------------------------

/// How many controls a game controller has here: the D-pad's four directions, the face buttons,
/// the shoulders and triggers, both sticks pressed, Menu and Options, and each stick's four
/// directions. Both apps send them by the numbers `abi::PAD_CONTROL_*` names, in this order.
pub const CONTROL_COUNT: usize = 24;

/// The first control that is a stick's direction, worked out from its axes rather than pressed.
pub const FIRST_STICK_CONTROL: usize = 16;

/// Each control as a repair note names it.
pub const CONTROL_NAMES: [&str; CONTROL_COUNT] = [
    "D-pad up",
    "D-pad down",
    "D-pad left",
    "D-pad right",
    "A",
    "B",
    "X",
    "Y",
    "left shoulder",
    "right shoulder",
    "left trigger",
    "right trigger",
    "left stick press",
    "right stick press",
    "Menu",
    "Options",
    "left stick up",
    "left stick down",
    "left stick left",
    "left stick right",
    "right stick up",
    "right stick down",
    "right stick left",
    "right stick right",
];

/// What one control of a game controller does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Binding {
    /// What the drawn pad's matching control does: see [`same_as`]. A controller then follows
    /// the drawn pad as it is changed, which is what it always did.
    Same,
    /// Nothing at all.
    Nothing,
    /// One key of the matrix.
    Key(u8),
}

impl Binding {
    /// As stored and sent: -2 for the drawn pad's, -1 for nothing, else the key's position.
    pub fn number(self) -> i64 {
        match self {
            Binding::Same => -2,
            Binding::Nothing => -1,
            Binding::Key(code) => i64::from(code),
        }
    }

    /// Back from [`Binding::number`]. A number that is none of those is the drawn pad's; one that
    /// is no key is caught by the repair, as the stick's and the buttons' are.
    pub fn of_number(n: i64) -> Binding {
        match n {
            -1 => Binding::Nothing,
            0..=255 => Binding::Key(n as u8),
            _ => Binding::Same,
        }
    }
}

/// What every control of a game controller does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Controller {
    pub bindings: [Binding; CONTROL_COUNT],
}

impl Default for Controller {
    fn default() -> Controller {
        Controller {
            bindings: [Binding::Same; CONTROL_COUNT],
        }
    }
}

/// One of the drawn stick's four directions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// What a control does while it is [`Binding::Same`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Follows {
    /// A direction of the drawn stick.
    Stick(Dir),
    /// One of the drawn buttons, by number from the one under the thumb.
    Button(usize),
    Nothing,
}

/// The drawn pad's control a controller's control stands for: the D-pad and the left stick are
/// its stick; A, B, X, Y and the shoulders are its buttons, A under the thumb; the rest is nothing.
/// It was exactly this before any of it could be changed, with A to Y the only buttons.
pub fn same_as(control: usize) -> Follows {
    const DIRS: [Dir; 4] = [Dir::Up, Dir::Down, Dir::Left, Dir::Right];
    match control {
        0..=3 => Follows::Stick(DIRS[control]),
        4..=9 => Follows::Button(control - 4),
        16..=19 => Follows::Stick(DIRS[control - 16]),
        _ => Follows::Nothing,
    }
}

/// How far a stick must lean before it counts: a resting stick is never quite centred.
const STICK_DEAD_ZONE: f32 = 0.25;
/// How far an axis must go to press what it stands for, and how far back to let it go: a trigger
/// or a stick resting near the line would otherwise press and release forty times a second.
const AXIS_PRESS: f32 = 0.5;
const AXIS_RELEASE: f32 = 0.35;

/// How many axes `pad_axes` takes: each stick's across and down, the hat's, and both triggers.
pub const AXES: usize = 8;

/// What a game controller is holding: the controls pressed, what its axes make of it, and the
/// keys that comes to.
#[derive(Clone, Debug, Default)]
pub struct ControllerState {
    /// Controls pressed, by number, from the controller's buttons.
    pressed: u32,
    /// Controls the axes press: the hat as the D-pad, the triggers, and the sticks' directions.
    from_axes: u32,
    /// The left stick, outside its dead zone, for the drawn stick to follow.
    left: (f32, f32),
    /// What the drawn stick's keys hold for the controls that follow it.
    stick_held: u64,
    /// Every key the controller holds.
    pub keys: u64,
}

impl ControllerState {
    /// A control pressed or let go. A stick's direction comes from its axes, never from here.
    pub fn control(&mut self, pad: &Pad, control: usize, down: bool) {
        if control >= FIRST_STICK_CONTROL {
            return;
        }
        if down {
            self.pressed |= 1 << control;
        } else {
            self.pressed &= !(1 << control);
        }
        self.recount(pad);
    }

    /// The axes as the controller gives them, each from -1 to 1 and the downward ones negative
    /// upwards: the left stick's across and down, the right's, the hat's, then each trigger from 0.
    pub fn axes(&mut self, pad: &Pad, a: [f32; AXES]) {
        let was = self.from_axes;
        let held = |c: usize| was & (1 << c) != 0;
        let press = |v: f32, c: usize| {
            if held(c) {
                v > AXIS_RELEASE
            } else {
                v >= AXIS_PRESS
            }
        };
        let mut now = 0u32;
        let mut set = |c: usize, on: bool| {
            if on {
                now |= 1 << c;
            }
        };
        // The hat is the D-pad; the left stick, its own four; the right stick, its own.
        for (x, y, first) in [(a[4], a[5], 0), (a[0], a[1], 16), (a[2], a[3], 20)] {
            set(first, press(-y, first));
            set(first + 1, press(y, first + 1));
            set(first + 2, press(-x, first + 2));
            set(first + 3, press(x, first + 3));
        }
        set(10, press(a[6], 10));
        set(11, press(a[7], 11));
        self.from_axes = now;
        let dead = |v: f32| if v.abs() < STICK_DEAD_ZONE { 0.0 } else { v };
        self.left = (dead(a[0]), dead(a[1]));
        self.recount(pad);
    }

    /// Everything let go: the controller went, or the app did.
    pub fn release(&mut self) {
        *self = ControllerState::default();
    }

    /// Work out the keys from what is pressed and how each control is bound.
    ///
    /// The controls that follow the drawn stick move it together, as one stick, through the same
    /// geometry a thumb on it goes through, so its diagonals and its dead zone apply alike. While
    /// none of the left stick's directions is bound to anything else, the left stick moves it as a
    /// stick, by how far it leans; the D-pad, held, wins over it, as it always did.
    pub fn recount(&mut self, pad: &Pad) {
        let bits = self.pressed | self.from_axes;
        let bindings = &pad.controller.bindings;
        let left_as_stick = (16..20).all(|c| bindings[c] == Binding::Same);
        let mut keys = 0u64;
        let (mut dx, mut dy) = (0i32, 0i32);
        for (control, binding) in bindings.iter().enumerate() {
            if bits & (1 << control) == 0 || (left_as_stick && (16..20).contains(&control)) {
                continue;
            }
            match (binding, same_as(control)) {
                (Binding::Key(code), _) => keys |= bit(*code),
                (Binding::Nothing, _) | (Binding::Same, Follows::Nothing) => {}
                (Binding::Same, Follows::Button(i)) => {
                    if let Some(b) = pad.buttons.get(i) {
                        keys |= bit(b.code);
                    }
                }
                (Binding::Same, Follows::Stick(dir)) => match dir {
                    Dir::Up => dy -= 1,
                    Dir::Down => dy += 1,
                    Dir::Left => dx -= 1,
                    Dir::Right => dx += 1,
                },
            }
        }
        let (vx, vy) = if (dx, dy) != (0, 0) {
            (dx.signum() as f32, dy.signum() as f32)
        } else if left_as_stick {
            self.left
        } else {
            (0.0, 0.0)
        };
        self.stick_held = pad.stick_mask(vx, vy, self.stick_held);
        self.keys = keys | self.stick_held;
    }
}

/// Every key a pad control can be given, in the order a picker should offer them.
///
/// Generated from the drawn keyboard's own table rather than listed here, so the picker
/// cannot offer a key the matrix does not have — and cannot miss one it does.
pub fn assignable() -> Vec<(u8, &'static str)> {
    let mut out: Vec<(u8, &'static str)> = Vec::new();
    for row in keys::ROWS {
        for cap in row {
            let code = cap.key as u8;
            if !out.iter().any(|(c, _)| *c == code) {
                out.push((code, cap.label));
            }
        }
    }
    out
}

/// The whole table as JSON, for the settings sheet's picker.
pub fn assignable_json() -> String {
    serde_json::Value::Array(
        assignable()
            .into_iter()
            .map(|(code, label)| serde_json::json!({"code": code, "label": label}))
            .collect(),
    )
    .to_string()
}

fn bit(code: u8) -> u64 {
    1u64 << (code & 63)
}

/// An angle difference folded into -180..=180.
fn wrapped(degrees: f32) -> f32 {
    let mut d = degrees % 360.0;
    if d > 180.0 {
        d -= 360.0;
    }
    if d < -180.0 {
        d += 360.0;
    }
    d
}

#[cfg(test)]
mod tests {
    /// A stored button code too big for a key is put back by the repair that reading runs, as
    /// the stick's are. It was cut to its low byte, so 312 became 56, which is SHIFT, and the
    /// repair saw nothing wrong.
    #[test]
    fn a_button_code_past_255_is_repaired_not_wrapped() {
        let pad = Pad::from_json(r#"{"buttons":[{"code":312,"label":"?"}]}"#);
        assert_ne!(pad.buttons[0].code, Key::Shift as u8);
        assert_eq!(pad.buttons[0].code, Pad::default().buttons[0].code);
    }

    use super::*;

    fn mask(keys: &[Key]) -> u64 {
        keys.iter().fold(0, |m, k| m | bit(*k as u8))
    }

    /// **The defaults you asked for**: SPACE under the thumb, CLEAR above it, arrows on the
    /// stick.
    #[test]
    fn the_defaults_are_space_at_the_bottom_and_clear_at_the_top() {
        let p = Pad::default();
        assert_eq!(p.buttons.len(), 2);
        assert_eq!(
            p.buttons[0].code,
            Key::Space as u8,
            "the first is the bottom one"
        );
        assert_eq!(p.buttons[0].label, "SPACE");
        assert_eq!(p.buttons[1].code, Key::Clear as u8);
        assert_eq!(p.buttons[1].label, "CLEAR");
        assert_eq!(p.stick, Stick::default());
        assert_eq!(p.stick.up, Key::Up as u8);
        assert!(p.validate().is_ok(), "{:?}", p.validate());
    }

    /// Eight directions, each where a thumb would expect it. `dy` is negative upwards,
    /// because that is what every touch API hands over.
    #[test]
    fn the_stick_points_where_the_thumb_does() {
        let p = Pad::default();
        let cases: [(f32, f32, &[Key]); 8] = [
            (1.0, 0.0, &[Key::Right]),
            (0.7, -0.7, &[Key::Right, Key::Up]),
            (0.0, -1.0, &[Key::Up]),
            (-0.7, -0.7, &[Key::Left, Key::Up]),
            (-1.0, 0.0, &[Key::Left]),
            (-0.7, 0.7, &[Key::Left, Key::Down]),
            (0.0, 1.0, &[Key::Down]),
            (0.7, 0.7, &[Key::Right, Key::Down]),
        ];
        for (dx, dy, want) in cases {
            assert_eq!(
                p.stick_mask(dx, dy, 0),
                mask(want),
                "thumb at ({dx}, {dy}) should be {want:?}"
            );
        }
    }

    /// A diagonal is two keys in one row of the matrix, which is what the hardware does when
    /// two switches are closed at once.
    #[test]
    fn a_diagonal_holds_two_keys() {
        let p = Pad::default();
        let m = p.stick_mask(0.7, -0.7, 0);
        assert_eq!(m.count_ones(), 2, "up and right together");
        assert_ne!(m & bit(Key::Up as u8), 0);
        assert_ne!(m & bit(Key::Right as u8), 0);
    }

    /// With diagonals off, a thumb between two directions picks the nearer one instead.
    #[test]
    fn diagonals_off_collapses_to_one_direction() {
        let p = Pad {
            diagonals: false,
            ..Pad::default()
        };
        // Just past 45 degrees towards up.
        assert_eq!(p.stick_mask(0.6, -0.8, 0), mask(&[Key::Up]));
        // And just the other side of it.
        assert_eq!(p.stick_mask(0.8, -0.6, 0), mask(&[Key::Right]));
        for (dx, dy) in [(1.0, 0.0), (0.0, -1.0), (-1.0, 0.0), (0.0, 1.0)] {
            assert_eq!(
                p.stick_mask(dx, dy, 0).count_ones(),
                1,
                "({dx}, {dy}) should be one direction"
            );
        }
    }

    /// Inside the dead zone nothing is held, and it takes less to stay out of it than to
    /// leave it.
    ///
    /// **This is what stops the stick chattering.** A thumb resting exactly at the edge would
    /// otherwise switch every key on and off on alternate frames, which the ROM's matrix scan
    /// sees as a key being hammered.
    #[test]
    fn the_dead_zone_holds_nothing_and_does_not_chatter() {
        let p = Pad::default(); // 25%
        assert_eq!(p.stick_mask(0.1, 0.0, 0), 0, "well inside");
        assert_eq!(p.stick_mask(0.24, 0.0, 0), 0, "just inside");
        assert_ne!(p.stick_mask(0.26, 0.0, 0), 0, "just outside");

        // Once out, a thumb that drifts back to 0.2 keeps its direction rather than dropping
        // it and picking it up again.
        let held = p.stick_mask(0.9, 0.0, 0);
        assert_eq!(
            p.stick_mask(0.20, 0.0, held),
            held,
            "0.20 is above 25% * 0.7"
        );
        assert_eq!(
            p.stick_mask(0.10, 0.0, held),
            0,
            "but 0.10 is a real release"
        );
    }

    /// A thumb sitting on the line between two sectors stays where it was.
    #[test]
    fn a_thumb_on_a_boundary_does_not_flip_between_two_directions() {
        let p = Pad::default();
        // 22.5 degrees is exactly the line between "right" and "up and right".
        let a = (22.5f32).to_radians();
        let (dx, dy) = (a.cos(), -a.sin());

        let right = mask(&[Key::Right]);
        let up_right = mask(&[Key::Right, Key::Up]);

        // Whichever it was, it stays — that is the whole point.
        assert_eq!(p.stick_mask(dx, dy, right), right);
        assert_eq!(p.stick_mask(dx, dy, up_right), up_right);

        // And a real move past the slop does change it.
        let far = (40f32).to_radians();
        assert_eq!(
            p.stick_mask(far.cos(), -far.sin(), right),
            up_right,
            "40 degrees is past the boundary plus its slop"
        );
    }

    /// The repair says what it put right in the sheet's words: buttons by number from the one
    /// under the thumb, as the sheet names them now that they sit in a grid rather than a column
    /// of two, and a range as "20 to 100", not Rust's "20..100".
    #[test]
    fn a_repair_names_buttons_as_the_sheet_does() {
        let mut p = Pad {
            opacity: 5,
            ..Pad::default()
        };
        p.buttons[0].code = 200;
        let fixed = p.repair();
        assert!(
            fixed
                .iter()
                .any(|f| f.starts_with("button 1 was set to 200")),
            "{fixed:?}"
        );
        assert!(
            fixed
                .iter()
                .any(|f| f == "opacity was 5, outside 20 to 100"),
            "{fixed:?}"
        );
    }

    /// Nonsense in, a working pad out.
    #[test]
    fn a_stored_pad_that_makes_no_sense_is_repaired_rather_than_refused() {
        // Not even JSON.
        assert_eq!(Pad::from_json("what?"), Pad::default());
        assert_eq!(Pad::from_json(""), Pad::default());

        // A key that does not exist, a size off the end of the slider, and no buttons.
        let blob = r#"{"opacity":250,"scale":5,"deadZone":90,
                       "stick":{"up":200,"down":201,"left":202,"right":203},
                       "buttons":[]}"#;
        let p = Pad::from_json(blob);
        assert!(p.validate().is_ok(), "{:?}", p.validate());
        assert_eq!(p.stick, Stick::default(), "the arrows came back");
        assert_eq!(p.buttons, Pad::default().buttons);
        assert!((20..=100).contains(&p.opacity), "{}", p.opacity);
        assert!((70..=140).contains(&p.scale), "{}", p.scale);
        assert!((10..=50).contains(&p.dead_zone), "{}", p.dead_zone);

        // And it says what it had to put right, so a sheet can tell somebody.
        let mut broken = Pad {
            opacity: 250,
            ..Pad::default()
        };
        broken.stick.up = 200;
        let fixed = broken.repair();
        assert_eq!(fixed.len(), 2, "{fixed:?}");
        assert!(fixed.iter().any(|f| f.contains("up")), "{fixed:?}");
        assert!(fixed.iter().any(|f| f.contains("opacity")), "{fixed:?}");
    }

    /// What is stored comes back the same.
    #[test]
    fn a_pad_round_trips_through_its_json() {
        let p = Pad {
            on: true,
            left_handed: true,
            opacity: 40,
            scale: 120,
            diagonals: false,
            dead_zone: 15,
            stick: Stick {
                up: Key::W as u8,
                down: Key::S as u8,
                left: Key::A as u8,
                right: Key::D as u8,
            },
            buttons: vec![Button::new(Key::Enter), Button::new(Key::Break)],
            controller: Controller::default(),
            profiles: Vec::new(),
            profile: 0,
        };
        let mut p = p;
        p.profiles = vec![
            Profile {
                name: "Default".into(),
                mapping: Pad::default().mapping(),
            },
            Profile {
                name: "Frogger".into(),
                mapping: p.mapping(),
            },
        ];
        p.profile = 1;
        assert!(p.validate().is_ok());
        assert_eq!(Pad::from_json(&p.to_json()), p);
    }

    /// A pad from before profiles comes back with one, "Default", holding what it was, and says
    /// nothing about it: there was nothing wrong with it.
    #[test]
    fn a_pad_from_before_profiles_becomes_the_first_profile() {
        let old = r#"{"stick":{"up":17,"down":19,"left":1,"right":4},"buttons":[{"code":48,"label":"ENTER"}]}"#;
        let (p, fixed) = Pad::from_json_noted(old);
        assert!(fixed.is_empty(), "{fixed:?}");
        assert_eq!(p.profiles.len(), 1);
        assert_eq!(p.profiles[0].name, FIRST_PROFILE);
        assert_eq!(p.profiles[0].mapping, p.mapping());
        assert_eq!(p.stick.up, Key::Q as u8);
    }

    /// Profiles are made from the one in use, switched between, renamed and deleted; names are
    /// refused when empty, too long or taken, and the last profile stays.
    #[test]
    fn profiles_are_made_switched_renamed_and_deleted() {
        let mut p = Pad::default();
        p.stick.up = Key::W as u8;
        p.keep_profiles(&p.clone());
        assert_eq!(
            p.new_profile(" Frogger ").unwrap(),
            r#"made the "Frogger" profile from "Default""#
        );
        assert_eq!(p.profile, 1);
        assert_eq!(
            p.profiles[1].mapping.stick.up,
            Key::W as u8,
            "a copy of the one in use"
        );
        // An edit lands in the profile in use, and switching brings each back.
        p.stick.up = Key::I as u8;
        let edited = p.clone();
        p.keep_profiles(&edited);
        assert_eq!(p.profiles[1].mapping.stick.up, Key::I as u8);
        assert_eq!(
            p.profiles[0].mapping.stick.up,
            Key::W as u8,
            "the other is untouched"
        );
        p.switch_profile(0).unwrap();
        assert_eq!(p.stick.up, Key::W as u8);
        p.switch_profile(1).unwrap();
        assert_eq!(p.stick.up, Key::I as u8);

        assert_eq!(
            p.new_profile("frogger").unwrap_err(),
            r#"a profile named "frogger" already exists"#
        );
        assert_eq!(p.new_profile("  ").unwrap_err(), "a profile needs a name");
        assert!(p.new_profile(&"x".repeat(25)).is_err());
        assert!(p.new_profile("a\tb").is_err());
        assert_eq!(
            p.rename_profile(1, "FROGGER").unwrap(),
            r#"renamed the "Frogger" profile to "FROGGER""#,
            "its own name in another case is not taken"
        );
        assert_eq!(p.switch_profile(5).unwrap_err(), "no profile numbered 6");

        assert_eq!(
            p.delete_profile(1).unwrap(),
            r#"deleted the "FROGGER" profile"#
        );
        assert_eq!(p.profile, 0);
        assert_eq!(p.stick.up, Key::W as u8, "the one left is the one in use");
        assert_eq!(
            p.delete_profile(0).unwrap_err(),
            "the last profile cannot be deleted"
        );
    }

    /// No more than the most profiles are made, and stored ones past it, unnamed, doubled or chosen
    /// out of range are put right with a note.
    #[test]
    fn stored_profiles_are_kept_to_what_makes_sense() {
        let mut p = Pad::default();
        for i in 1..MAX_PROFILES {
            p.new_profile(&format!("P{i}")).unwrap();
        }
        assert!(p.new_profile("one too many").is_err());

        let blob = r#"{"profile":7,"profiles":[{"name":"A"},{"name":"a"},{"name":"  "}]}"#;
        let (q, fixed) = Pad::from_json_noted(blob);
        assert_eq!(q.profile, 0);
        let names: Vec<&str> = q.profiles.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["A", "a (2)", "Profile 3"]);
        assert!(
            fixed.iter().any(|f| f.contains("profile 8 was chosen")),
            "{fixed:?}"
        );
        assert!(fixed.iter().any(|f| f.contains("renamed")), "{fixed:?}");
    }

    /// Six buttons are kept and a seventh is not, with a note; labels are cut to what fits, a
    /// blank one becomes the key's legend, and the notes reach whoever reads the pad back.
    #[test]
    fn buttons_and_labels_are_kept_to_what_the_pad_can_draw() {
        let six: Vec<Button> = [Key::Z, Key::X, Key::C, Key::V, Key::B, Key::N]
            .into_iter()
            .map(Button::new)
            .collect();
        let mut p = Pad {
            buttons: six.clone(),
            ..Pad::default()
        };
        assert!(p.repair().is_empty(), "six is allowed");
        p.buttons.push(Button::new(Key::M));
        let fixed = p.repair();
        assert_eq!(p.buttons, six);
        assert!(fixed.iter().any(|f| f.contains("at most 6")), "{fixed:?}");

        let blob = r#"{"buttons":[{"code":55,"label":"FIREBALL"},{"code":49,"label":"  "}]}"#;
        let (p, fixed) = Pad::from_json_noted(blob);
        assert_eq!(p.buttons[0].label, "FIREBA");
        assert_eq!(p.buttons[1].label, "CLEAR");
        assert!(
            fixed.iter().any(|f| f.contains("button 1's label")),
            "the notes are kept for the person: {fixed:?}"
        );
    }

    /// A label that was only ever the key's legend follows a new key; one somebody chose stays.
    #[test]
    fn a_label_follows_its_key_unless_somebody_chose_it() {
        let before = Pad {
            buttons: vec![
                Button::new(Key::Space),
                Button {
                    code: Key::Clear as u8,
                    label: "FIRE".into(),
                },
            ],
            ..Pad::default()
        };
        let mut now = before.clone();
        now.buttons[0].code = Key::Enter as u8;
        now.buttons[1].code = Key::Z as u8;
        now.carry_labels(&before);
        assert_eq!(now.buttons[0].label, "ENTER");
        assert_eq!(now.buttons[1].label, "FIRE");

        // A label changed along with the key is the new one, whatever it says.
        let mut typed = before.clone();
        typed.buttons[0] = Button {
            code: Key::Enter as u8,
            label: "GO".into(),
        };
        typed.carry_labels(&before);
        assert_eq!(typed.buttons[0].label, "GO");
    }

    fn held(state: &ControllerState) -> Vec<u8> {
        (0..64).filter(|c| state.keys & (1 << c) != 0).collect()
    }

    /// With nothing changed a controller does what it always did: the D-pad and the left stick
    /// are the drawn stick, A and B the two buttons, and the rest nothing.
    #[test]
    fn a_controller_follows_the_drawn_pad_until_it_is_told_otherwise() {
        let pad = Pad::default();
        let mut c = ControllerState::default();
        c.control(&pad, 4, true); // A
        assert_eq!(held(&c), vec![Key::Space as u8]);
        c.control(&pad, 4, false);
        c.control(&pad, 5, true); // B
        assert_eq!(held(&c), vec![Key::Clear as u8]);
        c.control(&pad, 5, false);
        c.control(&pad, 6, true); // X: the default pad has two buttons
        assert!(held(&c).is_empty());
        c.control(&pad, 6, false);
        c.control(&pad, 0, true); // D-pad up
        assert_eq!(held(&c), vec![Key::Up as u8]);
        c.control(&pad, 0, false);
        assert!(held(&c).is_empty());

        // The left stick, by how far it leans; the D-pad wins while it is held.
        c.axes(&pad, [0.9, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(held(&c), vec![Key::Right as u8]);
        c.control(&pad, 2, true); // D-pad left
        assert_eq!(held(&c), vec![Key::Left as u8]);
        c.control(&pad, 2, false);
        c.axes(&pad, [0.1, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert!(held(&c).is_empty(), "inside the dead zone");
    }

    /// A control given a key posts that key, whatever the drawn pad does; one given nothing posts
    /// nothing; and the triggers and the right stick, which follow nothing, can be given keys.
    #[test]
    fn any_control_can_be_given_any_key() {
        let mut pad = Pad::default();
        pad.controller.bindings[0] = Binding::Key(Key::W as u8); // D-pad up
        pad.controller.bindings[4] = Binding::Nothing; // A
        pad.controller.bindings[11] = Binding::Key(Key::Enter as u8); // right trigger
        pad.controller.bindings[20] = Binding::Key(Key::Break as u8); // right stick up
        let mut c = ControllerState::default();
        c.control(&pad, 0, true);
        assert_eq!(held(&c), vec![Key::W as u8]);
        c.control(&pad, 0, false);
        c.control(&pad, 4, true);
        assert!(held(&c).is_empty());
        c.control(&pad, 4, false);
        c.axes(&pad, [0.0, 0.0, 0.0, -0.8, 0.0, 0.0, 0.0, 0.7]);
        let mut want = vec![Key::Enter as u8, Key::Break as u8];
        want.sort();
        assert_eq!(held(&c), want);
    }

    /// The pad says what each control follows, so the sheet need not decide it again: the D-pad
    /// its stick's keys, A and B its two buttons, X a button it does not have, and Menu nothing.
    #[test]
    fn the_pad_says_what_each_control_follows() {
        let pad = Pad::default();
        let v: serde_json::Value = serde_json::from_str(&pad.to_json()).unwrap();
        let follows: Vec<i64> = (v["follows"].as_array().unwrap().iter())
            .map(|x| x.as_i64().unwrap())
            .collect();
        assert_eq!(follows.len(), CONTROL_COUNT);
        assert_eq!(follows[0], Key::Up as i64);
        assert_eq!(follows[4], Key::Space as i64);
        assert_eq!(follows[5], Key::Clear as i64);
        assert_eq!(follows[6], -1);
        assert_eq!(follows[14], -1);
        assert_eq!(follows[19], Key::Right as i64);
    }

    /// A trigger or a stick resting near the line does not press and let go over and over: it is
    /// pressed at half way and let go only when it comes back past a third.
    #[test]
    fn an_axis_near_the_line_does_not_chatter() {
        let mut pad = Pad::default();
        pad.controller.bindings[10] = Binding::Key(Key::Z as u8); // left trigger
        let mut c = ControllerState::default();
        let trigger = |c: &mut ControllerState, v: f32| {
            c.axes(&pad, [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, v, 0.0]);
            !held(c).is_empty()
        };
        assert!(!trigger(&mut c, 0.45));
        assert!(trigger(&mut c, 0.5));
        assert!(
            trigger(&mut c, 0.4),
            "held until it comes back past the release"
        );
        assert!(!trigger(&mut c, 0.3));
    }

    /// Binding one of the left stick's directions makes the stick four buttons: the others still
    /// follow the drawn stick, one direction at a time as it leans.
    #[test]
    fn a_left_stick_with_a_direction_of_its_own_is_four_buttons() {
        let mut pad = Pad::default();
        pad.controller.bindings[16] = Binding::Key(Key::Space as u8); // left stick up
        let mut c = ControllerState::default();
        c.axes(&pad, [0.0, -0.9, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(held(&c), vec![Key::Space as u8]);
        c.axes(&pad, [0.9, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(held(&c), vec![Key::Right as u8]);
    }

    /// The hat is the D-pad, for controllers that send it as an axis.
    #[test]
    fn the_hat_is_the_d_pad() {
        let pad = Pad::default();
        let mut c = ControllerState::default();
        c.axes(&pad, [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        assert_eq!(held(&c), vec![Key::Down as u8]);
    }

    /// A controller's bindings round-trip; one that is no key is put back to the drawn pad's, and
    /// a pad stored before the controller could be bound follows the drawn pad throughout.
    #[test]
    fn a_controllers_bindings_are_stored_and_repaired() {
        let mut p = Pad::default();
        p.controller.bindings[3] = Binding::Key(Key::D as u8);
        p.controller.bindings[7] = Binding::Nothing;
        // An edit is an edit to the profile in use.
        p.keep_profiles(&p.clone());
        assert_eq!(Pad::from_json(&p.to_json()), p);

        let (q, fixed) = Pad::from_json_noted(r#"{"controller":[-2,-1,200]}"#);
        assert_eq!(q.controller.bindings[1], Binding::Nothing);
        assert_eq!(q.controller.bindings[2], Binding::Same);
        assert!(fixed.iter().any(|f| f.contains("D-pad left")), "{fixed:?}");
        assert_eq!(Pad::from_json("{}").controller, Controller::default());
    }

    /// The limits travel with the pad, for the sheet to offer.
    #[test]
    fn the_pad_says_its_limits() {
        let v: serde_json::Value = serde_json::from_str(&Pad::default().to_json()).unwrap();
        assert_eq!(v["maxButtons"], MAX_BUTTONS);
        assert_eq!(v["labelMax"], LABEL_MAX);
    }

    /// The picker can only offer keys the matrix has — and offers all of them.
    #[test]
    fn every_assignable_key_is_a_real_one_and_none_is_missing() {
        let offered = assignable();
        assert!(!offered.is_empty());
        for (code, label) in &offered {
            assert!(
                keys::from_code(*code).is_some(),
                "{label} is offered but is not a key"
            );
        }

        // Once each, even though the keyboard draws SHIFT twice.
        let mut codes: Vec<u8> = offered.iter().map(|(c, _)| *c).collect();
        codes.sort_unstable();
        let before = codes.len();
        codes.dedup();
        assert_eq!(codes.len(), before, "a key is offered twice");

        // And every key the drawn keyboard can reach is here, so nothing is unmappable.
        let drawn: std::collections::BTreeSet<u8> = keys::ROWS
            .iter()
            .flat_map(|r| r.iter())
            .map(|c| c.key as u8)
            .collect();
        assert_eq!(codes.len(), drawn.len(), "the picker is missing a key");
    }

    /// The labels are the machine's own, so a button assigned to CLEAR says CLEAR.
    #[test]
    fn a_button_is_named_after_the_key_it_posts() {
        assert_eq!(keys::label_of(Key::Clear as u8), Some("CLEAR"));
        assert_eq!(keys::label_of(Key::Space as u8), Some("SPACE"));
        assert_eq!(keys::label_of(Key::A as u8), Some("A"));
        assert_eq!(Button::new(Key::Break).label, "BREAK");
    }

    /// Nothing the pad can post is outside the matrix, so `codes` is safe to draw from.
    #[test]
    fn every_code_a_pad_posts_is_a_real_key() {
        let p = Pad::default();
        for code in p.codes() {
            assert!(keys::from_code(code).is_some(), "{code}");
            assert!(code < 64, "a mask is a u64, so positions must fit: {code}");
        }
    }
}
