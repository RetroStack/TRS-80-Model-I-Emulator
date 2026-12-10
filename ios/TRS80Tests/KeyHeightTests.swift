import Testing
@testable import TRS80

/// How tall the drawn keyboard's caps are. Fixed at 44 pt the keyboard took about 250 pt, and on a
/// phone on its side, with the toolbar and the status bar, it left the emulated screen 0 to 75 pt
/// tall: about 28 pt on an iPhone 15.
struct KeyHeightTests {
    private let rows = 5
    private let reserved = 90.0

    @Test func aTallScreenKeepsFullSizeCaps() {
        #expect(capHeight(column: 900, reserved: reserved, rows: rows) == 44)
    }

    @Test func capsShrinkSoTheScreenKeepsAThirdOfTheColumnDownToAFloor() {
        for column in [320.0, 350, 393, 430, 600, 700] {
            let cap = capHeight(column: column, reserved: reserved, rows: rows)
            #expect(cap >= 24 && cap <= 44, "\(column): \(cap)")
            let screen = column - reserved - keyboardHeight(cap: cap, rows: rows)
            if cap > 24 { #expect(screen >= column * 0.35, "\(column): screen \(screen)") }
        }
    }

    /// On a wide screen the caps grow with it: they stayed 44 pt on an iPad, wide and short,
    /// with black bands either side.
    @Test func aWideScreenGetsTallerCaps() {
        #expect(capHeight(column: 1000, reserved: reserved, rows: rows, width: 1024) > 44)
        #expect(capHeight(column: 1000, reserved: reserved, rows: rows, width: 430) == 44)
    }

    @Test func aPhoneOnItsSideStartsWithTheKeyboardPutAway() {
        #expect(startsWithKeyboard(column: 800))
        #expect(!startsWithKeyboard(column: 350))
    }
}
