import Foundation
import Security
import Testing
@testable import TRS80

/// The settings form's lines about a key are sentences, said one way, and a Keychain status is
/// said in words: it was appended as a bare number, "the key could not be kept (-25308)".
struct KeyWordsTests {

    @Test("The key's shape is said one way, as a sentence in the form")
    func keyShape() {
        #expect(ChatKeys.sentence(ChatKeys.malformed) == "A key is letters, digits and punctuation, with no spaces.")
        #expect(ChatKeys.sentence("The key is forgotten.") == "The key is forgotten.")
    }

    @Test("A Keychain status is said in words")
    func statusInWords() {
        let said = ChatKeys.said(errSecInteractionNotAllowed)
        #expect(!said.isEmpty)
        #expect(!said.hasPrefix("-"), "\(said)")
        guard case .unreadable(let why) = ChatKeys.keyState(status: errSecInteractionNotAllowed, data: nil) else {
            Issue.record("not unreadable")
            return
        }
        #expect(!why.contains("(-25308)"), "\(why)")
    }
}
