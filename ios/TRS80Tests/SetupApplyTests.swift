import Testing
@testable import TRS80

/// What Setup knows from the library: the preset the machine is, and how many changes Apply
/// would make. Neither phone marked the preset, and Apply never said how many were waiting.
struct SetupApplyTests {
    @Test func anEditCarriesThePresetAndTheChangeCount() throws {
        let edited = try #require(SetupEdited(
            #"{"config":{"ram":"K16"},"notes":[],"problem":null,"printer":"none","preset":"base-16k","changes":2}"#))
        #expect(edited.preset == "base-16k")
        #expect(edited.changes == 2)
        let plain = try #require(SetupEdited(#"{"config":{},"notes":[],"problem":null,"preset":null}"#))
        #expect(plain.preset == nil)
        #expect(plain.changes == 0)
    }

    @Test func applySaysHowManyChanges() {
        #expect(applyLabel(0) == "Apply and restart")
        #expect(applyLabel(1) == "Apply 1 change and restart")
        #expect(applyLabel(3) == "Apply 3 changes and restart")
    }
}
