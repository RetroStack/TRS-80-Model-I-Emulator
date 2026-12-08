import XCTest
@testable import TRS80

/// The About section says which build this is, and Copy diagnostics carries it ahead of the
/// engine's sections. Neither phone said its version, so a report could only say "the app".
final class AboutTests: XCTestCase {
    private let app = appLines(
        version: "0.2.0", build: "7", system: "iOS", systemVersion: "18.2", model: "iPhone16,2")

    func testTheAppSaysItsVersionTheSystemAndTheDevice() {
        XCTAssertEqual(app, ["app 0.2.0 (build 7)", "iOS 18.2", "iPhone16,2"])
    }

    /// The app's lines come first under their own heading, then the engine's, as Rust wrote them.
    func testDiagnosticsPutTheAppAheadOfTheEngine() {
        let text = diagnosticsText(app: app, engine: "## engine\nversion 0.2.0\n\n## machine\n16K\n\n")
        XCTAssertTrue(text.hasPrefix("## app\napp 0.2.0 (build 7)\n"), text)
        let app = text.range(of: "## app")!.lowerBound
        let engine = text.range(of: "## engine")!.lowerBound
        XCTAssertLessThan(app, engine)
        XCTAssertTrue(text.contains("## machine\n16K"), text)
        XCTAssertTrue(text.hasSuffix("16K\n"), "one newline at the end: \(text)")
    }

    /// The engine says which it is, with no machine running.
    func testTheEngineSaysWhichItIs() {
        let lines = Machine.about()
        XCTAssertEqual(lines.count, 3, "\(lines)")
        XCTAssertTrue(lines[0].hasPrefix("engine "), "\(lines)")
        XCTAssertTrue(lines[1].contains("snapshot format"), "\(lines)")
        XCTAssertTrue(lines[2].contains("/issues"), "\(lines)")
    }
}
