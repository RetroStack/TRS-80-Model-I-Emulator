import Testing
@testable import TRS80

/// A machine this build refuses is an answer of nil, not a crash.
///
/// The failure path freed the pixel buffer and returned nil, and `deinit` then freed it again:
/// every stored property was already set, so Swift runs `deinit` for a failed initialiser. A
/// saved machine the build refuses therefore aborted the app instead of reaching the screen
/// that says why and drops it.
struct MachineStartTests {
    @Test func aRefusedConfigIsNilNotACrash() {
        #expect(Machine(config: "no-such-preset", look: Look()) == nil)
    }
}
