import SwiftUI
import Testing
@testable import TRS80

/// How the toolbar fits a phone. It needed about 950 pt, and a phone on its side has 667 to 832:
/// the centred row ran off both ends, and Power and Setup could not be reached. Now the speed
/// slider gives way to a menu of speeds, then the least-used actions move into a More menu, and
/// nothing is ever dropped or shrunk below a finger's size.
struct ToolbarPlanTests {
    @Test func aWideScreenKeepsEverythingOnTheBar() {
        let plan = toolbarPlan(width: 1100)
        #expect(!plan.compactSpeed)
        #expect(plan.more.isEmpty)
    }

    @Test func theSpeedGivesWayFirstThenTheLeastUsedActionsMoveToMore() {
        let plan = toolbarPlan(width: 830)
        #expect(plan.compactSpeed)
        #expect(plan.more.isEmpty)
        let tight = toolbarPlan(width: 667)
        #expect(tight.compactSpeed)
        #expect(tight.more.first == .shot)
    }

    @Test func whateverTheWidthEveryPlanFits() {
        for width in [375.0, 393, 568, 667, 740, 812, 852, 932, 1194] {
            let plan = toolbarPlan(width: width)
            #expect(toolbarWidth(plan) <= width, "\(width)")
        }
    }

    /// The bar takes the width it is offered and no more, so its measurement sees a column that
    /// narrows. It took its widest layout's width once laid out, and an iPad's inspector opening
    /// beside the screen left the whole bar running off both ends of the narrower column.
    @MainActor
    @Test func theBarClaimsOnlyTheWidthItIsOffered() {
        let bar = ToolbarView(
            paused: false, speed: 1, disksDirty: false, keyboardShown: true,
            onPower: {}, onReset: {}, onPlayPause: {}, onSpeed: { _ in }, onMedia: {},
            onSaveState: {}, onLoadState: {}, onWriteDisks: {}, onScreenshot: {}, onKeyboard: {},
            onPad: {}, onEditor: {}, onDebug: {}, onSettings: {})
        let host = UIHostingController(rootView: bar)
        let size = host.sizeThatFits(in: CGSize(width: 500, height: 200))
        #expect(size.width <= 500, "the bar claimed \(size.width) of 500")
    }
}
