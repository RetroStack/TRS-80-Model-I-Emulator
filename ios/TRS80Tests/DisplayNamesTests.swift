import Foundation
import Testing
@testable import TRS80

/// The picture's two switches go by the desktop's names, Scanline gaps and Green phosphor, and a
/// first launch has the gaps on and the phosphor white, as the desktop does. The phones said
/// Scanlines and Green screen, and started with the gaps off. A choice already stored is kept.
struct DisplayNamesTests {
    @Test func aFirstLaunchHasScanlineGapsOnAndThePhosphorWhite() throws {
        let defaults = try #require(UserDefaults(suiteName: "DisplayNamesTests"))
        defaults.removePersistentDomain(forName: "DisplayNamesTests")
        #expect(Look.saved(in: defaults) == Look(green: false, scanlines: true))
        defaults.set(false, forKey: "scanlines")
        defaults.set(true, forKey: "green")
        #expect(Look.saved(in: defaults) == Look(green: true, scanlines: false))
        defaults.removePersistentDomain(forName: "DisplayNamesTests")
    }

    @Test func theSwitchesGoByTheDesktopsNames() throws {
        let sheets = try #require(OneNameTests.sources().first { $0.0 == "SettingsSheet.swift" })
        let text = sheets.1.joined(separator: "\n")
        #expect(text.contains("Text(\"Scanline gaps\")"))
        #expect(text.contains("Text(\"Green phosphor\")"))
        #expect(!text.contains("Text(\"Scanlines\")"))
        #expect(!text.contains("Text(\"Green screen\")"))
    }
}
