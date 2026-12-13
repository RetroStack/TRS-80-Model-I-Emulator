//! The colours both apps draw their lamps and their highlights in, by role, for light and dark.
//!
//! They were written in Kotlin and again in Swift, with nothing holding the two together. The
//! values are measured rather than chosen; each app's theme says why. The lamp ramp clears 3 : 1
//! against the surface it sits on, and the activity amber is the darkest amber that does on light
//! and the brightest on dark.
//!
//! Keyed by role, so that a role can be added without a readout of its own. The window's own roles,
//! Lectern's, are `trs80_host::palette`'s, which the desktop draws with too, and are served here
//! beside these.

use serde_json::{Map, Value};

/// Every role, with its colour on a light surface and on a dark one, as `0xAARRGGBB`.
pub const ROLES: [(&str, u32, u32); 4] = [
    // Activity: a drive light is yellow, and pure yellow is invisible on a light surface.
    ("flash", 0xFF9E_7400, 0xFFFF_C83C),
    // A lamp whose card is fitted and live. On dark it is the screen's own green.
    ("lamp_live", 0xFF0A_7A33, 0xFF66_FF88),
    // A lamp asking to be looked at.
    ("lamp_attention", 0xFF7A_1200, 0xFFFF_9048),
    // Around the picture, filling the screen box to the phone's edges. The tube is black whatever
    // the game draws, and in a black surround a black screen had no edge to see.
    ("surround", 0xFF8E_8E93, 0xFF5C_5C60),
];

/// The roles as JSON, these and the window's: `{"light": {role: colour}, "dark": {role: colour}}`.
pub fn json() -> String {
    let mode = |dark: bool| -> Map<String, Value> {
        (ROLES.iter())
            .chain(trs80_host::palette::ROLES.iter())
            .map(|&(role, light, on_dark)| {
                (
                    role.to_string(),
                    Value::from(if dark { on_dark } else { light }),
                )
            })
            .collect()
    };
    serde_json::json!({ "light": mode(false), "dark": mode(true) }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lit lamp on dark is the green the screen turns when the phosphor is green: one colour,
    /// whichever draws it.
    #[test]
    fn a_live_lamp_on_dark_is_the_screens_green() {
        let [r, g, b] = trs80_host::screen::GREEN;
        let green = 0xFF00_0000 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
        assert_eq!(ROLES[1], ("lamp_live", 0xFF0A_7A33, green));
    }

    /// The surround is told from the black tube in both modes: at least the 3 : 1 that the
    /// boundary of a control needs, so the screen's edges show at a glance.
    #[test]
    fn the_surround_stands_off_a_black_screen() {
        let (_, light, dark) = ROLES.iter().find(|r| r.0 == "surround").copied().unwrap();
        for (mode, c) in [("light", light), ("dark", dark)] {
            let ratio = trs80_host::palette::contrast(c, 0xFF00_0000);
            assert!(ratio >= 3.0, "{mode}: {ratio:.2} : 1 against black");
        }
    }

    /// Every role, these and the window's, is in both modes, once, as an opaque colour.
    #[test]
    fn every_role_has_a_colour_for_light_and_for_dark() {
        let v: Value = serde_json::from_str(&json()).unwrap();
        for mode in ["light", "dark"] {
            let m = v[mode].as_object().unwrap();
            let palette = trs80_host::palette::ROLES;
            assert_eq!(
                m.len(),
                ROLES.len() + palette.len(),
                "{mode}: a role named twice"
            );
            for (role, ..) in ROLES.iter().chain(palette.iter()) {
                let c = m[*role].as_u64().unwrap();
                assert_eq!(c >> 24, 0xFF, "{mode} {role} is not opaque");
            }
        }
    }
}
