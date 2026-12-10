import Foundation
import Testing

/// What the app draws is listed in its string catalogue, where it can be reviewed and checked in
/// one place, and translated. Every label was an inline literal and nothing listed them, which is
/// how the two apps' wording drifted apart.
///
/// SwiftUI looks a literal label up by its text, so the catalogue changes nothing on screen. A
/// label with a value in it is a readout, and is left out.
struct StringCatalogTests {
    static let app = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent()          // .../TRS80Tests
        .deletingLastPathComponent()          // .../ios
        .appendingPathComponent("TRS80")

    @Test("Every label the app draws is in the string catalogue")
    func everyLabelIsListed() throws {
        let data = try Data(contentsOf: Self.app.appendingPathComponent("Localizable.xcstrings"))
        let top = try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
        let keys = Set((top["strings"] as? [String: Any] ?? [:]).keys)
        let call = try Regex(#"(?:\b(?:Text|Button|Label|Toggle|Section|Picker|TextField|SecureField|ProgressView|Menu)\(|\.(?:navigationTitle|accessibilityLabel|accessibilityHint|help|alert|confirmationDialog)\(|String\(localized: )"((?:[^"\\]|\\.)*)""#)
        let words = try Regex("[A-Za-z]{2}")
        var missing: [String] = []
        let files = try FileManager.default.contentsOfDirectory(at: Self.app, includingPropertiesForKeys: nil)
        for file in files where file.pathExtension == "swift" {
            let text = try String(contentsOf: file, encoding: .utf8)
            for line in text.split(separator: "\n") {
                if line.trimmingCharacters(in: .whitespaces).hasPrefix("//") { continue }
                for match in String(line).matches(of: call) {
                    guard let raw = match.output[1].substring.map(String.init) else { continue }
                    if raw.contains("\\(") || raw.firstMatch(of: words) == nil { continue }
                    let key = raw.replacingOccurrences(of: "\\\"", with: "\"")
                    if !keys.contains(key) { missing.append("\(file.lastPathComponent): \(key)") }
                }
            }
        }
        #expect(missing.isEmpty, "\(missing.joined(separator: "\n"))")
    }
}
