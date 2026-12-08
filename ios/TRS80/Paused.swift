import SwiftUI

/// What the paused chip says, and so what a tap does.
let pausedSays = "Paused \u{2014} tap to run"

/// The chip's text, the phosphor, and the scrim under it: the same in either theme.
enum PausedColors {
    static let ink: (r: Double, g: Double, b: Double) = (0xE8 / 255, 0xEC / 255, 0xE4 / 255)
    static let scrim: (r: Double, g: Double, b: Double) = (0x1C / 255, 0x1C / 255, 0x1C / 255)
}

/// Over the screen while the machine is paused, which it is every time the app comes back. The
/// only cue was a small "paused" in the accent, about 3:1 on the black screen in the light theme,
/// which could not be tapped. This is phosphor on a dark scrim in either theme, and a tap resumes.
struct PausedChip: View {
    let onResume: () -> Void

    var body: some View {
        Button(action: onResume) {
            Text(pausedSays)
                .font(.callout)
                .foregroundStyle(Color(red: PausedColors.ink.r, green: PausedColors.ink.g, blue: PausedColors.ink.b))
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .background(
                    Color(red: PausedColors.scrim.r, green: PausedColors.scrim.g, blue: PausedColors.scrim.b),
                    in: Capsule()
                )
        }
        .buttonStyle(.plain)
        .padding(10)
    }
}
