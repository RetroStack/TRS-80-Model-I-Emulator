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

    @Test func thePictureMovesDownClearOfTheFullViewButtonAtTheSameSize() {
        // A narrow box with the keyboard out: the keyboard alone puts the picture at the top-left,
        // under the button, where the prompt at column 0 is.
        let size = CGSize(width: 400, height: 900)
        let corner = CGSize(width: 50, height: 50)
        let under = pictureRect(in: size, keyboardTop: 300)
        #expect(near(under.minX, 0))
        #expect(near(under.minY, 0))
        let clear = pictureRect(in: size, keyboardTop: 300, corner: corner)
        #expect(near(clear.minY, 50), "below the button")
        #expect(near(clear.width, under.width), "never shrunk")
        #expect(near(clear.height, under.height))
    }

    @Test func aPhoneOnItsSideIsUntouchedByTheCorner() {
        // Fitted by the height, the picture starts far to the right of the button.
        let size = CGSize(width: 800, height: 300)
        let corner = CGSize(width: 50, height: 50)
        #expect(pictureRect(in: size, keyboardTop: nil) == pictureRect(in: size, keyboardTop: nil, corner: corner))
        #expect(pictureRect(in: size, keyboardTop: 150) == pictureRect(in: size, keyboardTop: 150, corner: corner))
    }

    @Test func withoutACornerNothingMoves() {
        // The editor's Screen tab and the inspector's sums pass no corner.
        #expect(near(pictureRect(in: CGSize(width: 400, height: 900), keyboardTop: 300).minY, 0))
    }

    @Test func theCornerNeverPushesThePicturePastTheBottomOfTheBox() {
        // Barely taller than the picture: it moves down as far as there is room, and no further.
        let size = CGSize(width: 400, height: 390)
        let p = pictureRect(in: size, keyboardTop: nil, corner: CGSize(width: 50, height: 50))
        #expect(near(p.maxY, 390))
        #expect(near(p.height, pictureRect(in: size, keyboardTop: nil).height))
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
