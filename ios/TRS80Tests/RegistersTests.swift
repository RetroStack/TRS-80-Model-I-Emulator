import Testing
@testable import TRS80

/// What the register pills say, and what a tap's tip is read as.
struct RegistersTests {
    private let pc = RegisterCell(key: "pc", name: "PC", value: "7D00", set: nil)
    private let zero = RegisterCell(key: "f.z", name: "Z", value: "", set: true)
    private let carry = RegisterCell(key: "f.c", name: "C", value: "", set: false)
    private let word = RegisterCell(key: "stack0", name: "", value: "1234", set: nil)

    /// A register reads as its name and value, a flag as set or clear, and a stack word, which
    /// has no name, by its group.
    @Test func eachCellSaysWhatItShows() {
        #expect(RegisterPills.spoken(group: "Program", cell: pc, lit: false) == "PC 7D00")
        #expect(RegisterPills.spoken(group: "Flags", cell: zero, lit: false) == "Z set")
        #expect(RegisterPills.spoken(group: "Flags", cell: carry, lit: false) == "C clear")
        #expect(RegisterPills.spoken(group: "Stack", cell: word, lit: false) == "Stack 1234")
    }

    /// The yellow is never the only way to tell: a lit cell says so in words.
    @Test func aLitCellSaysItChanged() {
        #expect(RegisterPills.spoken(group: "Program", cell: pc, lit: true) == "PC 7D00, changed")
        #expect(RegisterPills.spoken(group: "Flags", cell: carry, lit: true) == "C clear, changed")
    }

    /// The readout's groups and flash, as the library writes them.
    @Test func theReadoutIsReadIntoGroupsAndAFlash() {
        let debug = Debug.of(
            #"""
            {"groups":[{"title":"Flags","cells":[{"key":"f.z","name":"Z","value":"","set":true}]}],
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
