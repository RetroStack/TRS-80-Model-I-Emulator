import Foundation
import Testing
@testable import TRS80

/// Settings' Machine page marks the part a change waits in, as the desktop's Machine tab does.
///
/// A machine without an Expansion Interface holds `"ei": null` in its JSON, and that null was read
/// as an interface fitted: every such machine opened with Expansion marked as changed.
struct MachinePartsTests {
    @Test func everyPresetOpensWithNoPartMarked() throws {
        let presets = Machine.presets()
        #expect(!presets.isEmpty, "the presets were not found")
        for preset in presets {
            let machine = try #require(Machine(config: preset.name, look: Look()), "\(preset.name)")
            let opened = machine.configJSON()
            let printer = machine.editConfig(opened, "none", from: opened)?.printer ?? "none"
            let edits = MachineEdits(
                edited: machineObject(opened), opened: machineObject(opened),
                printer: printer, openedPrinter: printer)
            #expect(edits.parts.isEmpty, "\(preset.name): \(edits.parts)")
        }
    }

    @Test func aChangeMarksOnlyThePartItIsIn() throws {
        let machine = try #require(Machine(config: "", look: Look()))
        let opened = machine.configJSON()
        var edited = machineObject(opened)
        edited["lowercase_mod"] = !(edited["lowercase_mod"] as? Bool ?? false)
        let edits = MachineEdits(
            edited: edited, opened: machineObject(opened), printer: "none", openedPrinter: "none")
        #expect(edits.parts == [.model])
        #expect(edits.changed("lowercase_mod"))
        #expect(!edits.changed("ram"))
    }

    @Test func fittingTheInterfaceMarksExpansion() throws {
        let machine = try #require(Machine(config: "", look: Look()))
        let opened = machine.configJSON()
        let fitted = try #require(machine.editConfig(opened, "ei", true, from: opened))
        let edits = MachineEdits(
            edited: machineObject(fitted.config), opened: machineObject(opened),
            printer: fitted.printer, openedPrinter: "none")
        #expect(edits.parts.contains(.expansion))
        #expect(edits.eiChanged)
    }
}
