import SwiftUI

/// What one assembly came back as.
struct Build {
    let ok: Bool
    let problems: [Problem]
    let segments: [Segment]
    let truncated: Int
    /// The machine, the origin, the entry and the size, in the one line every editor shows.
    let summary: String
    /// What the build did, worded in Rust as every editor words it, and whether it failed.
    let said: String
    let failed: Bool

    struct Problem {
        let line: Int
        let column: Int
        let length: Int
        let message: String
        let error: Bool
    }

    struct Segment {
        let note: String
        let lands: Bool
    }

    static func of(_ json: String) -> Build {
        let top = Readout.object("build", json) ?? [:]
        let r = top["report"] as? [String: Any] ?? [:]
        let problems = r["problems"] as? [[String: Any]] ?? []
        let segments = r["segments"] as? [[String: Any]] ?? []
        return Build(
            ok: r["ok"] as? Bool ?? false,
            problems: problems.map {
                Problem(
                    line: $0["line"] as? Int ?? 1,
                    // `col` is null where the assembler could not place the problem — which is
                    // a real answer, not a gap. Column 0 then means the whole line.
                    column: $0["col"] as? Int ?? 0,
                    length: $0["len"] as? Int ?? 0,
                    message: $0["message"] as? String ?? "",
                    error: ($0["severity"] as? String) == "error"
                )
            },
            segments: segments.map {
                Segment(note: $0["note"] as? String ?? "", lands: $0["lands"] as? Bool ?? false)
            },
            truncated: r["truncated"] as? Int ?? 0,
            summary: top["summary"] as? String ?? "",
            said: top["said"] as? String ?? "",
            failed: top["failed"] as? Bool ?? false
        )
    }
}
