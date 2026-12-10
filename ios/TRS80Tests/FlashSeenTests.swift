import Foundation
import Testing
@testable import TRS80

/// A stop's changes light for as long as Rust says from when they are first drawn, and not again.
/// The pills lit them every time they appeared, so switching tabs or opening the debugger again
/// lit an old stop's changes for another second and a half.
@MainActor
struct FlashSeenTests {
    @Test func aStopSeenTwiceLightsOnce() {
        let seen = FlashSeen()
        let flash = Flash(stop: 7, changed: ["A"], ms: 1500)
        #expect(seen.left(flash, now: 10) == 1500)
        // Seen again while it is still lit: what is left of its time, not all of it again.
        #expect(seen.left(flash, now: 10.5) == 1000)
        // Seen again after: not at all.
        #expect(seen.left(flash, now: 20) == 0)
        // The next stop lights in full.
        #expect(seen.left(Flash(stop: 8, changed: ["A"], ms: 1500), now: 20) == 1500)
    }
}
