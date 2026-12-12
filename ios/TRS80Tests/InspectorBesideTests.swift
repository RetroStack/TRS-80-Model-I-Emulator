import CoreGraphics
import Testing
@testable import TRS80

/// The inspector goes beside the screen wherever the picture keeps most of its size with it there:
/// on an iPhone on its side, where the picture is fitted by its height and the column takes only
/// letterbox; not upright, where the picture is fitted by its width.
struct InspectorBesideTests {
    @Test func besideTheScreenOnAnIPhoneOnItsSide() {
        // An iPhone 17 Pro and the narrowest iPhone, on their sides, less the rail and the bars.
        #expect(inspectorBeside(boxW: 834, boxH: 310, column: inspectorColumn))
        #expect(inspectorBeside(boxW: 627, boxH: 283, column: inspectorColumn))
    }

    @Test func aSheetUprightWhereTheColumnWouldTakeThePicturesWidth() {
        #expect(!inspectorBeside(boxW: 393, boxH: 700, column: inspectorColumn))
    }

    @Test func aSheetWhereTheColumnWouldLeaveNoRoom() {
        #expect(!inspectorBeside(boxW: 290, boxH: 300, column: inspectorColumn))
        #expect(!inspectorBeside(boxW: 800, boxH: 0, column: inspectorColumn))
    }
}
