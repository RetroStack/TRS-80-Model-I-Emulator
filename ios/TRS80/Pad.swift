import Foundation

/// The game pad, as it is configured.
///
/// Decided in Rust — see `pad.rs` — and carried here only to be drawn and edited. The app
/// never works out which key a thumb is on; it sends where the thumb is and asks.
struct Pad: Hashable {
    /// One of the buttons under the right thumb.
    struct PadButton: Hashable {
        var code: Int
        var label: String
    }

    /// The four keys the joystick posts.
    struct Stick: Hashable {
        var up: Int
        var down: Int
        var left: Int
        var right: Int
    }

    /// A controller's control that does what the drawn pad's matching control does.
    static let same = -2
    /// A controller's control that does nothing.
    static let nothing = -1

    var on: Bool
    var leftHanded: Bool
    var opacity: Int
    var scale: Int
    var diagonals: Bool
    var deadZone: Int
    var stick: Stick
    /// `buttons[0]` is the one where the thumb rests.
    var buttons: [PadButton]
    /// What each control of a game controller does, by its number in `PadControl`: `Pad.same`,
    /// `Pad.nothing`, or a key's matrix position.
    var controller: [Int]
    /// The key each controller control posts while it is `Pad.same`, or -1 for none: Rust decides
    /// what the drawn pad's matching control is, and says.
    var follows: [Int]
    /// The profiles' names, and which is in use. Read only here: they change through Rust.
    var profiles: [String]
    var profile: Int
    /// What the sheet may offer: Rust's limits, sent with the pad.
    var maxButtons: Int
    var labelMax: Int
    var maxProfiles: Int

    /// The pad as an edit from the sheet: everything but the profiles, which change only through
    /// `Machine.padProfile`. Rust writes an edit without them into the profile in use.
    func json() -> String {
        let object: [String: Any] = [
            "on": on,
            "leftHanded": leftHanded,
            "opacity": opacity,
            "scale": scale,
            "diagonals": diagonals,
            "deadZone": deadZone,
            "stick": ["up": stick.up, "down": stick.down,
                      "left": stick.left, "right": stick.right],
            "buttons": buttons.map { ["code": $0.code, "label": $0.label] },
            "controller": controller,
        ]
        guard let data = try? JSONSerialization.data(withJSONObject: object),
              let text = String(data: data, encoding: .utf8)
        else { return "{}" }
        return text
    }

    /// Whatever the JSON says, with a working pad for anything it does not.
    ///
    /// Rust has already repaired the stored blob by the time this sees it — this only has
    /// to survive the library not answering at all.
    static func of(_ json: String) -> Pad {
        let o = Readout.object("pad", json) ?? [:]
        let s = o["stick"] as? [String: Any] ?? [:]
        let b = o["buttons"] as? [[String: Any]] ?? []
        let c = o["controller"] as? [Int] ?? []
        let f = o["follows"] as? [Int] ?? []
        let p = o["profiles"] as? [[String: Any]] ?? []
        let count = PadControl.allCases.count
        return Pad(
            on: o["on"] as? Bool ?? false,
            leftHanded: o["leftHanded"] as? Bool ?? false,
            opacity: o["opacity"] as? Int ?? 65,
            scale: o["scale"] as? Int ?? 100,
            diagonals: o["diagonals"] as? Bool ?? true,
            deadZone: o["deadZone"] as? Int ?? 25,
            stick: Stick(
                up: s["up"] as? Int ?? 51,
                down: s["down"] as? Int ?? 52,
                left: s["left"] as? Int ?? 53,
                right: s["right"] as? Int ?? 54
            ),
            buttons: b.map {
                PadButton(code: $0["code"] as? Int ?? 0, label: $0["label"] as? String ?? "?")
            },
            controller: (0..<count).map { $0 < c.count ? c[$0] : Pad.same },
            follows: (0..<count).map { $0 < f.count ? f[$0] : -1 },
            profiles: p.map { $0["name"] as? String ?? "?" },
            profile: o["profile"] as? Int ?? 0,
            maxButtons: o["maxButtons"] as? Int ?? 6,
            labelMax: o["labelMax"] as? Int ?? 6,
            maxProfiles: o["maxProfiles"] as? Int ?? 16
        )
    }
}
