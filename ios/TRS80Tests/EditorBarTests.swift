import CoreGraphics
import Testing
@testable import TRS80

/// The editor's controls are one row of icons, which fits a phone on its side: the narrowest iPhone
/// is 667 points across on its side, less the editor's 16-point margins either side.
struct EditorBarTests {
    @Test func theEditorsRowFitsAPhoneOnItsSide() {
        #expect(EditorView.barWidth() <= 667 - 32, "the row is \(EditorView.barWidth()) points")
    }

    @Test func theRowIsTheOriginTenButtonsAndTwoRules() {
        let parts = EditorView.originWidth + EditorView.originGap + 10 * IconOnlyButton.width + 2 * GroupRule.width
        #expect(abs(EditorView.barWidth() - parts) < 0.001)
    }
}
