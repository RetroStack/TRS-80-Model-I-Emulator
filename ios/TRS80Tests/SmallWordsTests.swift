import Foundation
import Testing
@testable import TRS80

/// Small wording: a count that agrees with its noun, and a headline said once.
struct SmallWordsTests {

    @Test("One title is a title")
    func oneTitle() {
        #expect(StoreTab.titlesLine(1) == "1 title for the Model I, from retrostore.org")
        #expect(StoreTab.titlesLine(12) == "12 titles for the Model I, from retrostore.org")
    }

    @Test("The start-failure screen does not repeat its headline under it")
    func headlineOnce() {
        #expect(StartupFailure.detail("the machine would not start: no ROM") == "no ROM")
        #expect(StartupFailure.detail("a saved machine was refused") == "a saved machine was refused")
    }
}
