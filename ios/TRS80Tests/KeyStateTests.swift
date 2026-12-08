import Security
import XCTest
@testable import TRS80

/// A kept key the Keychain will not hand over is not the same as no key. Any answer but success
/// read as none, and the chat said "no key is kept".
final class KeyStateTests: XCTestCase {
    func testNothingKeptIsNone() {
        XCTAssertEqual(ChatKeys.keyState(status: errSecItemNotFound, data: nil), .none)
    }

    func testAKeyThatComesBackIsKept() {
        XCTAssertEqual(ChatKeys.keyState(status: errSecSuccess, data: Data("sk-1".utf8)), .kept("sk-1"))
    }

    func testAnyOtherAnswerIsUnreadableNotNone() {
        guard case .unreadable(let why) = ChatKeys.keyState(status: errSecInteractionNotAllowed, data: nil)
        else { return XCTFail("read as kept or none") }
        XCTAssertTrue(why.contains("save it again"), why)
    }
}
