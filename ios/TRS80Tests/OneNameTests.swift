import Foundation
import Testing
@testable import TRS80

/// Each window and action goes by one name, the desktop's: Settings, not Setup, and the state
/// slot's Save State and Load State. And Done sits on the right of every sheet: the Media sheet
/// put it on the left, where every other sheet puts Cancel.
struct OneNameTests {
    /// Every line of the app's Swift sources, by file.
    static func sources() throws -> [(String, [String])] {
        let app = URL(fileURLWithPath: #filePath)  // .../ios/TRS80Tests/OneNameTests.swift
            .deletingLastPathComponent()
            .deletingLastPathComponent()
            .appendingPathComponent("TRS80")
        let names = try FileManager.default.contentsOfDirectory(atPath: app.path)
            .filter { $0.hasSuffix(".swift") }
        return try names.map { name in
            let text = try String(contentsOf: app.appendingPathComponent(name), encoding: .utf8)
            return (name, text.components(separatedBy: "\n"))
        }
    }

    @Test func nothingTheAppSaysCallsSettingsSetup() throws {
        let files = try Self.sources()
        #expect(!files.isEmpty)
        let quoted = try Regex(#""[^"\n]*Setup[^"\n]*""#)
        for (name, lines) in files {
            for line in lines where !line.trimmingCharacters(in: .whitespaces).hasPrefix("//") {
                #expect(line.firstMatch(of: quoted) == nil, "\(name): \(line)")
            }
        }
    }

    @Test func doneIsOnTheRightOfEverySheet() throws {
        var dones = 0
        for (name, lines) in try Self.sources() {
            for (at, line) in lines.enumerated() where line.contains("Button(\"Done\")") {
                dones += 1
                #expect(at > 0 && lines[at - 1].contains(".confirmationAction"), "\(name): \(line)")
            }
        }
        #expect(dones > 0)
    }

    @Test func theStateActionsAreSpokenAsTheDesktopNamesThem() {
        #expect(Tool.save.label == "Save State")
        #expect(Tool.load.label == "Load State")
    }
}
