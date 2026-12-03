import SwiftUI

/// What to do with unsaved work that opening another source would replace.
enum UnsavedAnswer { case save, discard, cancel }

/// Whether a tapped source can replace the buffer at once. Not over unsaved work: one tap used to
/// lose it, though the desktop asks first and the media library refuses outright.
func opensNow(unsaved: Bool) -> Bool { !unsaved }

/// What to go on with once the question is answered: what was waiting, or nothing. A save that
/// failed goes on with nothing, so the work is still there to try again.
func afterAnswer<T>(_ answer: UnsavedAnswer, waiting: T, saved: Bool) -> T? {
    switch answer {
    case .discard: waiting
    case .save: saved ? waiting : nil
    case .cancel: nil
    }
}

/// What was asked for over unsaved work: another source opened, or a new one started.
enum PendingSource: Equatable {
    case open(String)
    case new
}

/// What a source can be called, here and in the source strip.
let sourceExtensions: Set<String> = ["asm", "z80", "s", "mac"]

/// What a source given the name `typed` is saved as: a plain file name under `src/`, with `.asm`
/// added unless it already names an assembly source. Nil for a name that is not a plain file name:
/// empty, a path, or hidden.
func savedAsName(_ typed: String) -> String? {
    let t = typed.trimmingCharacters(in: .whitespacesAndNewlines)
    if t.isEmpty || t.hasPrefix(".") || t.contains("/") || t.contains("\\") { return nil }
    let ext = (t as NSString).pathExtension.lowercased()
    return "src/" + (sourceExtensions.contains(ext) ? t : "\(t).asm")
}

/// Whether Save can write where the buffer's name points without asking. A buffer started from the
/// template carries a name nobody chose, and must not replace a file already there under it: it
/// did, on every fresh launch, until there was a Save as.
func savesWithoutAsking(named: Bool, exists: Bool) -> Bool { named || !exists }

/// What the editor keeps while it is closed.
///
/// Held by `ContentView` rather than inside the editor, which is built afresh every time it
/// opens: a source typed, compiled and stopped at a breakpoint would otherwise be gone the moment
/// the editor was closed to watch the program run. The breakpoints are not here — they are lines
/// kept in Rust, beside the machine, and they outlive the editor on their own.
@Observable
final class EditorModel {
    var text = EditorView.template
    var name = EditorView.defaultName
    /// Whether `name` was chosen: by opening a source or saving under a name. Not for the
    /// template, whose name nobody chose, so its Save asks before it replaces a file already there.
    var named = false
    var build: Build?
    var note: String?
    var failed = false
    /// Whether the buffer is empty, so there is nothing to assemble. Stored rather than worked out
    /// from `text` in `body`, which would rebuild the editor on every keystroke.
    var blank = false
    /// Whether it has changed since it was opened or saved. Not at first: the template is a place
    /// to start, not work to keep.
    var unsaved = false
    /// Where a source with no `ORG` of its own goes, in hex as typed. Empty for the assembler's
    /// default, which the field shows greyed. The desktop has had this field all along.
    var origin = ""
    /// Which of the panel's tabs is showing.
    var pane = Pane.registers
    /// Whether the panel is open, rather than folded down to its tabs.
    var panelOpen = true
    /// The memory browser's page, cursor and fields.
    let memory = MemoryState()
}

/// The editor over the whole of the app, with a bar along its top to drag it away by and an X to
/// close it. Code opens it again as it was left, because what it shows is kept outside it.
///
/// Drawn over the machine rather than presented, on an iPad as on an iPhone. An iPad's sheet
/// cannot fill the screen, and a full-screen cover cannot be dragged. Worse, under a cover the
/// app's main view can be taken for gone, and its `onDisappear` frees the machine and stops the
/// sound (`TRS80App`), while its `task` is the frame clock the editor redraws on.
///
/// The drag lives here rather than in `EditorView`, so the editor follows the finger without being
/// rebuilt, text view and all, at every point of the drag. `open` is a binding rather than a
/// closure for the same reason: `ContentView` redraws sixty times a second while the machine runs,
/// and a closure, never equal to the last one, would rebuild this as often.
struct EditorDrawer<Content: View>: View {
    @Binding var open: Bool
    let content: Content

    /// How far the bar is being dragged down, in points. Back to nothing, springing, when the drag
    /// ends, and also when something else takes the touch part way, which ends it with no
    /// `onEnded` to put it back.
    @GestureState(resetTransaction: Transaction(animation: .spring(duration: 0.3)))
    private var pull: CGFloat = 0
    /// Where the bar was let go, when letting go closes the editor, so it slides away from there.
    @State private var letGo: CGFloat = 0

    init(open: Binding<Bool>, @ViewBuilder content: () -> Content) {
        _open = open
        self.content = content()
    }

    var body: some View {
        GeometryReader { geo in
            VStack(spacing: 0) {
                bar(height: geo.size.height)
                content
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            // The colour reaches under the status bar, the home indicator and the keyboard, and
            // what is on it stays clear of all three, so the source still makes room for the
            // keyboard. The shadow is off the top of the screen until the editor is dragged.
            .background {
                Rectangle()
                    .fill(Color(.systemBackground))
                    .shadow(color: .black.opacity(0.25), radius: 8)
                    .ignoresSafeArea()
            }
        }
        .offset(y: max(pull, letGo, 0))
        // A swipe down from the top edge is the system's, for Notification Center, and the bar is
        // at that edge on a phone on its side. While the editor is open, the first swipe there moves
        // the editor; the system's takes a second.
        .defersSystemGestures(on: .top)
        .accessibilityElement(children: .contain)
        // VoiceOver's two-finger scrub closes it, as it closes a sheet.
        .accessibilityAction(.escape) { close() }
    }

    /// The grabber, the title and the X, and the place to drag the editor away by. It stays while
    /// the source is typed in, so the way out is always in the same place.
    private func bar(height: CGFloat) -> some View {
        ZStack {
            Text("Assembler")
                .font(.headline)
                .padding(.top, 4)
                .accessibilityAddTraits(.isHeader)
            Button(action: close) {
                IconShape(icon: .close)
                    .frame(width: 22, height: 22)
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .foregroundStyle(.secondary)
            .accessibilityLabel("Close the editor")
            .frame(maxWidth: .infinity, alignment: .trailing)
            .padding(.trailing, 6)
        }
        .frame(maxWidth: .infinity, minHeight: 44)
        .overlay(alignment: .top) {
            Capsule()
                .fill(Color(.tertiaryLabel))
                .frame(width: 36, height: 5)
                .padding(.top, 5)
                .accessibilityHidden(true)
        }
        .contentShape(Rectangle())
        // Alongside the X's own, so a drag that starts on the X moves the editor too. Measured on
        // the screen rather than on the bar, which moves with the finger.
        .simultaneousGesture(
            DragGesture(coordinateSpace: .global)
                .updating($pull) { drag, pull, _ in pull = drag.translation.height }
                .onEnded { drag in
                    let closes = EditorDrag.closes(
                        pulled: drag.translation.height,
                        speed: drag.velocity.height,
                        height: height
                    )
                    if closes {
                        letGo = drag.translation.height
                        close()
                    }
                }
        )
    }

    /// Close it, the keyboard first, so the keyboard does not hang over the screen while the editor
    /// slides away. `ContentView` slides it.
    private func close() {
        UIApplication.shared.sendAction(
            #selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil
        )
        open = false
    }
}

/// The assembly editor, and the debugger in it.
///
/// Three buttons, not one with switches: what to do with the program is a decision made at the
/// moment of pressing, and a mode you have to check first is a mode you get wrong. **Compile**
/// alone changes nothing in the machine, which is what makes it the button you lean on while
/// fixing errors. **Load** puts it in and stops at the entry, which is where debugging starts.
///
/// Under the source are a panel of six tabs, which folds down to the tabs, and a status bar: where
/// the machine is, and what the editor last did. `EditorSplit` shares the height out.
///
/// Everything it reports comes from Rust — which button was pressed, where a tap on a line lands,
/// whether the marks can be trusted and why the machine stopped are all decisions, and they are
/// made once there rather than here and again in Kotlin.
struct EditorView: View {
    let machine: Machine
    @Bindable var model: EditorModel
    /// The chat, kept outside the editor for the same reason as `model`.
    let chat: ChatModel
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

    @Environment(\.colorScheme) private var scheme
    @State private var jump: CodeTextView.Jump?
    @State private var show: Int?
    @State private var sources: [String] = []
    /// A source tapped, or New, over unsaved work, waiting for Save, Discard or Cancel.
    @State private var waiting: PendingSource?
    /// Whether Save as is asking for a name, and the name being typed.
    @State private var naming = false
    @State private var typedName = ""
    @State private var debug = Debug()
    /// Moved on by anything here that changes what the readout would say, so it is read again.
    @State private var asked = 0
    /// Whether the source has the caret, and whether the keyboard is up. Both at once is typing,
    /// and while typing the source is shown alone.
    @State private var editing = false
    @State private var keyboardUp = false
    /// Whether the chat's prompt has the caret.
    @State private var prompting = false

    private var typing: Bool { editing && keyboardUp }
    /// Whether the open panel is the chat, which is given the room a conversation needs.
    private var chatShows: Bool { model.pane == .chat && model.panelOpen }
    /// Whether the keyboard is up for the chat's prompt, when the chat is shown alone.
    private var chatting: Bool { chatShows && prompting && keyboardUp }

    /// The open panel's place in the column, for scrolling down to the chat.
    private static let panelID = "panel"

    private struct Poll: Hashable {
        let paused: Bool
        let at: Int?
        let cycles: UInt64?
        let asked: Int
    }

    var body: some View {
        VStack(spacing: 0) {
            GeometryReader { geo in
                ScrollViewReader { proxy in
                    ScrollView {
                        EditorSplit(
                            room: geo.size.height,
                            typing: typing,
                            chat: chatShows,
                            chatting: chatting
                        ) {
                            if !typing && !chatting { controls.editorPart(.controls) }
                            // Kept while chatting, at no height, so it is there when the keyboard
                            // goes, as it was left.
                            source.editorPart(.source)
                            if !typing && !chatting { tabs.editorPart(.tabs) }
                            if !typing && model.panelOpen {
                                panel.id(Self.panelID).editorPart(.body)
                            }
                        }
                        .padding(.horizontal)
                    }
                    // Still whenever it fits, which is whenever there is room for everything.
                    .scrollBounceBehavior(.basedOnSize)
                    // On a short screen the chat is below what shows: scroll down to it when it
                    // opens.
                    .onChange(of: chatShows) { _, shows in if shows { reveal(proxy) } }
                    .onAppear { if chatShows { reveal(proxy) } }
                }
            }
            if !typing && !chatting { statusBar }
        }
        .task { if sources.isEmpty { sources = machine.sourceFiles() } }
        // The chat begins the first time its tab shows: nothing is fetched before.
        .task(id: model.pane) { if model.pane == .chat { chat.open() } }
        .sheet(
            isPresented: Binding(get: { chat.form != nil }, set: { if !$0 { chat.close() } })
        ) {
            if let form = chat.form { ChatSettings(chat: chat, form: form) }
        }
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
                    TextField(hex4(Self.origin), text: $model.origin)
                        .font(.readout)
                        .textFieldStyle(.roundedBorder)
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.characters)
                        .frame(width: 64)
                        .accessibilityLabel("Origin")
                        .onChange(of: model.origin) { _, typed in
                            let kept = hexOnly(typed)
                            if kept != typed { model.origin = kept }
                        }
                    // Nothing to assemble in an empty buffer.
                    Group {
                        Button("Compile") { assemble(inject: false, run: false) }
                        Button("Load") { assemble(inject: true, run: false) }
                        Button("Compile & run") { assemble(inject: true, run: true) }
                    }
                    .disabled(model.blank)
                    Button("Save") { save() }
                    .buttonStyle(.bordered)
                    .disabled(!model.unsaved)
                    Button("Save as") {
                        typedName = ""
                        naming = true
                    }
                    .buttonStyle(.bordered)
                    .disabled(model.blank)
                    Button("New") {
                        if opensNow(unsaved: model.unsaved) { startNew() } else { waiting = .new }
                    }
                    .buttonStyle(.bordered)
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
                                if opensNow(unsaved: model.unsaved) { open(file) } else { waiting = .open(file) }
                            }
                            .font(.caption)
                        }
                    }
                }
            }
        }
        .padding(.vertical, 8)
        .confirmationDialog(
            "Unsaved changes",
            isPresented: Binding(get: { waiting != nil }, set: { if !$0 { waiting = nil } }),
            titleVisibility: .visible,
            presenting: waiting
        ) { pending in
            Button("Save") { answer(.save, pending) }
            Button("Discard", role: .destructive) { answer(.discard, pending) }
            Button("Cancel", role: .cancel) { answer(.cancel, pending) }
        } message: { pending in
            let replacing = switch pending {
            case .open(let file): "Opening \(fileName(file))"
            case .new: "Starting a new source"
            }
            Text(
                "\(fileName(model.name)) has changes that are not saved. "
                    + "\(replacing) replaces them."
            )
        }
        .alert("Save as", isPresented: $naming) {
            TextField("game", text: $typedName)
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)
            Button("Save") { if let target = savedAsName(typedName) { write(target) } }
                .disabled(savedAsName(typedName) == nil)
            Button("Cancel", role: .cancel) {}
        } message: {
            let target = savedAsName(typedName)
            if let target, FileManager.default.fileExists(
                atPath: machine.root.appendingPathComponent(target).path
            ) {
                Text("\(fileName(target)) is there already, and saving replaces it.")
            } else {
                Text("A name for the source, kept in src/.")
            }
        }
    }

    /// Write the buffer to `name`, which it is called from then on. True when it was written.
    @discardableResult
    private func write(_ name: String) -> Bool {
        guard machine.writeSource(name, model.text) else {
            say(machine.message?.text ?? "could not save", wrong: true)
            return false
        }
        model.name = name
        model.named = true
        model.unsaved = false
        sources = machine.sourceFiles()
        say("saved \(fileName(name))")
        return true
    }

    /// Write the buffer back to its file. True when it was written. A buffer whose name nobody
    /// chose asks for one instead of replacing a file already there.
    @discardableResult
    private func save() -> Bool {
        let exists = FileManager.default.fileExists(
            atPath: machine.root.appendingPathComponent(model.name).path
        )
        guard savesWithoutAsking(named: model.named, exists: exists) else {
            typedName = ""
            naming = true
            return false
        }
        return write(model.name)
    }

    /// Start again from the template, under the name nobody chose.
    private func startNew() {
        model.text = Self.template
        model.blank = Self.template.allSatisfy(\.isWhitespace)
        model.unsaved = false
        model.name = Self.defaultName
        model.named = false
        // A different document: its line 40 is not the last one's.
        machine.edited(newDocument: true)
        asked += 1
        model.build = nil
        say("a new source")
    }

    /// Put `file` in the buffer in place of what is there.
    private func open(_ file: String) {
        guard let source = machine.readSource(file) else {
            // Said here: the machine's message, which has the reason, is behind this editor.
            say(machine.message?.text ?? "could not open \(fileName(file))", wrong: true)
            return
        }
        model.text = source
        // Set here: only typing reports an edit.
        model.blank = source.allSatisfy(\.isWhitespace)
        model.unsaved = false
        // A different document: its line 40 is not the last one's.
        machine.edited(newDocument: true)
        asked += 1
        model.name = file
        model.named = true
        model.build = nil
        say("opened \(fileName(file))")
    }

    /// Act on the answer to what was asked for over unsaved work.
    private func answer(_ answer: UnsavedAnswer, _ pending: PendingSource) {
        let saved = answer == .save && save()
        waiting = nil
        switch afterAnswer(answer, waiting: pending, saved: saved) {
        case .open(let file): open(file)
        case .new: startNew()
        case nil: break
        }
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
                    // What the model changed before this is the person's now: an undo of it would
                    // throw away what they typed.
                    chat.edited()
                    // Assigned only on a change: an observed property notifies on every
                    // assignment, equal or not.
                    if !model.unsaved { model.unsaved = true }
                    let blank = model.text.allSatisfy(\.isWhitespace)
                    if model.blank != blank { model.blank = blank }
                },
                onEditing: { editing = $0 },
                onInspect: { text, at in machine.inspect(text, at: at) }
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
    /// Buttons rather than a segmented picker: six segments cut "Registers" short on a phone, and
    /// a segment already chosen gives nothing to tap to open a folded panel on it. The tabs scroll
    /// sideways where the six do not fit, and the chevron stays put at the end, with the chat's
    /// gear beside it while the chat shows.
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
                if chatShows {
                    Button {
                        chat.toggleSettings()
                    } label: {
                        IconShape(icon: .gear)
                            .frame(width: 22, height: 22)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .foregroundStyle(.secondary)
                    .accessibilityLabel("Chat settings")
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

    /// The open panel, scrolling inside the height it is given. The chat scrolls its own
    /// transcript, and holds its prompt at the foot of the panel.
    @ViewBuilder
    private var panel: some View {
        if model.pane == .chat {
            ChatPane(chat: chat, prompting: $prompting)
        } else {
            pane
        }
    }

    private var pane: some View {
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
                case .chat:
                    EmptyView()
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.vertical, 6)
        }
    }

    /// Scroll the column down to the open panel, once it has been laid out.
    private func reveal(_ proxy: ScrollViewProxy) {
        DispatchQueue.main.async { proxy.scrollTo(Self.panelID, anchor: .bottom) }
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

    /// The registers, the flags and the top of the stack, in the core's groups, with what the last
    /// stop changed lit for a moment.
    private var registers: some View {
        RegisterPills(groups: debug.groups, flash: debug.flash)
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
            machine.assemble(
                model.text, origin: Int(model.origin, radix: 16) ?? Self.origin,
                inject: inject, run: run
            )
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

    /// Where a source with no `ORG` of its own is assembled, from the assembler.
    private static var origin: Int { Machine.editorStart.origin }

    /// What the template is called until it is saved under a name of its own.
    static let defaultName = "src/program.asm"

    /// What a new buffer holds: the agent's template, from Rust, as the desktop's would be.
    static var template: String { Machine.editorStart.template }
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
