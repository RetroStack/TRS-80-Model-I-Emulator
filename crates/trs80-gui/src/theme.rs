//! The window's colours by role, read from the current theme: text, secondary, warn, error and
//! accent.
//!
//! Every one of them clears 4.5:1 against the panel, window and text-field fills of both of
//! egui's themes, the floor WCAG sets for text; `theme_text_reads_in_both_themes` holds them to
//! it, and the assembler's palette with them. `WARN` stays for fills, a dot or the band behind a
//! line: as text it measured 2.81:1 on the light panel.

use egui::{Color32, Visuals};
use trs80_asm::hl::{self, Kind};
use trs80_host::screen;

/// A fill for anything to look twice at: a dot, a badge, the band behind a line. Not for text:
/// on the light panel it measured 2.81:1, and [`warn`] is the text colour.
pub(crate) const WARN: Color32 = Color32::from_rgb(220, 120, 60);

/// The visible phosphor colour, [`screen::PHOSPHOR`]: a P4 white-ish tube, warmed very slightly.
/// The picture is coloured by [`screen::shade`]; the tests check it against this.
#[cfg(test)]
pub(crate) const PHOSPHOR: Color32 = rgb(screen::PHOSPHOR);

/// The green-screen conversion, [`screen::GREEN`], for anyone who had a monitor rather than a
/// television.
pub(crate) const GREEN: Color32 = rgb(screen::GREEN);

/// Round the screen: the near-black of a tube's bezel, so the picture's own black reads as the
/// glass.
pub(crate) const SURROUND: Color32 = Color32::from_gray(16);

const fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// What each kind of assembler run is drawn in: [`hl::LIGHT`] or [`hl::DARK`], the phones'
/// palette too. The register pills take theirs from it.
///
/// `Punct` and `Name` take the ordinary text colour, which the tables leave unset. `Bad` takes
/// this window's error colour, the one the error text under the editor is in, rather than the
/// table's: the caret and the message it belongs to should be the same red.
pub(crate) fn syntax(v: &Visuals, kind: Kind) -> Color32 {
    match kind {
        Kind::Bad => error(v),
        Kind::Punct | Kind::Name => text(v),
        _ => {
            let table = if v.dark_mode { &hl::DARK } else { &hl::LIGHT };
            let c = table[kind as usize];
            Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
        }
    }
}

/// Ordinary text: the theme's own.
pub(crate) fn text(v: &Visuals) -> Color32 {
    v.text_color()
}

/// Text that says less than the text around it. egui's weak text is the text colour at 0.6
/// alpha, about 2.9:1; this is the dimmest grey above 4.5:1 in each theme, and [`install`]
/// makes it what `weak()` draws.
pub(crate) fn secondary(v: &Visuals) -> Color32 {
    if v.dark_mode {
        Color32::from_gray(132)
    } else {
        Color32::from_gray(110)
    }
}

/// Something to look twice at: a file about to be replaced, a question before something
/// cannot be undone, a setting the window had to change.
pub(crate) fn warn(v: &Visuals) -> Color32 {
    if v.dark_mode {
        Color32::from_rgb(0xFF, 0xA0, 0x60)
    } else {
        Color32::from_rgb(0xA3, 0x3A, 0x00)
    }
}

/// Something that failed. Never alone: a failure says so in words as well.
pub(crate) fn error(v: &Visuals) -> Color32 {
    if v.dark_mode {
        Color32::from_rgb(0xFF, 0x7B, 0x72)
    } else {
        Color32::from_rgb(0xB3, 0x26, 0x1E)
    }
}

/// Something in progress that is not the person's doing, such as an agent at the machine.
pub(crate) fn accent(v: &Visuals) -> Color32 {
    if v.dark_mode {
        Color32::from_rgb(0x60, 0xC0, 0xFF)
    } else {
        Color32::from_rgb(0x0B, 0x5C, 0xAD)
    }
}

/// What a status line says something in: the error colour when it failed, ordinary text when it
/// did not. The editor's bar and the chat's settings each picked it by hand.
pub(crate) fn said(v: &Visuals, failed: bool) -> Color32 {
    if failed {
        error(v)
    } else {
        text(v)
    }
}

/// Once, as the window opens: weak text in both themes is [`secondary`], so every `weak()` in
/// the window reads.
pub(crate) fn install(ctx: &egui::Context) {
    ctx.all_styles_mut(|s| s.visuals.weak_text_color = Some(secondary(&s.visuals)));
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn channel(c: u8) -> f32 {
        let c = c as f32 / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    /// `Color32` is premultiplied, so a partly transparent colour is laid over its background
    /// before it is measured.
    pub(crate) fn over(fg: Color32, bg: Color32) -> [u8; 3] {
        let a = 1.0 - fg.a() as f32 / 255.0;
        [
            (fg.r() as f32 + bg.r() as f32 * a) as u8,
            (fg.g() as f32 + bg.g() as f32 * a) as u8,
            (fg.b() as f32 + bg.b() as f32 * a) as u8,
        ]
    }

    pub(crate) fn luminance(c: [u8; 3]) -> f32 {
        0.2126 * channel(c[0]) + 0.7152 * channel(c[1]) + 0.0722 * channel(c[2])
    }

    pub(crate) fn contrast(fg: Color32, bg: Color32) -> f32 {
        let (a, b) = (luminance(over(fg, bg)), luminance([bg.r(), bg.g(), bg.b()]));
        let (hi, lo) = if a > b { (a, b) } else { (b, a) };
        (hi + 0.05) / (lo + 0.05)
    }

    /// Every text colour reads, in both themes, on every fill text sits on. The failures were
    /// in `WARN` orange at 2.81:1 on the light panel; "agent running" and "modified" had their
    /// own colours, and egui's weak text, the text colour at 0.6 alpha, measured about 2.9:1.
    #[test]
    fn theme_text_reads_in_both_themes() {
        use trs80_asm::hl::Kind;
        for v in [Visuals::light(), Visuals::dark()] {
            let theme = if v.dark_mode { "dark" } else { "light" };
            let mut v = v;
            v.weak_text_color = Some(secondary(&v));
            let roles = [
                ("text", text(&v)),
                ("secondary", secondary(&v)),
                ("weak text as installed", v.weak_text_color()),
                ("warn", warn(&v)),
                ("error", error(&v)),
                ("accent", accent(&v)),
            ];
            let kinds = [
                Kind::Label,
                Kind::Mnemonic,
                Kind::Directive,
                Kind::Register,
                Kind::Condition,
                Kind::Number,
                Kind::Text,
                Kind::Comment,
                Kind::Punct,
                Kind::Name,
                Kind::Bad,
            ];
            for (fill_name, fill) in [
                ("panel", v.panel_fill),
                ("window", v.window_fill),
                ("text field", v.extreme_bg_color),
            ] {
                for (role, colour) in roles {
                    let ratio = contrast(colour, fill);
                    assert!(
                        ratio >= 4.5,
                        "{theme}: {role} is {ratio:.2}:1 on the {fill_name}"
                    );
                }
            }
            for kind in kinds {
                let ratio = contrast(syntax(&v, kind), v.extreme_bg_color);
                assert!(
                    ratio >= 4.5,
                    "{theme}: the editor's {kind:?} is {ratio:.2}:1"
                );
            }
            assert_ne!(
                secondary(&v),
                text(&v),
                "{theme}: secondary is told from text"
            );
        }
    }
}
