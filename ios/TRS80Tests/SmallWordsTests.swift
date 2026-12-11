import Foundation
import Testing
@testable import TRS80

/// Small wording: a count that agrees with its noun, and a headline said once.
struct SmallWordsTests {

    @Test("The start-failure screen does not repeat its headline under it")
    func headlineOnce() {
        #expect(StartupFailure.detail("the machine would not start: no ROM") == "no ROM")
        #expect(StartupFailure.detail("a saved machine was refused") == "a saved machine was refused")
    }
}
