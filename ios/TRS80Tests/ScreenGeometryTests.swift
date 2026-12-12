import CoreGraphics
import Testing
@testable import TRS80

/// Where the picture goes with the keyboard hovering over it, and where the cursor's row is lifted
/// to when the keyboard covers it.
struct ScreenGeometryTests {
    private func near(_ a: CGFloat, _ b: CGFloat) -> Bool { abs(a - b) < 0.01 }

    @Test func withNoKeyboardThePictureIsFittedAndCentred() {
        let p = pictureRect(in: CGSize(width: 800, height: 300), keyboardTop: nil)
        #expect(near(p.height, 300), "fitted by the height on a wide box")
        #expect(near(p.minX, (800 - p.width) / 2))
        #expect(near(p.minY, 0))
    }

    @Test func aKeyboardMovesThePictureUpAsFarAsTheRoomAboveItAllows() {
        let size = CGSize(width: 400, height: 900)
        let centred = pictureRect(in: size, keyboardTop: nil)
        let moved = pictureRect(in: size, keyboardTop: 600)
        #expect(near(centred.height, moved.height))
        #expect(moved.minY < centred.minY, "moved up")
        #expect(moved.maxY <= 600.01, "clear of the keyboard")
        let phone = pictureRect(in: CGSize(width: 800, height: 300), keyboardTop: 150)
        #expect(near(phone.minY, 0))
        #expect(near(phone.height, 300))
    }

    @Test func aRowTheKeyboardLeavesInSightIsNotLifted() {
        let picture = CGRect(x: 100, y: 0, width: 300, height: 320)
        #expect(stripFor(row: 3, picture: picture, keyboardTop: 200) == nil)
        #expect(stripFor(row: nil, picture: picture, keyboardTop: 200) == nil, "no cursor")
        #expect(stripFor(row: 16, picture: picture, keyboardTop: 200) == nil, "not a row")
    }

    @Test func aCoveredRowIsLiftedToJustAboveTheKeyboardAtThePicturesScale() throws {
        let picture = CGRect(x: 100, y: 0, width: 300, height: 320)
        let strip = try #require(stripFor(row: 15, picture: picture, keyboardTop: 200))
        #expect(near(strip.height, 20), "one row of the picture tall")
        #expect(near(strip.minX, picture.minX) && near(strip.maxX, picture.maxX))
        #expect(strip.maxY < 200, "above the keyboard")
        #expect(stripFor(row: 9, picture: picture, keyboardTop: 195) != nil, "a row partly covered")
    }
}
