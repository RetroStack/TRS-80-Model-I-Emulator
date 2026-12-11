import Foundation

/// What the editor draws while debugging, decoded from `Native.Text.debug`.
///
/// Decided in Rust — see `emu/debug.rs` — and only drawn here: which lines hold breakpoints, which line
/// the processor is on, and why it stopped are all answers that side gives.
struct Debug: Equatable {
    var paused = false
    var pc = 0
    /// The top of the stack, and where HL points: the other two places a browser is sent.
    var sp = 0
    var hl = 0
    /// Why the machine stopped, when it stopped itself: a breakpoint or a watchpoint.
    var stopped: String?
    /// The source line the processor is on, when this source is what is in the machine.
    var line: Int?
    /// Every line with a breakpoint mark, ascending.
    var breaks: [Int] = []
    /// Whether the marks can be trusted; when not, `note` says why.
    var live = false
    var note = ""
    /// The registers in the core's groups, for the pills.
    var groups: [RegisterGroup] = []
    /// What the last stop changed, and for how long to light it.
    var flash = Flash()
    var watches: [Watch] = []
    /// Why it stopped or where it is, and why no line is marked when none is — in words.
    var place = ""
    /// Which stop this is, so each is followed once; nil while running. Only ever compared.
    var rest: String?
    /// A halted processor and dropped audio frames, in the bridge's words; nil when neither.
    var condition: String?

    /// A watched range; `write` true for writes, false for reads.
    struct Watch: Equatable, Hashable {
        var lo: Int
        var hi: Int
        var write: Bool
    }

    static func of(_ json: String) -> Debug {
        let o = Readout.object("debugger", json) ?? [:]
        return Debug(
            paused: o["paused"] as? Bool ?? false,
            pc: o["pc"] as? Int ?? 0,
            sp: o["sp"] as? Int ?? 0,
            hl: o["hl"] as? Int ?? 0,
            stopped: o["stopped"] as? String,
            line: o["line"] as? Int,
            breaks: o["breaks"] as? [Int] ?? [],
            live: o["live"] as? Bool ?? false,
            note: o["note"] as? String ?? "",
            groups: RegisterGroup.list(o["groups"]),
            flash: Flash.of(o["flash"]),
            watches: (o["watches"] as? [[String: Any]] ?? []).map {
                Watch(
                    lo: $0["lo"] as? Int ?? 0,
                    hi: $0["hi"] as? Int ?? 0,
                    write: $0["write"] as? Bool ?? false
                )
            },
            place: o["place"] as? String ?? "",
            rest: o["rest"] as? String,
            condition: o["condition"] as? String
        )
    }
}

/// A page of the memory browser, decoded from `trs80_memory`.
///
/// The character column and every reading of the cursor's bytes are Rust's, so this page shows
/// the same bytes the same way as every other front end.
struct MemoryPage: Equatable {
    var at = 0
    var rows: [Row] = []
    /// One line naming every reading of the cursor's bytes.
    var values = ""
    /// What the cursor's little-endian word points at, taken as an address.
    var pointsAt = ""
    /// The cursor's little-endian word, for following it as an address.
    var word = 0

    /// One row: its address, its bytes, and the bytes as the machine would draw them.
    struct Row: Equatable, Hashable {
        var addr: Int
        var bytes: [Int]
        var text: String
    }

    static func of(_ json: String) -> MemoryPage {
        let o = Readout.object("memory page", json) ?? [:]
        let v = o["values"] as? [String: Any] ?? [:]
        return MemoryPage(
            at: o["at"] as? Int ?? 0,
            rows: (o["rows"] as? [[String: Any]] ?? []).map {
                Row(
                    addr: $0["addr"] as? Int ?? 0,
                    bytes: $0["bytes"] as? [Int] ?? [],
                    text: $0["text"] as? String ?? ""
                )
            },
            values: v["note"] as? String ?? "",
            pointsAt: v["points_at"] as? String ?? "",
            word: v["word_le"] as? Int ?? 0
        )
    }
}
