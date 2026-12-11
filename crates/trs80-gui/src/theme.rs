//! The window's look, after Lectern's (the owner's macOS app for document cameras): a few colour
//! roles in light and dark, the type scale and spacing of a native form, rounded controls, and
//! the system blue as the one accent.
//!
//! Everything reads its colours from here, through egui's [`Visuals`] or the roles below, so a
//! light window and a dark one are the same drawing. What the window draws of the machine — the
//! screen, its phosphor, the lamps, the replica keys — keeps its own inks: they are pictures of
//! things, not chrome.
//!
//! Every text role clears 4.5:1 on every surface it is drawn on, in both themes, the floor WCAG
//! sets for text; `theme_text_reads_in_both_themes` holds them to it, and the assembler's palette
//! with them. `WARN` stays for fills, a dot or the band behind a line: as text it measured 2.81:1
//! on the light panel.
//!
//! The palette, the spacing and the radii are Arduino_Workbench's translation of Lectern into
//! this same egui, carried back: its window was first copied from this one.
//!
//! The fonts are the system's own on macOS, read from `/System/Library/Fonts` when the window
//! opens and never shipped: SF Pro for text, Menlo for code, and Helvetica Neue Medium where a
//! heading is set in bold, since egui draws only a variable font's default face. Each file is
//! checked before egui gets it, because egui panics on one it cannot read; a font that fails, and
//! every system that is not a Mac, gets egui's own fonts. The tests draw with egui's own on every
//! system, so a layout measured on a Mac is the one measured in CI.

use egui::{Color32, CornerRadius, FontFamily, FontId, Shadow, Stroke, TextStyle, Theme, Visuals};
use std::sync::Arc;
use trs80_asm::hl::{self, Kind};
use trs80_host::screen;

/// One theme's colours, by role.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Palette {
    /// The window behind everything: panels and bars.
    pub(crate) window: Color32,
    /// A grouped section's box: a step off the window.
    pub(crate) group: Color32,
    /// A button or a pop-up at rest.
    pub(crate) control: Color32,
    /// A text field, a list, the code editor: the brightest (or darkest) surface.
    pub(crate) field: Color32,
    /// A floating window, a menu, a tooltip.
    pub(crate) float: Color32,
    /// Hairlines: separators, a box's edge, a field's border.
    pub(crate) line: Color32,
    pub(crate) text: Color32,
    /// Everything that explains rather than says: captions, footers, values, hints.
    pub(crate) secondary: Color32,
    /// The one accent: the system blue.
    pub(crate) accent: Color32,
    /// Text that warns.
    pub(crate) warn: Color32,
    /// Text that says something failed.
    pub(crate) error: Color32,
}

/// The light theme.
pub(crate) const LIGHT: Palette = Palette {
    window: Color32::from_rgb(0xEC, 0xEC, 0xEC),
    group: Color32::from_rgb(0xF7, 0xF7, 0xF7),
    control: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    field: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    float: Color32::from_rgb(0xF6, 0xF6, 0xF6),
    line: Color32::from_rgb(0xD2, 0xD2, 0xD7),
    text: Color32::from_rgb(0x1D, 0x1D, 0x1F),
    secondary: Color32::from_rgb(0x5E, 0x5E, 0x63),
    accent: Color32::from_rgb(0x00, 0x66, 0xCC),
    warn: Color32::from_rgb(0xA8, 0x4A, 0x00),
    error: Color32::from_rgb(0xC4, 0x00, 0x12),
};

/// The dark theme.
pub(crate) const DARK: Palette = Palette {
    window: Color32::from_rgb(0x1F, 0x1F, 0x21),
    group: Color32::from_rgb(0x2A, 0x2A, 0x2C),
    control: Color32::from_rgb(0x48, 0x48, 0x4A),
    field: Color32::from_rgb(0x1C, 0x1C, 0x1E),
    float: Color32::from_rgb(0x2C, 0x2C, 0x2E),
    line: Color32::from_rgb(0x42, 0x42, 0x45),
    text: Color32::from_rgb(0xF5, 0xF5, 0xF7),
    secondary: Color32::from_rgb(0xA1, 0xA1, 0xA6),
    accent: Color32::from_rgb(0x4D, 0xA3, 0xFF),
    warn: Color32::from_rgb(0xFF, 0x9F, 0x0A),
    error: Color32::from_rgb(0xFF, 0x6B, 0x61),
};

impl Palette {
    /// The palette `visuals` were made from.
    pub(crate) fn of(visuals: &Visuals) -> &'static Palette {
        if visuals.dark_mode {
            &DARK
        } else {
            &LIGHT
        }
    }
}

/// Where the fonts come from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Fonts {
    /// The system's own where there are any (macOS), else egui's.
    System,
    /// egui's own, on every system: what the tests draw with.
    Builtin,
}

/// The family headings are set in: bold where the system has a bold face, else the text's.
const BOLD: &str = "bold";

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

/// Ordinary text.
pub(crate) fn text(v: &Visuals) -> Color32 {
    Palette::of(v).text
}

/// Text that says less than the text around it. egui's weak text is the text colour at 0.6
/// alpha, about 2.9:1; this reads at 4.5:1 or better, and the visuals make it what `weak()`
/// draws.
pub(crate) fn secondary(v: &Visuals) -> Color32 {
    Palette::of(v).secondary
}

/// Something to look twice at: a file about to be replaced, a question before something
/// cannot be undone, a setting the window had to change.
pub(crate) fn warn(v: &Visuals) -> Color32 {
    Palette::of(v).warn
}

/// Something that failed. Never alone: a failure says so in words as well.
pub(crate) fn error(v: &Visuals) -> Color32 {
    Palette::of(v).error
}

/// Something in progress that is not the person's doing, such as an agent at the machine, and
/// a link.
pub(crate) fn accent(v: &Visuals) -> Color32 {
    Palette::of(v).accent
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

/// The look installed on `ctx`: the fonts, the text sizes and both themes' visuals and spacing.
/// The window installs it as it opens, before its first frame; which theme shows stays the
/// system's.
pub(crate) fn apply(ctx: &egui::Context, fonts: Fonts) {
    ctx.set_fonts(font_definitions(fonts));
    styles(ctx);
}

/// Both themes' styles, without the fonts. A style names the bold family, which egui knows only
/// from the frame after [`apply`] gave it the fonts, so a test that installs the look in the
/// middle of a frame does this a frame later (`testkit::themed`).
pub(crate) fn styles(ctx: &egui::Context) {
    for theme in [Theme::Light, Theme::Dark] {
        ctx.set_style_of(theme, style(theme));
    }
}

/// One theme's whole style: the text sizes, the spacing, the visuals.
pub(crate) fn style(theme: Theme) -> egui::Style {
    let mut style = egui::Style {
        visuals: visuals(theme == Theme::Dark),
        ..Default::default()
    };
    style.text_styles = [
        (TextStyle::Small, caption()),
        (TextStyle::Body, FontId::proportional(13.0)),
        (TextStyle::Button, FontId::proportional(13.0)),
        (TextStyle::Monospace, FontId::monospace(12.0)),
        (TextStyle::Heading, FontId::new(17.0, bold())),
    ]
    .into();
    let s = &mut style.spacing;
    s.item_spacing = egui::vec2(8.0, 4.0);
    s.button_padding = egui::vec2(8.0, 3.0);
    s.interact_size = egui::vec2(40.0, 22.0);
    s.menu_margin = egui::Margin::same(6);
    s.window_margin = egui::Margin::same(12);
    s.indent = 18.0;
    s.combo_width = 120.0;
    style.interaction.tooltip_delay = 0.35;
    style
}

/// One theme's visuals, from its [`Palette`].
pub(crate) fn visuals(dark: bool) -> Visuals {
    let p = if dark { &DARK } else { &LIGHT };
    let mut v = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    // 4 rather than Lectern's 6: egui rounds a checkbox's 14-point box with the same radius as a
    // button, and at 6 the box came out as round as a radio button.
    let radius = CornerRadius::same(4);
    // Opaque shades of the control, a step and two towards the text, so hovered and pressed are
    // told from rest without the window showing through.
    let (towards, steps) = match dark {
        true => (Color32::WHITE, [0.045, 0.09]),
        false => (Color32::BLACK, [0.06, 0.14]),
    };
    let hover = |c: Color32| c.lerp_to_gamma(towards, steps[0]);
    let press = |c: Color32| c.lerp_to_gamma(towards, steps[1]);
    let edge = if dark {
        Stroke::NONE
    } else {
        Stroke::new(1.0_f32, Color32::from_rgb(0xC8, 0xC8, 0xCC))
    };
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.window;
    w.noninteractive.weak_bg_fill = p.group;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.line);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text);
    w.noninteractive.corner_radius = radius;
    for (state, fill) in [
        (&mut w.inactive, p.control),
        (&mut w.hovered, hover(p.control)),
        (&mut w.active, press(p.control)),
        (&mut w.open, hover(p.control)),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = edge;
        state.fg_stroke = Stroke::new(1.0_f32, p.text);
        state.corner_radius = radius;
        state.expansion = 0.0;
    }
    v.selection.bg_fill = p.accent.gamma_multiply(0.28);
    v.selection.stroke = Stroke::new(1.0_f32, p.accent);
    v.hyperlink_color = p.accent;
    v.weak_text_color = Some(p.secondary);
    v.faint_bg_color = if dark {
        Color32::from_rgb(0x26, 0x26, 0x28)
    } else {
        Color32::from_rgb(0xF2, 0xF2, 0xF4)
    };
    v.extreme_bg_color = p.field;
    v.text_edit_bg_color = Some(p.field);
    v.code_bg_color = if dark {
        Color32::from_rgb(0x2C, 0x2C, 0x2E)
    } else {
        Color32::from_rgb(0xF2, 0xF2, 0xF5)
    };
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.error;
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    v.window_fill = p.float;
    v.window_stroke = Stroke::new(1.0_f32, p.line);
    v.window_shadow = Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 110 } else { 50 }),
    };
    v.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 12,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 90 } else { 40 }),
    };
    v.panel_fill = p.window;
    v.collapsing_header_frame = false;
    v.striped = false;
    v.slider_trailing_fill = true;
    v.disabled_alpha = 0.45;
    v
}

/// The family headings are set in.
pub(crate) fn bold() -> FontFamily {
    FontFamily::Name(BOLD.into())
}

/// A caption, a footer, a scope line: 10 points.
pub(crate) fn caption() -> FontId {
    FontId::proportional(10.0)
}

/// A system font file and its face, as egui takes it.
struct Face {
    path: &'static str,
    index: u32,
}

/// SF Pro, Menlo and Helvetica Neue Medium, where macOS keeps them.
const SYSTEM: [(&str, Face); 3] = [
    (
        "SF Pro",
        Face {
            path: "/System/Library/Fonts/SFNS.ttf",
            index: 0,
        },
    ),
    (
        "Menlo",
        Face {
            path: "/System/Library/Fonts/Menlo.ttc",
            index: 0,
        },
    ),
    (
        "Helvetica Neue Medium",
        Face {
            path: "/System/Library/Fonts/HelveticaNeue.ttc",
            index: 10,
        },
    ),
];

/// A font file's bytes and its face, when the file is there and egui can read that face.
fn readable(face: &Face) -> Option<egui::FontData> {
    let bytes = std::fs::read(face.path).ok()?;
    ab_glyph::FontRef::try_from_slice_and_index(&bytes, face.index).ok()?;
    let mut data = egui::FontData::from_owned(bytes);
    data.index = face.index;
    Some(data)
}

/// The fonts egui draws with: egui's own, with the system's in front of them on a Mac, and the
/// bold family named [`BOLD`] in every case.
pub(crate) fn font_definitions(fonts: Fonts) -> egui::FontDefinitions {
    let mut defs = egui::FontDefinitions::default();
    let builtin = defs.families[&FontFamily::Proportional].clone();
    defs.families.insert(bold(), builtin);
    if fonts == Fonts::Builtin || !cfg!(target_os = "macos") {
        return defs;
    }
    let [(sans, sans_face), (mono, mono_face), (heavy, heavy_face)] = SYSTEM;
    let put = |defs: &mut egui::FontDefinitions, name: &str, face: &Face, family: FontFamily| {
        let Some(data) = readable(face) else {
            return false;
        };
        defs.font_data.insert(name.to_owned(), Arc::new(data));
        defs.families
            .entry(family)
            .or_default()
            .insert(0, name.to_owned());
        true
    };
    let sans_read = put(&mut defs, sans, &sans_face, FontFamily::Proportional);
    put(&mut defs, mono, &mono_face, FontFamily::Monospace);
    // Bold falls back to SF Pro, then egui's, when Helvetica Neue cannot be read.
    if sans_read {
        defs.families
            .entry(bold())
            .or_default()
            .insert(0, sans.to_owned());
    }
    put(&mut defs, heavy, &heavy_face, bold());
    defs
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

    /// Every text colour reads, in both themes, on every surface text sits on: the window, a
    /// group, a floating window and a field, and a button's label on the control. The failures
    /// were in `WARN` orange at 2.81:1 on the light panel; "agent running" and "modified" had
    /// their own colours, and egui's weak text, the text colour at 0.6 alpha, measured about
    /// 2.9:1.
    #[test]
    fn theme_text_reads_in_both_themes() {
        use trs80_asm::hl::Kind;
        for (dark, p) in [(false, &LIGHT), (true, &DARK)] {
            let theme = if dark { "dark" } else { "light" };
            let v = visuals(dark);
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
                ("window", p.window),
                ("group", p.group),
                ("float", p.float),
                ("field", p.field),
            ] {
                for (role, colour) in roles {
                    let ratio = contrast(colour, fill);
                    assert!(
                        ratio >= 4.5,
                        "{theme}: {role} is {ratio:.2}:1 on the {fill_name}"
                    );
                }
            }
            let ratio = contrast(text(&v), p.control);
            assert!(ratio >= 4.5, "{theme}: a button's label is {ratio:.2}:1");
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

    /// A control's states are told from its rest on the window in both themes: hovered, pressed
    /// and open each 1.1:1 or more from rest, and pressed from hovered. Each fill is opaque, so
    /// the window under it cannot wash it out.
    #[test]
    fn a_controls_states_are_told_from_its_rest() {
        for dark in [false, true] {
            let v = visuals(dark);
            let w = &v.widgets;
            let on = |c: Color32| {
                let [r, g, b] = over(c, v.panel_fill);
                Color32::from_rgb(r, g, b)
            };
            let rest = on(w.inactive.weak_bg_fill);
            for (state, look) in [
                ("hovered", &w.hovered),
                ("pressed", &w.active),
                ("open", &w.open),
            ] {
                for fill in [look.bg_fill, look.weak_bg_fill] {
                    assert!(fill.is_opaque(), "dark={dark}: {state} is {fill:?}");
                }
                let ratio = contrast(on(look.weak_bg_fill), rest);
                assert!(
                    ratio >= 1.1,
                    "dark={dark}: {state} is {ratio:.2}:1 from rest"
                );
            }
            let ratio = contrast(on(w.active.weak_bg_fill), on(w.hovered.weak_bg_fill));
            assert!(
                ratio >= 1.1,
                "dark={dark}: pressed is {ratio:.2}:1 from hovered"
            );
        }
    }

    /// The visuals are the palette's: what egui draws with is what the roles say, and the
    /// palette of a theme's visuals is that theme's.
    #[test]
    fn the_visuals_carry_the_palette() {
        use egui::CornerRadius;
        for (dark, p) in [(false, &LIGHT), (true, &DARK)] {
            let v = visuals(dark);
            assert_eq!(v.dark_mode, dark);
            assert_eq!(v.panel_fill, p.window);
            assert_eq!(v.window_fill, p.float);
            assert_eq!(v.extreme_bg_color, p.field);
            assert_eq!(v.hyperlink_color, p.accent);
            assert_eq!(v.warn_fg_color, p.warn);
            assert_eq!(v.error_fg_color, p.error);
            assert_eq!(v.weak_text_color, Some(p.secondary));
            assert_eq!(v.widgets.inactive.corner_radius, CornerRadius::same(4));
            assert_eq!(v.menu_corner_radius, CornerRadius::same(8));
            assert_eq!(v.window_corner_radius, CornerRadius::same(10));
            assert_eq!(Palette::of(&v), p);
        }
    }

    /// A checkbox is drawn as a rounded square, not a circle: its corners leave straight edges
    /// between them at the size egui draws it. At a radius of 6 the 14-point box came out as
    /// round as a radio button, and an unticked "fitted" read as an empty choice among radio rows.
    #[test]
    fn a_checkbox_stays_square_beside_a_radio_button() {
        for theme in [Theme::Light, Theme::Dark] {
            let style = style(theme);
            let box_side = style.spacing.icon_width;
            for (state, look) in [
                ("at rest", &style.visuals.widgets.inactive),
                ("hovered", &style.visuals.widgets.hovered),
                ("pressed", &style.visuals.widgets.active),
            ] {
                let corners = 2.0 * f32::from(look.corner_radius.nw);
                assert!(
                    corners <= 0.6 * box_side,
                    "{theme:?} {state}: corners of {corners} leave no straight edge on a \
                     {box_side}-point box"
                );
            }
        }
    }

    /// The installed style has both themes, the type scale, the spacing and the quicker
    /// tooltips, and the bold family exists whichever fonts were asked for: a frame lays out a
    /// heading in it, which would panic if the family had no font.
    #[test]
    fn the_style_is_installed_for_both_themes() {
        let ctx = egui::Context::default();
        apply(&ctx, Fonts::Builtin);
        for theme in [Theme::Light, Theme::Dark] {
            ctx.set_theme(theme);
            let style = ctx.style();
            assert_eq!(style.visuals.dark_mode, theme == Theme::Dark);
            assert_eq!(style.text_styles[&TextStyle::Body].size, 13.0);
            assert_eq!(style.text_styles[&TextStyle::Small].size, 10.0);
            assert_eq!(style.spacing.item_spacing, egui::vec2(8.0, 4.0));
            assert_eq!(style.interaction.tooltip_delay, 0.35);
        }
        for fonts in [Fonts::Builtin, Fonts::System] {
            assert!(font_definitions(fonts).families.contains_key(&bold()));
        }
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.heading("TRS-80");
                ui.label(egui::RichText::new("READY").font(caption()));
                ui.monospace("LD A,(HL)");
            });
        });
    }

    /// On a Mac the system's fonts are read and put in front of egui's, and a frame draws with
    /// them. Elsewhere there are none to read, and egui's own are kept.
    #[test]
    fn the_system_fonts_are_read_where_there_are_any() {
        let defs = font_definitions(Fonts::System);
        let first = |family: FontFamily| defs.families[&family][0].clone();
        if cfg!(target_os = "macos") && std::path::Path::new(SYSTEM[0].1.path).is_file() {
            assert_eq!(first(FontFamily::Proportional), "SF Pro");
            assert_eq!(first(FontFamily::Monospace), "Menlo");
            assert_eq!(first(bold()), "Helvetica Neue Medium");
            let ctx = egui::Context::default();
            ctx.set_fonts(defs);
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.label(egui::RichText::new("READY").font(FontId::new(13.0, bold())));
                    ui.monospace("LD A,(HL)");
                });
            });
        } else {
            assert_eq!(
                defs.font_data.len(),
                egui::FontDefinitions::default().font_data.len()
            );
        }
    }

    /// A file that is missing, or not a font, is never handed to egui, which would panic on it.
    #[test]
    fn a_font_that_cannot_be_read_is_left_out() {
        let dir = crate::testkit::Scratch::new("theme-font");
        let junk = dir.0.join("junk.ttf");
        std::fs::write(&junk, b"not a font").unwrap();
        let leaked: &'static str = Box::leak(junk.to_string_lossy().into_owned().into_boxed_str());
        assert!(readable(&Face {
            path: leaked,
            index: 0
        })
        .is_none());
        assert!(readable(&Face {
            path: "/nowhere/at/all.ttf",
            index: 0
        })
        .is_none());
    }

    /// A harness that calls `testkit::themed` lays out with the window's look by the time `run`
    /// returns, so a fit test measures the window people see rather than egui's defaults.
    #[test]
    fn a_themed_harness_measures_with_the_look() {
        let mut seen = 0.0;
        let mut harness = egui_kittest::Harness::builder().build_ui(|ui| {
            crate::testkit::themed(ui);
            seen = ui.style().spacing.interact_size.y;
            // In the bold family once the style names it, which panics if egui has no font
            // for it yet.
            ui.heading("Disk");
        });
        harness.run();
        drop(harness);
        assert_eq!(seen, 22.0, "egui's own is 18");
    }
}
