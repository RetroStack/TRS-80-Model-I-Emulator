//! The colours every front end draws its window in, by role, for light and dark: Lectern's, one
//! source for the desktop window and both apps. The desktop builds its theme from them, and the
//! phones read them through the mobile crate's theme readout.
//!
//! Every colour that text is drawn in reads at 4.5 : 1 or better on every surface text sits on,
//! in both themes, which `every_text_role_reads_on_every_surface` holds them to.

/// Every role, with its colour on the light theme and on the dark one, as `0xAARRGGBB`.
pub const ROLES: [(&str, u32, u32); 11] = [
    // The window behind everything: panels and bars.
    ("window", 0xFFEC_ECEC, 0xFF1F_1F21),
    // A grouped section's box: a step off the window.
    ("group", 0xFFF7_F7F7, 0xFF2A_2A2C),
    // A button or a pop-up at rest.
    ("control", 0xFFFF_FFFF, 0xFF48_484A),
    // A text field, a list, the code editor: the brightest (or darkest) surface.
    ("field", 0xFFFF_FFFF, 0xFF1C_1C1E),
    // A floating window, a menu, a tooltip.
    ("float", 0xFFF6_F6F6, 0xFF2C_2C2E),
    // Hairlines: separators, a box's edge, a field's border.
    ("line", 0xFFD2_D2D7, 0xFF42_4245),
    ("text", 0xFF1D_1D1F, 0xFFF5_F5F7),
    // Everything that explains rather than says: captions, footers, values, hints.
    ("secondary", 0xFF5E_5E63, 0xFFA1_A1A6),
    // The one accent: the system blue.
    ("accent", 0xFF00_66CC, 0xFF4D_A3FF),
    // Text that warns.
    ("warn", 0xFFA8_4A00, 0xFFFF_9F0A),
    // Text that says something failed.
    ("error", 0xFFC4_0012, 0xFFFF_6B61),
];

/// The colour of `role` in the light theme, or the dark one. A role that is not in [`ROLES`] fails
/// to build where it is asked for as a constant.
pub const fn colour(role: &str, dark: bool) -> u32 {
    let mut i = 0;
    while i < ROLES.len() {
        let (name, light, on_dark) = ROLES[i];
        if same(name, role) {
            return if dark { on_dark } else { light };
        }
        i += 1;
    }
    panic!("no such colour role")
}

/// Whether two names are the same, where a constant can ask.
const fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// How far apart two opaque colours are, as WCAG measures it: 1 for the same, 21 for black on
/// white.
pub fn contrast(fg: u32, bg: u32) -> f32 {
    let (a, b) = (luminance(fg), luminance(bg));
    let (hi, lo) = if a > b { (a, b) } else { (b, a) };
    (hi + 0.05) / (lo + 0.05)
}

fn luminance(c: u32) -> f32 {
    let channel = |shift: u32| {
        let c = ((c >> shift) & 0xFF) as f32 / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every colour text is drawn in reads, in both themes, on every surface text sits on: the
    /// window, a group, a floating window and a field; and a button's label on the control. The
    /// failures were in a warning orange at 2.81:1 on the light panel.
    #[test]
    fn every_text_role_reads_on_every_surface() {
        for dark in [false, true] {
            let theme = if dark { "dark" } else { "light" };
            for role in ["text", "secondary", "warn", "error", "accent"] {
                for surface in ["window", "group", "float", "field"] {
                    let ratio = contrast(colour(role, dark), colour(surface, dark));
                    assert!(
                        ratio >= 4.5,
                        "{theme}: {role} is {ratio:.2}:1 on the {surface}"
                    );
                }
            }
            let label = contrast(colour("text", dark), colour("control", dark));
            assert!(label >= 4.5, "{theme}: a button's label is {label:.2}:1");
            assert_ne!(colour("secondary", dark), colour("text", dark), "{theme}");
        }
    }

    /// Each role is named once, and every colour is opaque.
    #[test]
    fn each_role_is_named_once_and_opaque() {
        for (i, (name, light, dark)) in ROLES.iter().enumerate() {
            assert!(!ROLES[..i].iter().any(|(n, ..)| n == name), "{name} twice");
            assert_eq!(light >> 24, 0xFF, "{name} on light");
            assert_eq!(dark >> 24, 0xFF, "{name} on dark");
        }
    }

    /// Black on white is 21:1 and a colour on itself 1:1, so the measure is WCAG's.
    #[test]
    fn contrast_is_measured_as_wcag_does() {
        assert!((contrast(0xFF00_0000, 0xFFFF_FFFF) - 21.0).abs() < 0.01);
        assert!((contrast(0xFF12_3456, 0xFF12_3456) - 1.0).abs() < 0.001);
    }
}
