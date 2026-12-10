import Foundation
import Testing
@testable import TRS80

/// A chat job the app cannot read is answered, not dropped. Rust has taken it off its queue
/// already, so a job read as "no more jobs" was never answered, and the chat said it was working
/// until Stop.
struct UnreadableJobTests {
    @Test func aJobWithItsTicketAndNothingElseIsAnsweredByTicket() throws {
        let job = try #require(ChatJob.of(#"{"ticket":5,"kind":"fetch","url":"https://example.org/"}"#))
        guard case .unreadable(let ticket, let kind) = job else {
            Issue.record("read as \(job)")
            return
        }
        #expect(ticket == 5 && kind == "fetch")
        #expect(UnreadableJob(ticket: 5).localizedDescription == "the app could not read request 5")
    }

    @Test func aKindTheAppDoesNotKnowIsAnsweredToo() throws {
        let job = try #require(ChatJob.of(#"{"ticket":9,"kind":"teleport"}"#))
        guard case .unreadable = job else {
            Issue.record("read as \(job)")
            return
        }
    }

    @Test func withoutATicketThereIsNothingToAnswer() {
        #expect(ChatJob.of(#"{"kind":"fetch"}"#) == nil)
        #expect(ChatJob.of("not json") == nil)
    }
}
