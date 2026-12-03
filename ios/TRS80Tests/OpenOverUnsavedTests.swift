import Testing
@testable import TRS80

/// Opening a source over unsaved work, as rules.
///
/// One tap on a source replaced the buffer, though the desktop asks first and the media library
/// refuses outright.
struct OpenOverUnsavedTests {
    @Test func aBufferWithNothingUnsavedIsReplacedAtOnce() {
        #expect(opensNow(unsaved: false))
    }

    @Test func unsavedWorkIsAskedAboutFirst() {
        #expect(!opensNow(unsaved: true))
    }

    @Test func discardOpensWhatWasWaiting() {
        #expect(afterAnswer(.discard, waiting: "src/b.asm", saved: false) == "src/b.asm")
    }

    @Test func cancelOpensNothing() {
        #expect(afterAnswer(.cancel, waiting: "src/b.asm", saved: false) == nil)
    }

    @Test func saveOpensOnlyOnceTheSaveWorked() {
        #expect(afterAnswer(.save, waiting: "src/b.asm", saved: true) == "src/b.asm")
        #expect(afterAnswer(.save, waiting: "src/b.asm", saved: false) == nil)
    }
}
