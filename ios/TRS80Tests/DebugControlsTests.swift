import Testing
@testable import TRS80

/// One set of debugger controls for the debug sheet and the editor's strip. They differed in
/// which controls there were (the sheet had no Over), what they were called (Run, Continue) and
/// in what order.
struct DebugControlsTests {
    @Test func bothPlacesOfferTheSameFiveUnderTheDesktopsNames() {
        #expect(DebugControl.allCases.map(\.caption) == ["Resume", "Pause", "Step", "Over", "At PC"])
    }

    @Test func steppingWaitsForAStoppedMachineAndAtPCForAPlaceToGo() {
        #expect(DebugControl.allCases.filter { $0.enabled(paused: true, atPC: false) }
            == [.resume, .step, .over])
        #expect(DebugControl.allCases.filter { $0.enabled(paused: false, atPC: true) }
            == [.pause, .atPC])
    }
}
