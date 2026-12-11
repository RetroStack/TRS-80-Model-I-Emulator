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

    /// The engine says which it is, with no machine running: its name, its build, the copyright
    /// lines the About page's foot carries, and where to report a problem.
    func testTheEngineSaysWhichItIs() {
        let about = Machine.about()
        XCTAssertEqual(about.name, "TRS-80 Model I")
        XCTAssertEqual(about.engine.count, 2, "\(about.engine)")
        XCTAssertTrue(about.engine[0].hasPrefix("engine "), "\(about.engine)")
        XCTAssertTrue(about.engine[1].contains("snapshot format"), "\(about.engine)")
        XCTAssertTrue(about.report.hasSuffix("/issues"), about.report)
        XCTAssertTrue(about.copyright.first?.hasPrefix("© ") == true, "\(about.copyright)")
        XCTAssertTrue(about.copyright.contains("Released under the MIT License"), "\(about.copyright)")
    }

    /// Licences shows the project's licence and its NOTICE, as they are compiled in, the same the
    /// desktop's Licences window shows.
    func testLicencesAreTheProjectsLicenceAndNotice() {
        let all = Machine.licences()
        XCTAssertEqual(all.map(\.title), ["LICENSE", "NOTICE.md"])
        XCTAssertTrue(all.allSatisfy { !$0.text.isEmpty }, "a licence came without its text")
    }
}
