import Foundation

/// The registers as the core groups them, decoded from the debug readout's `groups`.
///
/// Every name, value and grouping is Rust's (`Registers::groups`), so these pills, the desktop's
/// and Android's cannot come to disagree about a number or the row it belongs in.
struct RegisterGroup: Equatable, Hashable {
    let title: String
    let cells: [RegisterCell]

    static func list(_ groups: Any?) -> [RegisterGroup] {
        (groups as? [[String: Any]] ?? []).map { g in
            RegisterGroup(
                title: g["title"] as? String ?? "",
                cells: (g["cells"] as? [[String: Any]] ?? []).map { c in
                    RegisterCell(
                        key: c["key"] as? String ?? "",
                        name: c["name"] as? String ?? "",
                        value: c["value"] as? String ?? "",
                        set: c["set"] as? Bool,
                        spoken: c["spoken"] as? String ?? ""
                    )
                }
            )
        }
    }
}

/// One value in the readout: a register's `name` and `value`, a flag's `set` with no value, or a
/// word of the stack with no name.
struct RegisterCell: Equatable, Hashable {
    let key: String
    let name: String
    let value: String
    let set: Bool?
    /// What a screen reader says for it, from the library: see `RegisterPills.spoken`.
    var spoken = ""
}

/// What the machine's last stop changed: the keys to light, for `ms` from the moment `stop` moves
/// on. Decided in Rust, which lights nothing while the machine runs and never lights R.
struct Flash: Equatable {
    var stop = 0
    var changed: Set<String> = []
    var ms = 1500

    static func of(_ flash: Any?) -> Flash {
        guard let f = flash as? [String: Any] else { return Flash() }
        return Flash(
            stop: f["stop"] as? Int ?? 0,
            changed: Set(f["changed"] as? [String] ?? []),
            ms: f["ms"] as? Int ?? 1500
        )
    }
}

/// When a stop's changes were first drawn, so they light for `ms` from then, as Rust says, and
/// not again. The pills lit a stop's changes every time they appeared, so switching tabs or
/// opening the debugger again lit an old stop's changes for another second and a half.
///
/// One for the app, shared by every set of pills: the editor's tab and the debugger sheet show
/// the same stop.
@MainActor
final class FlashSeen {
    static let app = FlashSeen()

    private var stop = Int.min
    private var at: TimeInterval = 0

    /// How long `flash` has left to light at `now`, in milliseconds: all of it the first time.
    func left(_ flash: Flash, now: TimeInterval) -> Int {
        if flash.stop != stop {
            stop = flash.stop
            at = now
        }
        return max(0, Int(((at + Double(flash.ms) / 1000) - now) * 1000))
    }
}

/// What a word in the source holds: its place and length in UTF-16 units, and what to show.
struct Tip: Equatable {
    let start: Int
    let len: Int
    let text: String

    /// Nil for Rust's `null`, which means the word holds nothing worth saying.
    static func of(_ json: String?) -> Tip? {
        guard let json,
              let t = (try? JSONSerialization.jsonObject(with: Data(json.utf8))) as? [String: Any],
              let start = t["start"] as? Int,
              let len = t["len"] as? Int,
              let text = t["text"] as? String
        else { return nil }
        return Tip(start: start, len: len, text: text)
    }
}
