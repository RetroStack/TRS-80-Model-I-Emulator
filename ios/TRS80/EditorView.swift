import SwiftUI

/// What the editor keeps while it is closed.
///
/// Held by `ContentView` rather than inside the sheet, which is built afresh every time it
/// opens: a source typed, compiled and stopped at a breakpoint would otherwise be gone the moment
/// the sheet was dismissed to watch the program run. The breakpoints are not here — they are lines
/// kept in Rust, beside the machine, and they outlive the sheet on their own.
@Observable
final class EditorModel {
    var text = EditorView.template
    var name = "src/program.asm"
    var build: Build?
    var note: String?
    var failed = false
    /// Whether the buffer is empty, so there is nothing to assemble. Stored rather than worked out
    /// from `text` in `body`, which would rebuild the editor on every keystroke.
    var blank = false
    /// Whether it has changed since it was opened or saved. Not at first: the template is a place
    /// to start, not work to keep.
    var unsaved = false
    /// Which of the report, the memory browser and the watch list is showing.
    var pane = Pane.report
    /// The memory browser's page, cursor and fields.
    let memory = MemoryState()
}

/// The assembly editor, and the debugger in it.
///
/// Three buttons, not one with switches: what to do with the program is a decision made at the
/// moment of pressing, and a mode you have to check first is a mode you get wrong. **Compile**
/// alone changes nothing in the machine, which is what makes it the button you lean on while
/// fixing errors. **Load** puts it in and stops at the entry, which is where debugging starts.
///
/// Everything it reports comes from Rust — which button was pressed, where a tap on a line lands,
/// whether the marks can be trusted and why the machine stopped are all decisions, and they are
/// made once there rather than here and again in Kotlin.
struct EditorView: View {
    let machine: Machine
    @Bindable var model: EditorModel
    /// Whether the machine is paused, and where — as the parent last read them.
    ///
    /// Passed in rather than read from `machine.status` here: that changes sixty times a second
    /// while the machine runs, and a view reading it would be rebuilt as often, along with the
    /// text view inside it, which compares the whole buffer every time it is.
    let paused: Bool
    let pausedAt: Int?
    /// The cycle count it stopped at, which tells a breakpoint hit again at the same address
    /// from the last stop there.
    let pausedCycles: UInt64?

    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var scheme
    @State private var jump: CodeTextView.Jump?
    @State private var show: Int?
    @State private var sources: [String] = []
    @State private var debug = Debug()
    /// Moved on by anything here that changes what the readout would say, so it is read again.
    @State private var asked = 0

    private struct Poll: Hashable {
        let paused: Bool
        let at: Int?
        let cycles: UInt64?
        let asked: Int
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 8) {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack {
                            // Nothing to assemble in an empty buffer.
                            Group {
                                Button("Compile") { assemble(inject: false, run: false) }
                                Button("Load") { assemble(inject: true, run: false) }
                                Button("Compile & run") { assemble(inject: true, run: true) }
                            }
                            .disabled(model.blank)
                            Button("Save") {
                                if machine.writeSource(model.name, model.text) {
                                    model.unsaved = false
                                    say("saved \(model.name)")
                                } else {
                                    say(machine.message?.text ?? "could not save", wrong: true)
                                }
                            }
                            .buttonStyle(.bordered)
                            .disabled(!model.unsaved)
                        }
                        .buttonStyle(.borderedProminent)
                    }

                    strip

                    // The sources already in the app's storage, so a file can be opened without
                    // a picker.
                    if !sources.isEmpty {
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 8) {
                                ForEach(sources, id: \.self) { file in
                                    Button(file.split(separator: "/").last.map(String.init) ?? file) {
                                        if let source = machine.readSource(file) {
                                            model.text = source
                                            // Set here: only typing reports an edit.
                                            model.blank = source.allSatisfy(\.isWhitespace)
                                            model.unsaved = false
                                            // A different document: its line 40 is not the last
                                            // one's.
                                            machine.edited(newDocument: true)
                                            asked += 1
                                            model.name = file
                                            model.build = nil
                                            say("opened \(file)")
                                        }
                                    }
                                    .font(.caption)
                                }
                            }
                        }
                    }

                    // The palette is asked for by theme rather than held in state: a colour chosen
                    // against white is invisible against black, and the editor can be open when
                    // the system flips.
                    CodeTextView(
                        text: $model.text,
                        jump: $jump,
                        show: $show,
                        palette: Native.syntaxPalette(dark: scheme == .dark),
                        ink: .label,
                        breaks: Set(debug.breaks),
                        live: debug.live,
                        current: debug.line,
                        mark: .systemRed,
                        onGutterTap: { line in
                            machine.toggleBreak(line)
                            asked += 1
                        },
                        onEdited: {
                            // The map is stale now — its line numbers may no longer describe the
                            // buffer — and only this side can see that happen.
                            machine.edited(newDocument: false)
                            if debug.live { asked += 1 }
                            // Assigned only on a change: an observed property notifies on every
                            // assignment, equal or not.
                            if !model.unsaved { model.unsaved = true }
                            let blank = model.text.allSatisfy(\.isWhitespace)
                            if model.blank != blank { model.blank = blank }
                        }
                    )
                    .frame(height: 260)
                    .background(Color(.secondarySystemBackground))
                    .clipShape(RoundedRectangle(cornerRadius: 6))

                    // Said in words, because a hollow dot does not explain itself.
                    if !debug.breaks.isEmpty && !debug.note.isEmpty {
                        Text("breakpoints: \(debug.note)")
                            .font(.caption)
                            .foregroundStyle(.red)
                    }

                    // The registers, the flags and the top of the stack, as the core renders
                    // them for every front end. They wrap at the spaces between fields, which on
                    // a phone is what lays them out in rows.
                    Text(debug.registers)
                        .font(.system(size: 10, design: .monospaced))
                        .foregroundStyle(.secondary)

                    if let note = model.note {
                        Text(note)
                            .font(.caption)
                            .foregroundStyle(model.failed ? Color.red : Color.secondary)
                    }

                    Picker("Panel", selection: $model.pane) {
                        ForEach(Pane.allCases) { Text($0.rawValue).tag($0) }
                    }
                    .pickerStyle(.segmented)

                    switch model.pane {
                    case .report:
                        if let build = model.build { report(build) }
                    case .memory:
                        MemoryPane(machine: machine, memory: model.memory, debug: debug)
                    case .watch:
                        WatchPane(machine: machine, memory: model.memory, debug: debug) {
                            asked += 1
                        }
                    }
                }
                .padding()
            }
            .navigationTitle("Assembler")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            }
        }
        .task { if sources.isEmpty { sources = machine.sourceFiles() } }
        // At every stop and every step; while the machine runs, twice a second is enough to watch
        // the registers go by. Keyed on the cycle count as well as the address, because a
        // breakpoint hit again at the same address is a new stop with new registers.
        .task(id: Poll(paused: paused, at: pausedAt, cycles: pausedCycles, asked: asked)) {
            debug = machine.debug()
            // Once more when the machine has had a slice to act on it: a watch or a breakpoint is
            // posted to the machine thread and reaches the published view a moment later.
            try? await Task.sleep(for: .milliseconds(100))
            debug = machine.debug()
            guard !paused else { return }
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(500))
                if Task.isCancelled { break }
                debug = machine.debug()
            }
        }
        // Follow the machine: scroll once to each new stop's line — a breakpoint, a step, a pause,
        // a Load — so the view is otherwise left where the reader put it. Keyed on the stop rather
        // than the program counter, which a breakpoint hit again at the same address, or a second
        // Load onto the same entry, leaves unchanged. While it runs there is no stop and no line.
        .onChange(of: debug.rest) { _, _ in
            if let line = debug.line { show = line }
        }
    }

    /// Continue, pause, step, step over, and why the machine is where it is.
    ///
    /// The same five the desktop's editor has, drawn the way this app draws its toolbar. Continue
    /// goes through Resume, which steps off a breakpoint the machine is sitting on — so it makes
    /// progress even when the stop was on the very instruction it is at.
    ///
    /// Each is greyed while it could do nothing useful. Step and Over wait for a stopped machine:
    /// stepping a running one stops it wherever it happens to be, which is Pause's job. Show PC
    /// waits for a line, and the sentence under the buttons says why there is none.
    private var strip: some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(spacing: 2) {
                IconButton(icon: .play, caption: "Continue", enabled: debug.paused) {
                    machine.resume()
                }
                IconButton(icon: .pause, caption: "Pause", enabled: !debug.paused) {
                    machine.pause()
                }
                IconButton(icon: .step, caption: "Step", enabled: debug.paused) {
                    machine.step()
                }
                IconButton(icon: .over, caption: "Over", enabled: debug.paused) {
                    machine.stepOver()
                }
                IconButton(icon: .atPC, caption: "Show PC", enabled: debug.line != nil) {
                    show = debug.line
                }
            }
            // Why it stopped or where it is, and — when no line is marked — why not, from Rust
            // like every other front end's. A row of its own under the buttons, which left it a
            // narrow column beside them that cut the reason off.
            Text(debug.place)
                .font(.caption)
                .foregroundStyle(debug.stopped != nil ? Color.red : Color.secondary)
                .lineLimit(3)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    /// Where the bytes would go, and what is wrong.
    private func report(_ build: Build) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 4) {
                // Where the bytes would go, and whether that is anywhere useful.
                ForEach(Array(build.segments.enumerated()), id: \.offset) { _, seg in
                    Text(seg.note)
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(seg.lands ? Color.secondary : Color.red)
                }
                // One tappable row per problem, because "go to the mistake" is the only thing
                // anybody wants to do with one.
                ForEach(Array(build.problems.enumerated()), id: \.offset) { _, p in
                    Button {
                        jump = CodeTextView.Jump(line: p.line, column: p.column, length: p.length)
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

    private func assemble(inject: Bool, run: Bool) {
        let out = Build.of(
            machine.assemble(model.text, origin: Self.origin, inject: inject, run: run)
        )
        model.build = out
        asked += 1
        let at = out.started.map { String(format: "%04X", $0) }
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
        } else if let wrote = out.wrote, !run {
            say(at.map { "loaded \(wrote) bytes, stopped at \($0) - step or continue" }
                ?? "loaded \(wrote) bytes - no END directive, so nowhere to stop")
        } else if let wrote = out.wrote {
            say("loaded \(wrote) bytes" + (at.map { ", running at \($0)" } ?? ""))
        } else {
            say("assembled \(out.bytes) bytes - \(out.where_)")
        }
    }

    private func say(_ text: String, wrong: Bool = false) {
        model.note = text
        model.failed = wrong
    }

    /// Where a source with no `ORG` of its own is assembled.
    private static let origin = 0x7D00

    static let template = """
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
