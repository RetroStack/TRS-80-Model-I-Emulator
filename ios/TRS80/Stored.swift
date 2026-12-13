import Foundation

/// The name of each setting the app keeps in `UserDefaults`: written once, so a key spelt
/// differently in two places cannot read one setting and write another. The values are the ones
/// every installed copy has stored under, so nothing kept is lost. The chat's are beside it, in
/// its tab.
enum Stored {
    static let green = "green"
    static let scanlines = "scanlines"
    /// The machine last applied, as JSON.
    static let config = "config"
    static let sound = "sound"
    /// The game pad, as JSON.
    static let pad = "pad"
    /// Which keyboard is shown.
    static let keyboard = "keyboard"
    /// Whether the first-run tip has been dismissed.
    static let tipSeen = "tipSeen"
    /// Full view: whether the toolbar and the status bar are put away.
    static let barsHidden = "barsHidden"
    /// How see-through the drawn keyboard is, in percent.
    static let keyboardTransparency = "keyboardTransparency"
}
