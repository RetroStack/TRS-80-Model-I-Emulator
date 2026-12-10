import Foundation
import Testing
@testable import TRS80

/// Leaving is done once a departure. `.inactive` and then `.background` each flushed the disks,
/// paused and stopped the sound, and coming back passed through `.inactive` and did it again.
struct DepartureTests {
    @Test func leavingIsDoneOnceUntilTheAppIsBack() {
        // Called first and checked after: `#expect` cannot call a mutating method.
        var departure = Departure()
        let first = departure.leaving()
        let next = departure.leaving()
        let back = departure.leaving()
        #expect(first, "the first step out")
        #expect(!next, "the next phase on the way out")
        #expect(!back, "and the one on the way back")
        departure.back()
        let again = departure.leaving()
        #expect(again, "the next departure")
    }
}

/// A file another app opened in this one is taken into the library and its copy in
/// Documents/Inbox removed. The system leaves that copy for the app to remove, and it was kept.
struct InboxTests {
    @Test func aFileFromTheInboxIsTakenInAndItsCopyRemoved() throws {
        let machine = try #require(Machine(config: "", look: Look()))
        let inbox = machine.root.appendingPathComponent("Inbox")
        try FileManager.default.createDirectory(at: inbox, withIntermediateDirectories: true)
        let name = "inbox-\(UUID().uuidString).cas"
        let source = inbox.appendingPathComponent(name)
        try Data([0x55, 0x55, 0xA5]).write(to: source)
        let added = try #require(copyIntoLibrary(source, machine: machine))
        #expect(!FileManager.default.fileExists(atPath: source.path), "the Inbox copy is still there")
        let kept = machine.root.appendingPathComponent(added)
        #expect(FileManager.default.fileExists(atPath: kept.path))
        try? FileManager.default.removeItem(at: kept)
    }
}
