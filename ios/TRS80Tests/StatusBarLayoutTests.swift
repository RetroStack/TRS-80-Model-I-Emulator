import Testing
@testable import TRS80

/// The status bar, as tall as its content: one line of readouts and lamps drawn at 18 in boxes
/// 28 pt tall. Each lamp was a 44 pt square, which made the bar 52 pt on a phone on its side, where
/// the height is the one thing there is too little of.
struct StatusBarLayoutTests {
    @Test func theLampsShareTheReadoutsLineOnlyWhereAllOfItFits() {
        // The three readouts and their gaps, seven lamps, the gaps and edges around them, and the
        // least of a message.
        let readouts: Double = 64 + 52 + 60 + 2 * 10
        let lamps: Double = 7 * 44
        let needed: Double = readouts + lamps + 10 + 8 + 24 + 32
        #expect(statusOnOneLine(width: needed))
        #expect(!statusOnOneLine(width: needed - 1))
        #expect(statusOnOneLine(width: 844), "a phone on its side")
        #expect(statusOnOneLine(width: 600), "an iPhone SE on its side, inside its margins")
        #expect(!statusOnOneLine(width: 393), "a phone held upright")
    }

    @Test func aLampIsNoTallerThanTheLineOfTextBesideItNeeds() {
        #expect(StatusMetrics.lampHeight >= 20, "taller than a lamp's icon")
        #expect(StatusMetrics.lampHeight <= 30, "no taller than the bar was meant to be")
        #expect(StatusMetrics.lampWidth > StatusMetrics.lampHeight, "wider than tall")
    }
}
