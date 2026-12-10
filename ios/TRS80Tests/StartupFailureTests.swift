import Testing
@testable import TRS80

/// The startup-failure screen says which build failed, for a report: it said nothing of the
/// version, and the reason could not be selected.
struct StartupFailureTests {
    @Test func theVersionLineNamesTheBuild() {
        let line = StartupFailure.version([
            "CFBundleShortVersionString": "0.2.0",
            "CFBundleVersion": "12",
        ])
        #expect(line == "TRS-80 0.2.0 (12)")
        #expect(StartupFailure.version([:]) == "TRS-80 ? (?)")
    }
}
