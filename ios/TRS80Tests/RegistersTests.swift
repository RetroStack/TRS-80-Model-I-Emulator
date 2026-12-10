import Testing
@testable import TRS80

/// What the register pills say, and what a tap's tip is read as.
struct RegistersTests {
    private let pc = RegisterCell(key: "pc", name: "PC", value: "7D00", set: nil, spoken: "PC 7D00")
    private let zero = RegisterCell(key: "f.z", name: "Z", value: "", set: true, spoken: "Z set")
    private let carry = RegisterCell(key: "f.c", name: "C", value: "", set: false, spoken: "C clear")

    /// A cell says what the library says for it, which the core builds for all three front ends.
    @Test func eachCellSaysWhatTheLibrarySays() {
        #expect(RegisterPills.spoken(cell: pc, lit: false) == "PC 7D00")
        #expect(RegisterPills.spoken(cell: zero, lit: false) == "Z set")
    }

    /// The yellow is never the only way to tell: a lit cell says so in words.
    @Test func aLitCellSaysItChanged() {
        #expect(RegisterPills.spoken(cell: pc, lit: true) == "PC 7D00, changed")
        #expect(RegisterPills.spoken(cell: carry, lit: true) == "C clear, changed")
    }

    /// The readout's groups and flash, as the library writes them.
    @Test func theReadoutIsReadIntoGroupsAndAFlash() {
        let debug = Debug.of(
            #"""
            {"groups":[{"title":"Flags","cells":[{"key":"f.z","name":"Z","value":"","set":true,"spoken":"Z set"}]}],
             "flash":{"stop":3,"changed":["pc","hl"],"ms":1500}}
            """#
        )
        #expect(debug.groups == [RegisterGroup(title: "Flags", cells: [zero])])
        #expect(debug.flash == Flash(stop: 3, changed: ["pc", "hl"], ms: 1500))
    }

    /// A value comes back as a place and a sentence; the library's `null` is no tip at all.
    @Test func aTipIsAPlaceAndASentenceOrNothing() {
        #expect(
            Tip.of(#"{"start":6,"len":2,"text":"HL = 3C00 (15360)"}"#)
                == Tip(start: 6, len: 2, text: "HL = 3C00 (15360)")
        )
        #expect(Tip.of("null") == nil)
        #expect(Tip.of(nil) == nil)
    }
}
