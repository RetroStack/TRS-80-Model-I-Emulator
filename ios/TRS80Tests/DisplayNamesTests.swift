import Foundation
import Testing
@testable import TRS80

/// The picture's two switches go by the desktop's names, Scanline Gaps and Green Phosphor, and a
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

    /// In Title Case since the Lectern rework, as the desktop's rows and Android's are.
    @Test func theSwitchesGoByTheDesktopsNames() throws {
        let page = try #require(OneNameTests.sources().first { $0.0 == "SettingsView.swift" })
        let text = page.1.joined(separator: "\n")
        #expect(text.contains("String(localized: \"Scanline Gaps\")"))
        #expect(text.contains("String(localized: \"Green Phosphor\")"))
        #expect(!text.contains("\"Scanlines\""))
        #expect(!text.contains("\"Green screen\""))
    }
}
