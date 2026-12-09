import Testing
@testable import TRS80

/// The lines VoiceOver's breakpoint action, its way to the stopped line and its Breakpoints rotor
/// work on. A tap on a drawn line number was the only way to set a breakpoint, and nothing found
/// the stopped line.
struct EditorLinesTests {
    private let source = "\tORG\t7D00h\nLOOP:\tJR\tLOOP\n\tEND\n"

    @Test func theCaretsLineIsCountedFromOne() {
        #expect(lineOf(source, utf16: 0) == 1)
        #expect(lineOf(source, utf16: 10) == 1)
        #expect(lineOf(source, utf16: 11) == 2)
        #expect(lineOf(source, utf16: source.utf16.count) == 4)
        #expect(lineOf(source, utf16: -5) == 1)
    }

    @Test func aLineStartsAfterTheLineBeforeIt() {
        #expect(lineStart(source, 1) == 0)
        #expect(lineStart(source, 2) == 11)
        #expect(lineStart(source, 9) == source.utf16.count)
        for line in 1...3 { #expect(lineOf(source, utf16: lineStart(source, line)) == line) }
    }

    @Test func theRotorMovesToTheNextOrPreviousBreakpoint() {
        let breaks: Set<Int> = [3, 8, 20]
        #expect(nextBreak(after: 0, in: breaks, forward: true) == 3)
        #expect(nextBreak(after: 8, in: breaks, forward: true) == 20)
        #expect(nextBreak(after: 20, in: breaks, forward: true) == nil)
        #expect(nextBreak(after: 8, in: breaks, forward: false) == 3)
        #expect(nextBreak(after: Int.max, in: breaks, forward: false) == 20)
        #expect(nextBreak(after: 3, in: breaks, forward: false) == nil)
    }
}
