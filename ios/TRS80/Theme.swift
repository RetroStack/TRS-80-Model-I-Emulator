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
enum Palette {

    /// The colours the library serves by role (`theme.rs`), for light and dark: what each role
    /// falls back on when it cannot answer. A contract test holds these to the library's.
    private static let fallback: [String: (light: UInt32, dark: UInt32)] = [
        "flash": (0xFF9E_7400, 0xFFFF_C83C),
        "lamp_live": (0xFF0A_7A33, 0xFF66_FF88),
        "lamp_attention": (0xFF7A_1200, 0xFFFF_9048),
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

    /// Activity. See the note above about why this is amber and not yellow.
    static func flash(_ dark: Bool) -> Color { role("flash", dark: dark) }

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

    /// The bar the controls sit on, in the colour of the controls themselves.
    ///
    /// A background a few steps from the buttons on it reads as an unfinished strip rather
    /// than as a bar.
    static let bar = Color(.secondarySystemBackground)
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
