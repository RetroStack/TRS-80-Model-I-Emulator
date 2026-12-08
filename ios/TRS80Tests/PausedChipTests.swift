import Foundation
import Testing
@testable import TRS80

/// The paused chip reads in both themes. "paused" was the accent on the black screen, about 3:1
/// in the light theme, below the 4.5:1 text needs.
struct PausedChipTests {
    private func luminance(_ c: (r: Double, g: Double, b: Double)) -> Double {
        func channel(_ s: Double) -> Double {
            s <= 0.03928 ? s / 12.92 : pow((s + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b)
    }

    @Test func theChipsTextClearsFourAndAHalfToOneOnItsScrim() {
        let (a, b) = (luminance(PausedColors.ink), luminance(PausedColors.scrim))
        #expect((max(a, b) + 0.05) / (min(a, b) + 0.05) >= 4.5)
    }

    @Test func theChipSaysWhatATapDoes() {
        #expect(pausedSays.contains("tap to run"))
    }
}
