import XCTest
@testable import TRS80

/// Load waits for a quick save, as Write waits for a disk with changes: on a fresh install it was
/// enabled, and pressing it failed.
final class ToolEnabledTests: XCTestCase {
    func testLoadWaitsForAQuickSave() {
        XCTAssertFalse(Tool.load.enabled(disksDirty: false, quickSaved: false))
        XCTAssertTrue(Tool.load.enabled(disksDirty: false, quickSaved: true))
    }

    func testWriteStillWaitsForChangesAndTheRestAreOn() {
        XCTAssertFalse(Tool.write.enabled(disksDirty: false, quickSaved: true))
        XCTAssertTrue(Tool.write.enabled(disksDirty: true, quickSaved: false))
        XCTAssertTrue(Tool.save.enabled(disksDirty: false, quickSaved: false))
    }
}
