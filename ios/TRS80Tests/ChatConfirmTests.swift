import Testing
@testable import TRS80

/// What Clear and Forget key ask before they act. Both acted on one tap: Clear emptied the
/// conversation and took the only way back to the source before the model's edits with it, and
/// Forget key took the key out of the Keychain.
struct ChatConfirmTests {
    @Test func clearSaysTheUndoGoesTooWhileThereIsOne() {
        #expect(clearQuestion(undoable: true).contains("Undo AI edit goes with it"))
        #expect(!clearQuestion(undoable: false).contains("Undo"))
    }

    @Test func forgetNamesTheProvider() {
        #expect(forgetQuestion("Anthropic").contains("Anthropic"))
    }
}
