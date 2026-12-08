import Testing
@testable import TRS80

/// Where the recorder saves a take, and when Record asks first.
struct RecordingTests {
    @Test func aTakeGoesIntoTheLibraryUnderTheNameOfferedOrTyped() {
        #expect(takeFile("", offered: "recording 2.cas") == "media/recording 2.cas")
        #expect(takeFile(" game ", offered: "recording.cas") == "media/game.cas")
        #expect(takeFile("game.wav", offered: "recording.cas") == "media/game.wav")
    }

    @Test func aNameThatIsNotAPlainFileNameIsRefused() {
        for typed in ["../game", "dir/game", ".hidden", "a\\b"] {
            #expect(takeFile(typed, offered: "recording.cas") == nil)
        }
    }

    /// Arming again throws a take away, so only then does Record ask.
    @Test func recordAsksOnlyOverATakeThatWasNotSaved() {
        #expect(recordAsks(unsavedTake: true, recording: false))
        #expect(!recordAsks(unsavedTake: false, recording: false))
        #expect(!recordAsks(unsavedTake: true, recording: true))
    }
}
