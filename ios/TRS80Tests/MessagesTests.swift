import Foundation
import Testing
@testable import TRS80

/// The status message: when it leaves the bar, and the recent messages kept behind it.
///
/// Nothing ever cleared the bar, so a success sat beside the live readouts for the rest of the
/// session; and each message replaced the last, so an error could not be read again or copied.
struct MessagesTests {
    private let start = Date(timeIntervalSince1970: 1000)

    @Test func aSuccessLeavesTheBarAfterItsLifetime() {
        let ok = Machine.Message(text: "drive 0 ejected", failed: false, at: start)
        #expect(ok.remaining(at: start) == 8)
        #expect(ok.remaining(at: start.addingTimeInterval(5)) == 3)
        #expect(ok.remaining(at: start.addingTimeInterval(20)) == 0)
    }

    @Test func aFailureStaysUntilItIsReplacedOrOpened() {
        let bad = Machine.Message(text: "could not read game.cas", failed: true, at: start)
        #expect(bad.remaining(at: start.addingTimeInterval(60)) == nil)
        #expect(bad.shown == "Error: could not read game.cas")
    }

    @Test func theNewestMessagesAreKeptOldestFirst() {
        var kept: [Machine.Message] = []
        for n in 0..<(Machine.Message.kept + 2) {
            kept = Machine.Message.keeping(
                kept, Machine.Message(text: "m\(n)", failed: n % 2 == 1, at: start))
        }
        #expect(kept.count == Machine.Message.kept)
        #expect(kept.first?.text == "m2")
        #expect(kept.last?.text == "m\(Machine.Message.kept + 1)")
        #expect(kept.last?.failed == true)
    }

    @Test func copiedMessagesAreNewestFirstWithFailuresInWords() {
        let history = [
            Machine.Message(text: "drive 0 ejected", failed: false, at: start),
            Machine.Message(text: "could not read game.cas", failed: true, at: start.addingTimeInterval(30)),
        ]
        #expect(
            messagesText(history, now: start.addingTimeInterval(90))
                == "Error: could not read game.cas (1 min ago)\ndrive 0 ejected (1 min ago)")
    }

    @Test func howLongAgoReadsInTheLargestWholeUnit() {
        #expect(ago(0) == "just now")
        #expect(ago(8) == "8 s ago")
        #expect(ago(200) == "3 min ago")
        #expect(ago(7300) == "2 h ago")
    }
}
