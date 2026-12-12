import Testing
@testable import TRS80

/// How tall the drawn keyboard's caps are. It hovers over the screen rather than sitting under it,
/// so it is sized from the screen box it covers: docked under the screen on a phone on its side, it
/// left the picture 0 to 75 pt tall, about 28 pt on an iPhone 15.
struct KeyHeightTests {
    private let rows = 5

    @Test func aTallScreenKeepsFullSizeCaps() {
        #expect(overlayCapHeight(box: 900, rows: rows) == 44)
    }

    @Test func capsShrinkSoTheKeyboardCoversNoMoreThanItsShareOfTheBoxDownToAFloor() {
        for box in [200.0, 259, 280, 320, 372, 480, 600, 700] {
            let cap = overlayCapHeight(box: box, rows: rows)
            #expect(cap >= 24 && cap <= 44, "\(box): \(cap)")
            if cap > 24 {
                let covered = keyboardHeight(cap: cap, rows: rows)
                #expect(covered <= box * keyboardShare, "\(box): covers \(covered)")
            }
        }
    }

    @Test func withBothBarsPutAwayAPhoneOnItsSideGetsBiggerCaps() {
        #expect(overlayCapHeight(box: 372, rows: rows) > overlayCapHeight(box: 259, rows: rows))
    }

    /// On a wide screen the caps grow with it: they stayed 44 pt on an iPad, wide and short,
    /// with black bands either side.
    @Test func aWideScreenGetsTallerCaps() {
        #expect(overlayCapHeight(box: 1000, rows: rows, width: 1024) > 44)
        #expect(overlayCapHeight(box: 1000, rows: rows, width: 430) == 44)
    }

    @Test func aPhoneOnItsSideStartsWithTheKeyboardPutAway() {
        #expect(startsWithKeyboard(column: 800))
        #expect(!startsWithKeyboard(column: 350))
    }
}
