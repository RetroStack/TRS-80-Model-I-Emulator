import SwiftUI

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

    /// The visible phosphor: a P4 white-ish tube, warmed very slightly.
    static let phosphor = Color(red: 0xE8 / 255, green: 0xEC / 255, blue: 0xE4 / 255)

    /// The green-screen conversion, for anyone who had a monitor rather than a television.
    static let green = Color(red: 0x66 / 255, green: 0xFF / 255, blue: 0x88 / 255)

    /// Activity. See the note above about why this is amber and not yellow.
    static func flash(_ dark: Bool) -> Color {
        dark
            ? Color(red: 0xFF / 255, green: 0xC8 / 255, blue: 0x3C / 255)
            : Color(red: 0x9E / 255, green: 0x74 / 255, blue: 0x00 / 255)
    }

    /// The colour a lamp burns at, before activity is taken into account.
    static func lamp(_ level: Lamp.Level, dark: Bool) -> Color {
        switch level {
        // Ghosted much harder than a "disabled" alpha. 0.3 is what makes fitted and
        // not-fitted read apart at 20 pt, which 0.6 never quite did.
        case .absent: .primary.opacity(0.30)
        case .idle: .primary
        case .live: dark ? green : Color(red: 0x0A / 255, green: 0x7A / 255, blue: 0x33 / 255)
        case .attention:
            dark
                ? Color(red: 0xFF / 255, green: 0x90 / 255, blue: 0x48 / 255)
                : Color(red: 0x7A / 255, green: 0x12 / 255, blue: 0x00 / 255)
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
