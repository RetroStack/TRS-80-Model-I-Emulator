import Foundation
import Testing
@testable import TRS80

/// Which message a sheet shows inside itself.
///
/// Every result went to the one status line, and every sheet covers it: Apply refused for 48K
/// with no Expansion Interface, a store title that would not load or an eject that could not
/// write back left the sheet open and said nothing anyone could see.
struct SheetFailureTests {
    private let atOpen = Machine.Message(text: "ready", failed: false, at: Date(timeIntervalSince1970: 1))

    @Test func aFailureRaisedWhileTheSheetIsOpenIsShown() {
        let refused = Machine.Message(
            text: "48K needs an Expansion Interface", failed: true, at: Date(timeIntervalSince1970: 2))
        #expect(failureSince(refused, before: atOpen) == refused)
    }

    @Test func aFailureFromBeforeTheSheetOpenedIsNot() {
        let old = Machine.Message(text: "an old failure", failed: true, at: Date(timeIntervalSince1970: 1))
        #expect(failureSince(old, before: old) == nil)
    }

    @Test func aSuccessIsNotAndReplacesTheFailure() {
        let done = Machine.Message(text: "machine rebuilt", failed: false, at: Date(timeIntervalSince1970: 3))
        #expect(failureSince(done, before: atOpen) == nil)
    }
}
