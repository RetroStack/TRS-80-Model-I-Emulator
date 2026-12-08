import XCTest
@testable import TRS80

/// Every switch on Setup has a caption from the library, the same Android shows.
final class SetupCaptionsTests: XCTestCase {
    func testEverySwitchHasACaption() {
        for key in ["ei", "rtc", "rs232", "controller", "drive0", "drive", "lowercase", "allowWide"] {
            XCTAssertFalse((Machine.setupCaptions[key] ?? "").isEmpty, key)
        }
    }
}
