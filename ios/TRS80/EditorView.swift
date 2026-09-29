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
    /// Which of the panel's tabs is showing.
    var pane = Pane.registers
    /// Whether the panel is open, rather than folded down to its tabs.
    var panelOpen = true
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
/// Under the source are a panel of five tabs, which folds down to the tabs, and a status bar: where
/// the machine is, and what the editor last did. `EditorSplit` shares the height out.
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
    /// Whether the source has the caret, and whether the keyboard is up. Both at once is typing,
    /// and while typing the source is shown alone.
    @State private var editing = false
    @State private var keyboardUp = false

    private var typing: Bool { editing && keyboardUp }

    private struct Poll: Hashable {
        let paused: Bool
        let at: Int?
        let cycles: UInt64?
        let asked: Int
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                GeometryReader { geo in
                    ScrollView {
                        EditorSplit(room: geo.size.height, typing: typing) {
                            if !typing { controls.editorPart(.controls) }
                            source.editorPart(.source)
                            if !typing {
                                tabs.editorPart(.tabs)
                                if model.panelOpen { panel.editorPart(.body) }
                            }
                        }
                        .padding(.horizontal)
                    }
                    // Still whenever it fits, which is whenever there is room for everything.
                    .scrollBounceBehavior(.basedOnSize)
                }
                if !typing { statusBar }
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
        .onReceive(
            NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)
        ) { note in
            let frame = note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect
            // Taller than the bar of shortcuts a hardware keyboard leaves on the screen: the
            // keyboard itself, which is what takes the room.
            keyboardUp = (frame?.height ?? 0) > 150
        }
        .onReceive(
            NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)
        ) { _ in
            keyboardUp = false
        }
    }

    /// The build buttons and Save, the debugger's, and the sources already in the app's storage.
    private var controls: some View {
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
                            say("saved \(fileName(model.name))")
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

            // The sources already in the app's storage, so a file can be opened without a picker.
            if !sources.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(sources, id: \.self) { file in
                            Button(fileName(file)) {
                                if let source = machine.readSource(file) {
                                    model.text = source
                                    // Set here: only typing reports an edit.
                                    model.blank = source.allSatisfy(\.isWhitespace)
                                    model.unsaved = false
                                    // A different document: its line 40 is not the last one's.
                                    machine.edited(newDocument: true)
                                    asked += 1
                                    model.name = file
                                    model.build = nil
                                    say("opened \(fileName(file))")
                                }
                            }
                            .font(.caption)
                        }
                    }
                }
            }
        }
        .padding(.vertical, 8)
    }

    /// The source, and under it what its breakpoints are worth when that is less than they look.
    private var source: some View {
        VStack(alignment: .leading, spacing: 4) {
            // The palette is asked for by theme rather than held in state: a colour chosen against
            // white is invisible against black, and the editor can be open when the system flips.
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
                    // The map is stale now — its line numbers may no longer describe the buffer —
                    // and only this side can see that happen.
                    machine.edited(newDocument: false)
                    if debug.live { asked += 1 }
                    // Assigned only on a change: an observed property notifies on every
                    // assignment, equal or not.
                    if !model.unsaved { model.unsaved = true }
                    let blank = model.text.allSatisfy(\.isWhitespace)
                    if model.blank != blank { model.blank = blank }
                },
                onEditing: { editing = $0 }
            )
            .background(Color(.secondarySystemBackground))
            .clipShape(RoundedRectangle(cornerRadius: 6))

            // Said in words, because a hollow dot does not explain itself.
            if !debug.breaks.isEmpty && !debug.note.isEmpty {
                Text("breakpoints: \(debug.note)")
                    .font(.caption)
                    .foregroundStyle(.red)
            }
        }
        .padding(.bottom, 8)
    }

    /// The tabs over the panel, and the chevron that folds the panel down to them.
    ///
    /// Buttons rather than a segmented picker: five segments cut "Registers" short on a phone, and
    /// a segment already chosen gives nothing to tap to open a folded panel on it. The tabs scroll
    /// sideways where the five do not fit, and the chevron stays put at the end.
    private var tabs: some View {
        VStack(spacing: 0) {
            Divider()
            HStack(spacing: 0) {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 4) {
                        ForEach(Pane.allCases) { pane in
                            Button {
                                model.pane = pane
                                model.panelOpen = true
                            } label: {
                                Text(pane.rawValue)
                                    .foregroundStyle(
                                        pane == model.pane ? Color.accentColor : Color.secondary
                                    )
                                    .padding(.horizontal, 8)
                                    .frame(minHeight: 44)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
                Button {
                    model.panelOpen.toggle()
                } label: {
                    IconShape(icon: model.panelOpen ? .chevronDown : .chevronUp)
                        .frame(width: 22, height: 22)
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .foregroundStyle(.secondary)
                .accessibilityLabel(model.panelOpen ? "Hide the panel" : "Show the panel")
            }
        }
    }

    /// The open panel, scrolling inside the height it is given.
    private var panel: some View {
        ScrollView {
            Group {
                switch model.pane {
                case .registers:
                    registers
                case .errors:
                    errors
                case .report:
                    report
                case .memory:
                    MemoryPane(machine: machine, memory: model.memory, debug: debug)
                case .watch:
                    WatchPane(machine: machine, memory: model.memory, debug: debug) {
                        asked += 1
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.vertical, 6)
        }
    }

    /// The editor's status bar: where the machine is on the left, in red when it stopped itself,
    /// and what the editor last did on the right, in red when that failed.
    ///
    /// Two lines a side, always, so the bar keeps its height as the machine starts and stops.
    private var statusBar: some View {
        VStack(spacing: 0) {
            Divider()
            StatusSides {
                // Why it stopped or where it is, and — when no line is marked — why not, from Rust
                // like every other front end's.
                Text(debug.place)
                    .foregroundStyle(debug.stopped != nil ? Color.red : Color.secondary)
                    .lineLimit(2, reservesSpace: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                if let note = model.note {
                    Text(note)
                        .foregroundStyle(model.failed ? Color.red : Color.secondary)
                        .lineLimit(2, reservesSpace: true)
                        .multilineTextAlignment(.trailing)
                        .frame(maxWidth: .infinity, alignment: .trailing)
                }
            }
            .font(.caption)
            .padding(.vertical, 6)
        }
        .padding(.horizontal)
    }

    /// Continue, pause, step, step over, and Show PC.
    ///
    /// The same five the desktop's editor has, drawn the way this app draws its toolbar. Continue
    /// goes through Resume, which steps off a breakpoint the machine is sitting on — so it makes
    /// progress even when the stop was on the very instruction it is at.
    ///
    /// Each is greyed while it could do nothing useful. Step and Over wait for a stopped machine:
    /// stepping a running one stops it wherever it happens to be, which is Pause's job. Show PC
    /// waits for a line, and the status bar says why there is none.
    private var strip: some View {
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
    }

    /// The registers, the flags and the top of the stack, as the core renders them for every
    /// front end. They wrap at the spaces between fields, which on a phone is what lays them out in
    /// rows.
    private var registers: some View {
        Text(debug.registers)
            .font(.system(size: 10, design: .monospaced))
            .foregroundStyle(.secondary)
    }

    /// What is wrong with the last build: one tappable row per problem, because "go to the
    /// mistake" is the only thing anybody wants to do with one.
    @ViewBuilder
    private var errors: some View {
        if let build = model.build {
            if build.problems.isEmpty {
                Text("No problems.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            } else {
                VStack(alignment: .leading, spacing: 4) {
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
        } else {
            Text("Compile to see any problems here.")
                .font(.caption)
                .foregroundStyle(.secondary)
        }
    }

    /// Where the bytes would go, on what machine, and whether that is anywhere useful.
    @ViewBuilder
    private var report: some View {
        if let build = model.build {
            VStack(alignment: .leading, spacing: 4) {
                // The machine it was measured against, the origin, the entry and the size, in the
                // one line every editor shows.
                Text(build.summary)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                ForEach(Array(build.segments.enumerated()), id: \.offset) { _, seg in
                    Text(seg.note)
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(seg.lands ? Color.secondary : Color.red)
                }
            }
        } else {
            Text("Compile to see where this would land in the machine.")
                .font(.caption)
                .foregroundStyle(.secondary)
        }
    }

    private func assemble(inject: Bool, run: Bool) {
        let out = Build.of(
            machine.assemble(model.text, origin: Self.origin, inject: inject, run: run)
        )
        model.build = out
        asked += 1
        // Worded in Rust, as every editor words it.
        say(out.said, wrong: out.failed)
        if !out.ok {
            // Open on the errors, and straight to the first, which is where you were going anyway.
            model.pane = .errors
            model.panelOpen = true
            if let first = out.problems.first {
                jump = CodeTextView.Jump(
                    line: first.line, column: first.column, length: first.length
                )
            }
        }
    }

    private func say(_ text: String, wrong: Bool = false) {
        model.note = text
        model.failed = wrong
    }

    /// A file's name without its folder, as a message or a button gives it.
    private func fileName(_ path: String) -> String {
        path.split(separator: "/").last.map(String.init) ?? path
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
        let top = (try? JSONSerialization.jsonObject(with: Data(json.utf8))) as? [String: Any] ?? [:]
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
