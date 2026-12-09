import Testing
@testable import TRS80

/// The status bar with lamps a finger's size. At 26 pt each they were too small to hit, and on a
/// phone held upright the row already ran off the edge, the speaker's switch with it.
struct StatusBarLayoutTests {
    @Test func theLampsShareTheReadoutsLineOnlyWhereAllOfItFits() {
        // 218 pt of readouts, seven 44 pt lamps, the gaps and edges, and room for a message.
        let lamps: Double = 7 * 44
        let needed: Double = 218 + lamps + 10 + 8 + 24 + 80
        #expect(statusOnOneLine(width: needed))
        #expect(statusOnOneLine(width: 844), "a phone on its side")
        #expect(!statusOnOneLine(width: 393), "a phone held upright")
        #expect(!statusOnOneLine(width: needed - 3))
    }
}
