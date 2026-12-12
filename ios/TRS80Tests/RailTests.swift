import Testing
@testable import TRS80

/// The rail that puts the toolbar and the status bar away: each chevron points the way its bar
/// will go, each button says what it will do, and the side is the one Settings names.
struct RailTests {
    @Test func withBothBarsOutEachChevronPointsTheWayItsBarWouldGo() {
        let plan = RailPlan.of(toolbarHidden: false, statusHidden: false, railLeft: false)
        #expect(plan.toolbarIcon == .chevronUp, "the toolbar goes up")
        #expect(plan.statusIcon == .chevronDown, "the status bar goes down")
        #expect(plan.toolbarSays == "Hide the toolbar")
        #expect(plan.statusSays == "Hide the status bar")
    }

    @Test func withBothBarsAwayEachChevronPointsTheWayItsBarWouldComeBack() {
        let plan = RailPlan.of(toolbarHidden: true, statusHidden: true, railLeft: false)
        #expect(plan.toolbarIcon == .chevronDown)
        #expect(plan.statusIcon == .chevronUp)
        #expect(plan.toolbarSays == "Show the toolbar")
        #expect(plan.statusSays == "Show the status bar")
    }

    @Test func theRailIsOnTheRightUnlessSettingsPutsItOnTheLeft() {
        #expect(!RailPlan.of(toolbarHidden: false, statusHidden: false, railLeft: false).left)
        #expect(RailPlan.of(toolbarHidden: false, statusHidden: false, railLeft: true).left)
    }
}
