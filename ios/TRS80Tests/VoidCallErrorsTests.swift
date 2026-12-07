import Foundation
import Testing
@testable import TRS80

/// A call that answers nothing still says why it failed.
///
/// Calls that return nothing (a key, typing, sound, a start address, a chat action) left their
/// reason in the library, and nothing read it: a `.cmd` opened from Files said it had loaded
/// even when it could not start, and the reason was shown later against something else.
struct VoidCallErrorsTests {
    @Test func aKeyPastTheMatrixIsShown() throws {
        let machine = try #require(Machine(config: "", look: Look()))
        machine.key(9999, down: true)
        let message = try #require(machine.message, "nothing was said")
        #expect(message.failed)
        #expect(message.text == "no key at matrix position 9999")
        #expect(Native.lastError == nil, "and it was read")
    }

    @Test func aCallThatWorkedSaysNothing() throws {
        let machine = try #require(Machine(config: "", look: Look()))
        machine.key(0, down: true)
        machine.key(0, down: false)
        #expect(machine.message == nil)
    }
}
