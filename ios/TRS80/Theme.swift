import SwiftUI
import TRS80Core

/// The colours, and the two decisions in them that are not taste.
///
/// **The lamp ramp is measured.** Four levels have to be tellable apart on a 20 pt icon
/// with no words beside it, which is the case the WCAG 3 : 1 floor for non-text graphics
/// exists for. The obvious ramp — secondary, primary, bold, warning — fails it: a bold
/// style changes colour and not weight, and a warning orange is a luminance twin of
/// secondary text on a light background. So the four are explicit, and `live` and
/// `attention` are held further apart than the rest, because green against red is exactly
/// the pair a deuteranope cannot separate and brightness has to do that work alone.
///
/// **The activity amber is forced.** A drive light is yellow, and pure yellow measures
/// 1.01 : 1 against a light surface — invisible, not merely weak. `#9E7400` is the darkest
/// amber that clears the floor on light and `#FFC83C` the brightest on dark.
///
/// **The window's colours are Lectern's,** the desktop's own (`trs80_host::palette`), where every
/// colour text is drawn in clears 4.5 : 1 on every surface it sits on, in both themes.
enum Palette {

    /// The colours the library serves by role (`theme.rs`), for light and dark: what each role
    /// falls back on when it cannot answer. A contract test holds these to the library's.
    private static let fallback: [String: (light: UInt32, dark: UInt32)] = [
        "flash": (0xFF9E_7400, 0xFFFF_C83C),
        "lamp_live": (0xFF0A_7A33, 0xFF66_FF88),
        "lamp_attention": (0xFF7A_1200, 0xFFFF_9048),
        "surround": (0xFF8E_8E93, 0xFF5C_5C60),
        // The window's roles, Lectern's, which the desktop draws with too (`trs80_host::palette`).
        "window": (0xFFEC_ECEC, 0xFF1F_1F21),
        "group": (0xFFF7_F7F7, 0xFF2A_2A2C),
        "control": (0xFFFF_FFFF, 0xFF48_484A),
        "field": (0xFFFF_FFFF, 0xFF1C_1C1E),
        "float": (0xFFF6_F6F6, 0xFF2C_2C2E),
        "line": (0xFFD2_D2D7, 0xFF42_4245),
        "text": (0xFF1D_1D1F, 0xFFF5_F5F7),
        "secondary": (0xFF5E_5E63, 0xFFA1_A1A6),
        "accent": (0xFF00_66CC, 0xFF4D_A3FF),
        "warn": (0xFFA8_4A00, 0xFFFF_9F0A),
        "error": (0xFFC4_0012, 0xFFFF_6B61),
    ]

    /// The roles, read once: each mode's colours by role.
    private static let roles: [String: [String: NSNumber]] = {
        let top = Readout.object("theme", Native.takingString(trs80_text(nil, Native.Text.theme.rawValue, 0, 0))) ?? [:]
        return top.compactMapValues { $0 as? [String: NSNumber] }
    }()

    private static func role(_ name: String, dark: Bool) -> Color {
        let fall = fallback[name]!
        // Through `NSNumber`: these are above `Int32.max`, as the syntax palette's are.
        let served = roles[dark ? "dark" : "light"]?[name].map { UInt32(truncatingIfNeeded: $0.uint64Value) }
        return Color(argb: served ?? (dark ? fall.dark : fall.light))
    }

    /// A role as a colour that follows the system's appearance: the light one or the dark one.
    private static func adaptive(_ name: String) -> Color {
        Color(UIColor { traits in
            UIColor(role(name, dark: traits.userInterfaceStyle == .dark))
        })
    }

    /// The window behind everything: panels, bars and sheets.
    static let window = adaptive("window")
    /// A grouped section's box: a step off the window.
    static let group = adaptive("group")
    /// Hairlines: separators, a box's edge.
    static let line = adaptive("line")
    /// The one accent, which the app is tinted with.
    static let accent = adaptive("accent")
    /// Text that warns.
    static let warn = adaptive("warn")
    /// Text that says something failed.
    static let error = adaptive("error")

    /// Activity. See the note above about why this is amber and not yellow.
    static func flash(_ dark: Bool) -> Color { role("flash", dark: dark) }

    /// Around the picture: the screen box and the rail beside it, so the black tube has an edge.
    static let surround = adaptive("surround")

    /// The colour a lamp burns at, before activity is taken into account.
    static func lamp(_ level: Lamp.Level, dark: Bool) -> Color {
        switch level {
        // Ghosted much harder than a "disabled" alpha. 0.3 is what makes fitted and
        // not-fitted read apart at 20 pt, which 0.6 never quite did.
        case .absent: .primary.opacity(0.30)
        case .idle: .primary
        case .live: role("lamp_live", dark: dark)
        case .attention: role("lamp_attention", dark: dark)
        }
    }

    /// The bar the controls sit on: the window's colour, as the desktop's toolbar is.
    static let bar = window
}

extension Font {
    /// Monospace for every number a person compares.
    ///
    /// A proportional font makes `PC 06C2` jump about as the machine runs, and a status bar
    /// that shifts sideways sixty times a second is unreadable even though every character
    /// in it is correct. `.monospacedDigit` is not enough — the hex letters move too.
    ///
    /// Text styles rather than point sizes, so they grow with Dynamic Type as the forms around
    /// them do: at fixed sizes the readouts, dumps and captions stayed small while the rest of
    /// the app grew, and the app looked half-finished at the larger sizes. At the default size
    /// they are the 12 and 11 points they were.
    static let readout = Font.system(.caption, design: .monospaced)
    static let dump = Font.system(.caption2, design: .monospaced)
    /// The toolbar's captions and other small labels: 11 points at the default size.
    static let label = Font.caption2
}
