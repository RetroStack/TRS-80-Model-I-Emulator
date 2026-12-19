import Testing
@testable import TRS80

/// The one button in the screen's top-left corner that puts the toolbar and the status bar away
/// together and brings them back: its icon and words say what a tap will do, and it carries a dot
/// while a message waits where the status bar would have shown it.
struct FullViewTests {
    @Test func withTheBarsOutTheButtonOffersFullView() {
        let plan = FullViewPlan.of(barsHidden: false)
        #expect(plan.icon == .fullView, "arrows out, the screen growing")
        #expect(plan.says == "Hide the toolbar and the status bar")
    }

    @Test func inFullViewTheButtonOffersTheBarsBack() {
        let plan = FullViewPlan.of(barsHidden: true)
        #expect(plan.icon == .exitFullView, "arrows in, the screen giving the room back")
        #expect(plan.says == "Show the toolbar and the status bar")
    }

    @Test func aDotOnlyInFullViewWhileAMessageWaitsAFailureToldApart() {
        #expect(fullViewDot(barsHidden: false, waiting: true, failed: true) == nil, "the status bar shows it")
        #expect(fullViewDot(barsHidden: true, waiting: false, failed: false) == nil, "nothing waiting")
        #expect(fullViewDot(barsHidden: true, waiting: true, failed: false) == .message)
        #expect(fullViewDot(barsHidden: true, waiting: true, failed: true) == .failure)
    }

    @Test func theScreenAndKeyboardReachTheSidesAlwaysAndTheBottomInFullView() {
        // With the bars out the status bar holds the bottom; in full view nothing does.
        #expect(screenReach(barsHidden: false) == .horizontal)
        #expect(screenReach(barsHidden: true) == [.horizontal, .bottom])
    }

    @Test func theColumnReachesTheBottomOnlyWithTheBarsOutOnOneLine() {
        // A one-line bar sits on the edge beside the home indicator. A two-line bar keeps the
        // indicator's strip, so the indicator never sits on its lamps.
        #expect(columnReach(barsHidden: false, barOnOneLine: true) == .bottom)
        #expect(columnReach(barsHidden: false, barOnOneLine: false) == [])
        // In full view the screen and the keyboard reach the bottom themselves.
        #expect(columnReach(barsHidden: true, barOnOneLine: true) == [])
        #expect(columnReach(barsHidden: true, barOnOneLine: false) == [])
    }

    @Test func onlyOneOfTheColumnAndTheScreenHoldsTheBottomEdge() {
        for barsHidden in [false, true] {
            for oneLine in [false, true] {
                let column = columnReach(barsHidden: barsHidden, barOnOneLine: oneLine)
                let screen = screenReach(barsHidden: barsHidden)
                #expect(!(column.contains(.bottom) && screen.contains(.bottom)), "bars hidden \(barsHidden), one line \(oneLine)")
            }
        }
        #expect(screenReach(barsHidden: true).contains(.bottom), "in full view the keyboard is on the edge")
    }
}
