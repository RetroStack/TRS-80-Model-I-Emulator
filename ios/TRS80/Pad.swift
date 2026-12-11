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

    var on: Bool
    var leftHanded: Bool
    var opacity: Int
    var scale: Int
    var diagonals: Bool
    var deadZone: Int
    var stick: Stick
    /// `buttons[0]` is the **bottom** one, where the thumb rests.
    var buttons: [PadButton]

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
            }
        )
    }
}
