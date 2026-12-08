import Foundation
import Testing
@testable import TRS80

/// What a drive's line says, and where a library row puts a disk or a tape.
struct MediaSlotsTests {
    /// Write-protection was in the details and never shown.
    @Test func aDriveLineSaysWhatWasWrittenAndWhatIsProtected() {
        #expect(slotLine(track: 17, dirty: false, protected: false) == "track 17")
        #expect(
            slotLine(track: 3, dirty: true, protected: true)
                == "track 3 · written to · write-protected")
    }

    /// The bridge's choice is read as it words it, and one slot is no choice.
    @Test func theChoiceIsReadFromTheDetails() throws {
        let two = try #require(
            SlotChoice([
                "insertInto": 1, "insertSays": "Insert in drive 1",
                "targets": [
                    ["slot": 0, "says": "Drive 0 — TRSDOS (swap)"],
                    ["slot": 1, "says": "Drive 1 — empty"],
                ],
            ]))
        #expect(two.into == 1)
        #expect(two.says == "Insert in drive 1")
        #expect(two.choosable)
        let one = try #require(
            SlotChoice([
                "insertInto": 0, "insertSays": "Insert in deck 0",
                "targets": [["slot": 0, "says": "Deck 0 — empty"]],
            ]))
        #expect(!one.choosable)
        #expect(SlotChoice(["insertInto": NSNull()]) == nil, "no drive at all")
    }
}
