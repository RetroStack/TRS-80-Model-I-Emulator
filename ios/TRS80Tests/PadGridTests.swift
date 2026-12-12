import CoreGraphics
import Testing
@testable import TRS80

/// The drawn pad's buttons: never taller than two, so a thumb reaches each without looking, the
/// first always at the bottom of the column nearest the edge; a pad that would not fit beside its
/// stick is drawn smaller rather than over it; and the key picker finds what is typed.
struct PadGridTests {
    @Test func oneOrTwoButtonsAreAColumnAsTheyAlwaysWere() {
        #expect(PadGrid.columns(1) == 1)
        #expect(PadGrid.columns(2) == 1)
        #expect(PadGrid.slot(0, of: 2) == PadGrid.Slot(column: 0, row: 0))
        #expect(PadGrid.slot(1, of: 2) == PadGrid.Slot(column: 0, row: 1), "the second above the first")
    }

    @Test func moreButtonsAreTwoHighAndAsWideAsItTakes() {
        #expect(PadGrid.columns(3) == 2)
        #expect(PadGrid.columns(4) == 2)
        #expect(PadGrid.columns(5) == 3)
        #expect(PadGrid.columns(6) == 3)
        for n in 1...6 { #expect(PadGrid.rows(n) <= 2, "\(n) buttons are at most two high") }
    }

    @Test func everyButtonHasAPlaceOfItsOwnTheFirstUnderTheThumb() {
        for n in 1...6 {
            let slots = (0..<n).map { PadGrid.slot($0, of: n) }
            #expect(Set(slots.map { "\($0.column),\($0.row)" }).count == n, "\(n) buttons share a place")
            #expect(slots[0] == PadGrid.Slot(column: 0, row: 0))
            for s in slots {
                #expect(s.column < PadGrid.columns(n))
                #expect(s.row < PadGrid.rows(n))
            }
        }
    }

    @Test func theSizeAskedForIsKeptWhereItFits() {
        #expect(abs(PadGrid.fit(width: 900, height: 400, scale: 100, count: 2) - 1.0) < 0.001)
        #expect(abs(PadGrid.fit(width: 1200, height: 600, scale: 140, count: 2) - 1.4) < 0.001)
    }

    @Test func sixButtonsAtTheLargestSizeShrinkToFitAPhoneOnItsSide() {
        // An iPhone on its side, less the rail: the stick and a three-wide grid at 140% need over 700.
        let fit = PadGrid.fit(width: 600, height: 300, scale: 140, count: 6)
        #expect(fit < 1.4)
        let stick = PadGrid.stick * fit
        let grid = (3 * PadGrid.button + 2 * PadGrid.gap) * fit
        #expect(PadGrid.margin * 2 + stick + PadGrid.between + grid <= 600.5, "the stick and the grid overlap at \(fit)")
    }

    @Test func thePickerFindsWhatIsTypedWhateverTheCase() {
        let choices = [
            KeyPicker.Choice(code: Pad.same, label: "Same as the pad (↑)"),
            KeyPicker.Choice(code: 48, label: "ENTER"),
            KeyPicker.Choice(code: 55, label: "SPACE"),
        ]
        #expect(KeyPicker.matching(choices, "").count == 3)
        #expect(KeyPicker.matching(choices, " ent ").map(\.code) == [48])
        #expect(KeyPicker.matching(choices, "zz").isEmpty)
    }
}
