import Testing
@testable import TRS80

/// Pad is shown chosen while the pad is on, as Keys is while the keyboard is: it never said. An
/// error row says it is one in words, not only in red. Return in the prompt, which now grows to
/// four lines, still sends.
struct ChatPolishTests {
    @Test func padIsChosenWhileThePadIsOn() {
        #expect(Tool.pad.selected(keyboardShown: false, padOn: true))
        #expect(!Tool.pad.selected(keyboardShown: true, padOn: false))
        #expect(Tool.keys.selected(keyboardShown: true, padOn: false))
        #expect(!Tool.code.selected(keyboardShown: true, padOn: true))
    }

    @Test func anErrorRowSaysItIsOne() {
        #expect(errorLine("No answer came") == "Error: No answer came")
    }

    @Test func returnInThePromptSends() {
        #expect(returnPressed("PRINT 2+2\n") == "PRINT 2+2")
        #expect(returnPressed("PRINT 2+2") == nil)
    }
}
