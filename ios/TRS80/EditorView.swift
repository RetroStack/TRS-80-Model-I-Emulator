import SwiftUI

/// The assembly editor.
///
/// Two buttons, not one with a tick box: whether to run it is a decision made at the moment
/// of pressing, and a mode you have to check first is a mode you get wrong. **Compile** alone
/// changes nothing in the machine, which is what makes it the button you lean on while
/// fixing errors.
///
/// Everything it reports comes from one call — `Machine.assemble` — because *which button was
/// pressed* is a decision and it belongs in Rust: Compile must write nothing, and Compile &
/// run must refuse a program that would not all arrive rather than half-loading it and
/// hanging the machine.
struct EditorView: View {
    let machine: Machine

    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var scheme
    @State private var text = Self.template
    @State private var name = "src/program.asm"
    @State private var jump: CodeTextView.Jump?
    @State private var build: Build?
    @State private var note: String?
    @State private var failed = false
    @State private var sources: [String] = []

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Button("Compile") { assemble(inject: false, run: false) }
                        .buttonStyle(.borderedProminent)
                    Button("Compile & run") { assemble(inject: true, run: true) }
                        .buttonStyle(.borderedProminent)
                    Spacer()
                    Button("Save") {
                        if machine.writeSource(name, text) {
                            say("saved \(name)")
                        } else {
                            say(machine.message?.text ?? "could not save", wrong: true)
                        }
                    }
                }

                // The sources already in the app's storage, so a file can be opened without
                // a picker.
                if !sources.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            ForEach(sources, id: \.self) { file in
                                Button(file.split(separator: "/").last.map(String.init) ?? file) {
                                    if let source = machine.readSource(file) {
                                        text = source
                                        name = file
                                        build = nil
                                        say("opened \(file)")
                                    }
                                }
                                .font(.caption)
                            }
                        }
                    }
                }

                // The palette is asked for by theme rather than held in state: a colour chosen
                // against white is invisible against black, and the editor can be open when the
                // system flips.
                CodeTextView(
                    text: $text,
                    jump: $jump,
                    palette: Native.syntaxPalette(dark: scheme == .dark),
                    ink: .label
                )
                    .frame(minHeight: 240)
                    .background(Color(.secondarySystemBackground))
                    .clipShape(RoundedRectangle(cornerRadius: 6))

                if let note {
                    Text(note)
                        .font(.caption)
                        .foregroundStyle(failed ? Color.red : Color.secondary)
                }

                if let build {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 4) {
                            // Where the bytes would go, and whether that is anywhere useful.
                            ForEach(Array(build.segments.enumerated()), id: \.offset) { _, seg in
                                Text(seg.note)
                                    .font(.system(size: 11, design: .monospaced))
                                    .foregroundStyle(seg.lands ? Color.secondary : Color.red)
                            }
                            // One tappable row per problem, because "go to the mistake" is
                            // the only thing anybody wants to do with one.
                            ForEach(Array(build.problems.enumerated()), id: \.offset) { _, p in
                                Button {
                                    jump = CodeTextView.Jump(
                                        line: p.line, column: p.column, length: p.length
                                    )
                                } label: {
                                    Text("\(p.line):\(p.column + 1)  \(p.message)")
                                        .font(.system(size: 11, design: .monospaced))
                                        .foregroundStyle(p.error ? Color.red : Color.secondary)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                }
                            }
                            if build.truncated > 0 {
                                Text("... and \(build.truncated) more, not listed")
                                    .font(.caption)
                                    .foregroundStyle(.red)
                            }
                        }
                    }
                    .frame(maxHeight: 160)
                }
            }
            .padding()
            .navigationTitle("Assembler")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            }
        }
        .task { if sources.isEmpty { sources = machine.sourceFiles() } }
    }

    private func assemble(inject: Bool, run: Bool) {
        let out = Build.of(machine.assemble(text, origin: Self.origin, inject: inject, run: run))
        build = out
        if !out.ok {
            let n = out.problems.filter(\.error).count
            say("\(n) error\(n == 1 ? "" : "s")", wrong: true)
            // Straight to the first, which is where you were going anyway.
            if let first = out.problems.first {
                jump = CodeTextView.Jump(
                    line: first.line, column: first.column, length: first.length
                )
            }
        } else if let refused = out.refused {
            say("not loaded: \(refused)", wrong: true)
        } else if let wrote = out.wrote {
            let at = out.started.map {
                ", running at " + String(format: "%04X", $0)
            } ?? ""
            say("loaded \(wrote) bytes" + at)
        } else {
            say("assembled \(out.bytes) bytes - \(out.where_)")
        }
    }

    private func say(_ text: String, wrong: Bool = false) {
        note = text
        failed = wrong
    }

    /// Where a source with no `ORG` of its own is assembled.
    private static let origin = 0x7D00

    private static let template = """
    \tORG\t7D00h

    START:\tRET

    \tEND\tSTART
    """
}

/// What one assembly came back as.
struct Build {
    let ok: Bool
    let bytes: Int
    let where_: String
    let problems: [Problem]
    let segments: [Segment]
    let truncated: Int
    let wrote: Int?
    let started: Int?
    let refused: String?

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
        let top = (try? JSONSerialization.jsonObject(with: Data(json.utf8))) as? [String: Any] ?? [:]
        let r = top["report"] as? [String: Any] ?? [:]
        let problems = r["problems"] as? [[String: Any]] ?? []
        let segments = r["segments"] as? [[String: Any]] ?? []
        let loaded = top["loaded"] as? [String: Any]
        return Build(
            ok: r["ok"] as? Bool ?? false,
            bytes: r["bytes"] as? Int ?? 0,
            where_: segments.first?["note"] as? String ?? "nothing to load",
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
            wrote: loaded?["wrote"] as? Int,
            started: loaded?["started"] as? Int,
            refused: top["refused"] as? String
        )
    }
}
