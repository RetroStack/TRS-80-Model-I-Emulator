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
}

/// How opaque the pad is drawn, in percent. The apps' sliders and clamps are held to these by
/// their contract tests.
pub const OPACITY: RangeInclusive<u8> = 20..=100;
/// How large it is drawn, in percent.
pub const SCALE: RangeInclusive<u8> = 70..=140;
/// How far the stick must move before it counts, in percent of its reach.
pub const DEAD_ZONE: RangeInclusive<u8> = 10..=50;

impl Default for Pad {
    fn default() -> Pad {
        Pad {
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
        }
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
        fixed
    }

    pub fn to_json(&self) -> String {
        serde_json::json!({
            "on": self.on,
            "leftHanded": self.left_handed,
            "opacity": self.opacity,
            "scale": self.scale,
            "diagonals": self.diagonals,
            "deadZone": self.dead_zone,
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
            // What the sheet may offer, so neither app writes the limits down again. Read only:
            // a stored pad's are ignored.
            "maxButtons": MAX_BUTTONS,
            "labelMax": LABEL_MAX,
        })
        .to_string()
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

        let mut pad = Pad {
            on: b("on", d.on),
            left_handed: b("leftHanded", d.left_handed),
            opacity: n("opacity", d.opacity),
            scale: n("scale", d.scale),
            diagonals: b("diagonals", d.diagonals),
            dead_zone: n("deadZone", d.dead_zone),
            stick: Stick {
                up: s("up", d.stick.up),
                down: s("down", d.stick.down),
                left: s("left", d.stick.left),
                right: s("right", d.stick.right),
            },
            buttons,
        };
        let fixed = pad.repair();
        (pad, fixed)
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
        };
        assert!(p.validate().is_ok());
        assert_eq!(Pad::from_json(&p.to_json()), p);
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
