import Foundation
import Testing

@testable import TRS80

/// Undo is offered for as long as the library will take it back, and not a moment after: an Undo
/// button still showing when the library refuses would be a button that does nothing.
struct UndoTests {
    @Test("Undo is offered until its time is up")
    func offeredUntilItsTimeIsUp() {
        let start = Date(timeIntervalSince1970: 0)
        let undo = Machine.Undoable(what: "power cycle", from: start)
        #expect(undo.offered(at: start.addingTimeInterval(Double(Native.undoSeconds) - 0.001)))
        #expect(!undo.offered(at: start.addingTimeInterval(Double(Native.undoSeconds))))
    }
}
