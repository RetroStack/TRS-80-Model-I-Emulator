import Foundation
import Testing
@testable import TRS80

/// Whether Setup has anything to apply.
///
/// The sheet kept the machine as the library wrote it, in its own field order, and compared it
/// with its edits re-encoded with sorted keys. The two never matched, so the sheet always said
/// "Apply and restart", and the button power-cycled the machine for nothing, losing RAM and any
/// typed program. Both sides now go through one spelling.
struct SetupChangesTests {
    @Test func everyPresetOpensWithNothingToApply() throws {
        let presets = Machine.presets()
        #expect(!presets.isEmpty, "the presets were not found")
        for preset in presets {
            let machine = try #require(Machine(config: preset.name, look: Look()), "\(preset.name)")
            let opened = machine.configJSON()
            #expect(!machineChanged(machineObject(opened), from: opened), "\(preset.name)")
        }
    }

    @Test func anEditIsSomethingToApply() throws {
        let machine = try #require(Machine(config: "", look: Look()))
        let opened = machine.configJSON()
        var edited = machineObject(opened)
        edited["lowercase_mod"] = !(edited["lowercase_mod"] as? Bool ?? false)
        #expect(machineChanged(edited, from: opened))
    }
}
