import Foundation
import Testing
@testable import TRS80

/// Setup's controls go through the library's rules, and the answer is read as it comes.
struct SetupEditTests {
    /// The library's answer, read: the machine, what else moved, what is wrong, the printer.
    @Test func anEditIsReadAsTheLibraryAnswers() throws {
        let edited = try #require(
            SetupEdited(
                #"{"config":{"ram":"K48"},"notes":["Expansion Interface — 48K lives on it"],"problem":null,"printer":"fitted"}"#
            ))
        #expect(edited.config == #"{"ram":"K48"}"#)
        #expect(edited.notes == ["Expansion Interface — 48K lives on it"])
        #expect(edited.problem == nil)
        #expect(edited.printer == "fitted")
        #expect(SetupEdited("{}") == nil, "no machine, no edit")
    }

    /// A choice matches what the machine holds whatever its shape: text, a number, an object.
    @Test func aChoiceMatchesTheValueItWasSentAs() {
        #expect(jsonText("Percom") == jsonText("Percom"))
        #expect(jsonText(40) == jsonText(40))
        #expect(jsonText(["Pattern": 229]) == jsonText(["Pattern": 229]))
        #expect(jsonText("None") != jsonText("Percom"))
        #expect(jsonText(nil) == "null")
    }
}
