import SwiftUI

/// Where a Save has got.
enum Saving { case idle, checking, keeping }

/// The chat's settings, while they are open.
@Observable
final class ChatForm {
    var provider: String
    /// The key as typed. Never shown, and kept nowhere until its check has passed.
    var key = ""
    var address: String
    var model: String
    var saving = Saving.idle
    /// What the settings last had to say, and whether it is a failure.
    var said: (text: String, failed: Bool)?

    init(provider: String, model: String, address: String) {
        self.provider = provider
        self.model = model
        self.address = address
    }
}

/// What the Chat tab keeps while the editor is closed, and the jobs it carries.
///
/// Held by `ContentView`, as the store's model is: an answer still coming when the editor closes
/// must still be carried, or the conversation would wait on it for ever. What to send, what came
/// back and what happens next are Rust's (see `emu/chat.rs`). This carries each request over
/// `ChatCarrier`, adding the key the request names, answers the model's calls on the source, and
/// keeps the settings: the provider, model and Ollama's address in the app's defaults, the key in
/// `ChatKeys`.
///
/// Every call into the machine is made on the main actor; the HTTP and the Keychain never are.
@MainActor
@Observable
final class ChatModel {
    @ObservationIgnored private let machine: Machine
    @ObservationIgnored private let editor: EditorModel
    let providers: [ChatProvider] = Machine.chatProviders()

    /// What the tab draws, read again whenever the chat's version moves.
    private(set) var state = ChatState()
    var prompt = ""
    private(set) var form: ChatForm?
    /// Whether each provider has a key kept, once looked up.
    private(set) var kept: [String: Bool] = [:]

    /// Providers whose kept key can no longer be read, and why, for the settings to say.
    private(set) var unreadable: [String: String] = [:]

    @ObservationIgnored private var begun = false
    @ObservationIgnored private var pumping = false
    /// Requests being carried.
    @ObservationIgnored private var out = 0

    init(machine: Machine, editor: EditorModel) {
        self.machine = machine
        self.editor = editor
    }

    private var defaults: UserDefaults { .standard }
    private var provider: String { defaults.string(forKey: Self.providerKey) ?? providers.first?.id ?? "" }
    private var model: String { defaults.string(forKey: Self.modelKey) ?? "" }
    private var address: String { defaults.string(forKey: Self.addressKey) ?? ollama }

    func providerOf(_ id: String) -> ChatProvider? { providers.first { $0.id == id } }
    /// Where Ollama is looked for until another address is saved: the chat crate's default.
    private var ollama: String { providers.lazy.compactMap(\.address).first ?? "" }

    /// Begins the chat, the first time the tab is shown, with the skills kept from an earlier run.
    /// With no key kept, or nothing to choose a model from, the settings open by themselves.
    func open() {
        guard !begun else { return }
        begun = true
        if let file = Self.skillsFile() { machine.chatKeep(file) }
        machine.chatSetup(provider: provider, model: model, address: address)
        pump()
        let p = provider
        if providerOf(p)?.keyed == true {
            lookUp(p) { [weak self] has in
                guard let self else { return }
                if !has && self.form == nil {
                    self.openSettings()
                } else if has && self.model.isEmpty {
                    self.list(p)
                }
            }
        } else if model.isEmpty {
            openSettings()
        }
    }

    // MARK: - The conversation

    /// Asks the model what the prompt says.
    func ask() -> Bool {
        guard machine.chatAsk(prompt) else { return false }
        prompt = ""
        pump()
        return true
    }

    func stop() {
        machine.chatStop()
        pump()
    }

    func clear() {
        machine.chatClear()
        pump()
    }

    /// Asks GitHub whether there are newer skills. Nothing is downloaded.
    func checkSkills() {
        machine.chatSkillsCheck()
        pump()
    }

    /// Downloads the skills the settings offer.
    func downloadSkills() {
        machine.chatSkillsDownload()
        pump()
    }

    /// Where the downloaded skills are kept: Application Support, in a folder left out of
    /// backups, since they can be downloaded again. Not Documents, which the Files app shows and
    /// the model's file tool works in: what is kept here becomes part of the model's instructions.
    static func skillsFile() -> URL? {
        // Said when it fails, not swallowed: the skills then last the session without a word.
        let support: URL
        do {
            support = try FileManager.default.url(
                for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil,
                create: true
            )
        } catch {
            Diag.warn("the skills have no folder to be kept in: \(error)")
            return nil
        }
        var folder = support.appendingPathComponent("skills", isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        } catch {
            Diag.warn("the skills folder could not be made: \(error)")
        }
        var away = URLResourceValues()
        away.isExcludedFromBackup = true
        try? folder.setResourceValues(away)
        return folder.appendingPathComponent("skills.json")
    }

    /// Puts the source back as it was before the model's edits.
    func undo() {
        if let text = machine.chatUndo() { write(text) }
        refresh()
    }

    /// The person typed in the source: what the model changed before it is theirs now.
    func edited() {
        machine.chatEdited()
        refresh()
    }

    /// Puts `text` in the editor, as an edit of the model's: the breakpoints' lines go stale as
    /// after typing, but it is not the person's typing, so the chat is not told it was.
    private func write(_ text: String) {
        editor.text = text
        editor.blank = text.allSatisfy(\.isWhitespace)
        editor.unsaved = true
        machine.edited(newDocument: false)
    }

    /// Takes every job the chat has, and keeps asking while an answer is coming: the model's calls
    /// on the machine come back through the same question. Stops once nothing is out.
    func pump() {
        refresh()
        guard !pumping else { return }
        pumping = true
        Task { [weak self] in
            while let self {
                // Read before taking: what a reading moves on, such as a Save whose check is in,
                // can ask for more, and that has to be taken before nothing is left.
                self.refresh()
                var took = false
                while let job = self.machine.chatNext() {
                    took = true
                    self.take(job)
                }
                if !took && !self.state.busy && self.out == 0 {
                    self.pumping = false
                    return
                }
                try? await Task.sleep(for: .milliseconds(Self.pollMilliseconds))
            }
        }
    }

    private func take(_ job: ChatJob) {
        switch job {
        case .editor(let ticket):
            if let text = machine.chatEditor(ticket, editor.text) { write(text) }
        case .unreadable(let ticket, let kind):
            // The ticket and the kind only: never a header, a body or a URL.
            Diag.warn("chat request \(ticket) (\(kind)) could not be read")
            machine.chatDone(ticket, .failure(UnreadableJob(ticket: ticket)))
        case .fetch(let fetch):
            out += 1
            let key = keyFor(fetch)
            Task { [weak self] in
                let answer: Result<(status: Int, body: Data), Error>
                do {
                    answer = .success(try await ChatCarrier.carry(fetch, key: try await key()))
                } catch {
                    answer = .failure(error)
                }
                guard let self else { return }
                self.out -= 1
                self.machine.chatDone(fetch.ticket, answer)
            }
        }
    }

    /// The key a request carries: the one kept, read off the main actor, or the one typed, taken
    /// now, while the form it was typed in is still open.
    private func keyFor(_ fetch: ChatFetch) -> () async throws -> String? {
        guard let p = fetch.provider else { return { nil } }
        let name = providerOf(p)?.name ?? p
        switch fetch.key {
        case "kept":
            return {
                let kept = await Task.detached { Result { try ChatKeys.get(p) } }.value
                switch kept {
                case .success(let key?): return key
                case .success(nil): throw KeyMissing(.noKey, "no key is kept for \(name)")
                case .failure(let error):
                    throw KeyMissing(.keyUnreadable, error.localizedDescription)
                }
            }
        case "typed":
            let typed = form.flatMap { $0.provider == p ? $0.key : nil }
                .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            return {
                guard let typed else {
                    throw KeyMissing(.typedKeyGone, "the key typed for \(name) has gone")
                }
                return typed
            }
        default:
            return { nil }
        }
    }

    /// Reads what the tab draws again, when it has changed: the version says so for the price of
    /// one call, where the state is the whole transcript as JSON. Typing asks on every keystroke.
    private func refresh() {
        if machine.chatVersion() != state.version { state = machine.chatState() }
        follow()
        fillModels()
    }

    // MARK: - The settings

    /// The gear: opens the settings, or closes them.
    func toggleSettings() {
        if form != nil { form = nil } else { openSettings() }
    }

    func close() { form = nil }

    private func openSettings() {
        form = ChatForm(provider: provider, model: model, address: address)
        showing(provider)
    }

    /// The settings now show `p`: find out whether it has a key, and list its models if it can.
    func showing(_ p: String) {
        guard let form else { return }
        if form.provider != p {
            form.provider = p
            form.key = ""
            form.model = p == provider ? model : ""
            form.said = nil
            form.saving = .idle
        }
        guard let it = providerOf(p) else { return }
        if it.openList { list(p) }
        if it.keyed {
            lookUp(p) { [weak self] has in
                if has && !it.openList && self?.form?.provider == p { self?.list(p) }
            }
        }
    }

    private func list(_ p: String) {
        let at = form.flatMap { $0.provider == p ? $0.address : nil } ?? address
        machine.chatModels(provider: p, address: at.trimmingCharacters(in: .whitespaces))
        pump()
    }

    /// Asks for the models again, at the address as typed now, after a list that failed.
    func listAgain() {
        if let form { list(form.provider) }
    }

    private func lookUp(_ p: String, then: @escaping (Bool) -> Void) {
        Task { [weak self] in
            let state = await Task.detached { ChatKeys.state(p) }.value
            let has: Bool
            if case .kept = state { has = true } else { has = false }
            self?.kept[p] = has
            if case .unreadable(let why) = state {
                self?.unreadable[p] = why
            } else {
                self?.unreadable[p] = nil
            }
            then(has)
        }
    }

    /// Save: checks the key typed, keeps it once the check passes, and only then uses what the
    /// settings say. A key whose check fails is kept nowhere.
    func save() {
        guard let form, let p = providerOf(form.provider) else { return }
        let key = form.key.trimmingCharacters(in: .whitespacesAndNewlines)
        if p.keyed && key.isEmpty {
            if kept[p.id] == true { return apply() }
            form.said = ("Paste a key first.", true)
            return
        }
        if p.keyed && !ChatKeys.wellFormed(key) {
            form.said = (ChatKeys.sentence(ChatKeys.malformed), true)
            return
        }
        if form.address.trimmingCharacters(in: .whitespaces).isEmpty { form.address = ollama }
        form.said = nil
        form.saving = .checking
        machine.chatCheck(provider: p.id, address: form.address.trimmingCharacters(in: .whitespaces))
        pump()
    }

    /// Moves a Save on once its check has an answer.
    private func follow() {
        guard let form, form.saving == .checking, state.check.provider == form.provider else { return }
        switch state.check.state {
        case "failed":
            form.said = (state.check.why, true)
            form.saving = .idle
        case "passed":
            if providerOf(form.provider)?.keyed == true { keep(form) } else { apply() }
        default:
            break
        }
    }

    private func keep(_ form: ChatForm) {
        form.saving = .keeping
        let (p, key) = (form.provider, form.key.trimmingCharacters(in: .whitespacesAndNewlines))
        Task { [weak self] in
            let kept = await Task.detached { Result { try ChatKeys.set(p, key) } }.value
            guard let self, self.form === form else { return }
            switch kept {
            case .success:
                self.kept[p] = true
                self.unreadable[p] = nil
                self.apply()
            case .failure(let error):
                form.said = (ChatKeys.sentence(error.localizedDescription), true)
                form.saving = .idle
            }
        }
    }

    /// Uses what the settings say, and closes them. A provider with no model gets one listed.
    private func apply() {
        guard let form else { return }
        let address = form.address.trimmingCharacters(in: .whitespaces)
        let chosen = address.isEmpty ? ollama : address
        let model = form.model.trimmingCharacters(in: .whitespaces)
        defaults.set(form.provider, forKey: Self.providerKey)
        defaults.set(model, forKey: Self.modelKey)
        defaults.set(chosen, forKey: Self.addressKey)
        machine.chatSetup(provider: form.provider, model: model, address: chosen)
        self.form = nil
        if model.isEmpty { list(form.provider) }
        refresh()
    }

    func forget() {
        guard let form else { return }
        let p = form.provider
        Task { [weak self] in
            let done = await Task.detached { Result { try ChatKeys.forget(p) } }.value
            guard let self else { return }
            if case .success = done {
                self.kept[p] = false
                self.unreadable[p] = nil
            }
            guard self.form?.provider == p else { return }
            switch done {
            case .success: form.said = ("The key is forgotten.", false)
            case .failure(let error): form.said = (ChatKeys.sentence(error.localizedDescription), true)
            }
        }
    }

    /// A model for whatever has none, once the provider's list is in: the one this project was
    /// made with where it is there, and otherwise the newest. Rust names it.
    private func fillModels() {
        let list = state.models
        guard list.state == "listed", let best = list.best else { return }
        if let form, form.provider == list.provider, form.model.isEmpty { form.model = best }
        if list.provider == provider && model.isEmpty {
            defaults.set(best, forKey: Self.modelKey)
            machine.chatSetup(provider: provider, model: best, address: address)
        }
    }

    /// What the prompt says before anything is typed: who will be asked, or what is missing.
    var hint: String {
        let p = providerOf(state.provider)
        if let p, p.keyed, unreadable[p.id] != nil {
            return "The key kept for \(p.name) can no longer be read: save it again with the gear"
        }
        if let p, p.keyed, kept[p.id] == false { return "Add a key for \(p.name) with the gear" }
        if state.model.isEmpty { return "Choose a model with the gear" }
        return "Ask \(p?.name ?? state.provider), \(state.model)"
    }

    private static let providerKey = "chat.provider"
    private static let modelKey = "chat.model"
    private static let addressKey = "chat.address"
    private static let pollMilliseconds = 100
}

/// The Chat tab: the conversation, newest at the foot, over the prompt.
///
/// `prompting` says when the prompt has the keyboard, so the editor can give the chat the room.
/// A question sent puts the keyboard away.
/// What Clear asks before it empties the conversation. It acted on one tap, and took the only way
/// back to the source before the model's edits with it; it says so while there is one.
func clearQuestion(undoable: Bool) -> String {
    undoable ? "Clear the conversation? Undo AI edit goes with it." : "Clear the conversation?"
}

/// What Forget key asks before it takes the key out of the Keychain, as it did on one tap.
func forgetQuestion(_ provider: String) -> String {
    "Forget the \(provider) key? It has to be typed in again to use the chat."
}

struct ChatPane: View {
    @Bindable var chat: ChatModel
    @Binding var prompting: Bool
    @FocusState private var focused: Bool
    @State private var askingClear = false

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 6) {
                        if chat.state.rows.isEmpty && !chat.state.busy {
                            Text(
                                "Ask about the machine or the source. The model can read the screen and "
                                    + "memory, run and step the program, and edit what is in the editor."
                            )
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                            .padding(.vertical, 8)
                        }
                        ForEach(Array(chat.state.rows.enumerated()), id: \.offset) { index, row in
                            ChatRowView(row: row).id(index)
                        }
                        if chat.state.busy {
                            HStack(spacing: 8) {
                                ProgressView()
                                Text("working").font(.footnote).foregroundStyle(.secondary)
                            }
                            .id(Self.working)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                // The newest at the foot, as it comes and whenever the room changes: the keyboard
                // coming up for the prompt must not hide what was just said.
                .onChange(of: chat.state.rows.count) { _, _ in newest(proxy) }
                .onChange(of: chat.state.busy) { _, _ in newest(proxy) }
                .onGeometryChange(for: CGFloat.self, of: \.size.height) { _ in newest(proxy) }
            }
            // Up to four lines, as the desktop's and Android's prompts grow. Return still sends:
            // a field that grows takes Return as a new line, so it is taken back out here.
            TextField(chat.hint, text: $chat.prompt, axis: .vertical)
                .lineLimit(1...4)
                .textFieldStyle(.roundedBorder)
                .submitLabel(.send)
                .focused($focused)
                .onSubmit { if !chat.state.busy { send() } }
                .onChange(of: chat.prompt) { _, typed in
                    if let asked = returnPressed(typed) {
                        chat.prompt = asked
                        if !chat.state.busy { send() }
                    }
                }
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    if chat.state.busy {
                        Button("Stop") { chat.stop() }
                    } else {
                        Button("Send", action: send).disabled(chat.prompt.isBlank)
                    }
                    if chat.state.undo {
                        Button("Undo AI edit") { chat.undo() }
                    }
                    Button("Clear") { askingClear = true }
                        .disabled(chat.state.rows.isEmpty || chat.state.busy)
                }
                .buttonStyle(.bordered)
            }
            .confirmationDialog(
                clearQuestion(undoable: chat.state.undo),
                isPresented: $askingClear,
                titleVisibility: .visible
            ) {
                Button("Clear", role: .destructive) { chat.clear() }
                Button("Cancel", role: .cancel) {}
            }
        }
        .padding(.vertical, 6)
        .onChange(of: focused) { _, now in prompting = now }
    }

    private static let working = "working"

    private func send() {
        if chat.ask() { focused = false }
    }

    private func newest(_ proxy: ScrollViewProxy) {
        if chat.state.busy {
            proxy.scrollTo(Self.working, anchor: .bottom)
        } else if !chat.state.rows.isEmpty {
            proxy.scrollTo(chat.state.rows.count - 1, anchor: .bottom)
        }
    }
}

/// One part of the transcript, drawn as what it is.
private struct ChatRowView: View {
    let row: ChatState.Row

    var body: some View {
        switch row.kind {
        case "you":
            Text(row.text)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(8)
                .background(Color(.secondarySystemBackground), in: RoundedRectangle(cornerRadius: 6))
        case "code":
            // Not wrapped: assembly is written in columns that wrapping would break.
            ScrollView(.horizontal, showsIndicators: false) {
                Text(row.text)
                    .font(.system(.footnote, design: .monospaced))
                    .textSelection(.enabled)
                    .fixedSize(horizontal: true, vertical: false)
                    .padding(8)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Color(.secondarySystemBackground), in: RoundedRectangle(cornerRadius: 6))
        case "tool":
            // The `>` marks a machine call for the eye; VoiceOver hears what was done.
            Text("> \(row.text)").font(.caption).foregroundStyle(.secondary)
                .accessibilityLabel(row.text)
        case "note":
            Text(row.text).font(.caption).italic().foregroundStyle(.secondary)
        case "error":
            // In words as well as red, and selectable: it is what a bug report needs.
            Text(errorLine(row.text)).foregroundStyle(.red).textSelection(.enabled)
        default:
            Text(row.text).textSelection(.enabled)
        }
    }
}

/// The chat's settings: the provider, its key or Ollama's address, the model, what is sent where,
/// and the skills.
/// An error row, saying it is one in words: it was red only.
func errorLine(_ text: String) -> String { "Error: \(text)" }

/// The prompt without the Return just typed at its end, or nil when none was: a prompt that
/// grows takes Return as a new line rather than a submit.
func returnPressed(_ prompt: String) -> String? {
    prompt.hasSuffix("\n") ? String(prompt.dropLast()) : nil
}

struct ChatSettings: View {
    let chat: ChatModel
    @Bindable var form: ChatForm
    @State private var askingForget = false
    @State private var revealKey = false

    var body: some View {
        let provider = chat.providerOf(form.provider)
        let idle = form.saving == .idle
        NavigationStack {
            Form {
                Section {
                    Picker(
                        "Provider",
                        selection: Binding(get: { form.provider }, set: { chat.showing($0) })
                    ) {
                        ForEach(chat.providers) { Text($0.name).tag($0.id) }
                    }
                    if let provider, provider.keyed {
                        // Shown on asking, to check a paste: it was always masked.
                        HStack {
                            if revealKey {
                                TextField(provider.hint, text: $form.key)
                                    .textInputAutocapitalization(.never)
                                    .autocorrectionDisabled()
                                    .accessibilityLabel("Key")
                            } else {
                                SecureField(provider.hint, text: $form.key)
                                    .textInputAutocapitalization(.never)
                                    .autocorrectionDisabled()
                                    .accessibilityLabel("Key")
                            }
                            Button(revealKey ? "Hide" : "Show") { revealKey.toggle() }
                                .buttonStyle(.borderless)
                        }
                    } else {
                        TextField("http://192.168.1.20:11434", text: $form.address)
                            .keyboardType(.URL)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .accessibilityLabel("Address")
                    }
                    ModelPicker(chat: chat, form: form)
                } footer: {
                    if let provider, provider.keyed {
                        if chat.unreadable[provider.id] != nil {
                            Text("The key kept on this device can no longer be read. Save it again.")
                        } else {
                            switch chat.kept[provider.id] {
                            case true?: Text("A key is kept on this device, in its Keychain.")
                            case false?: Text("None kept yet. Save checks it, then keeps it on this device.")
                            case nil: EmptyView()
                            }
                        }
                    }
                }
                Section {
                    if let provider { Text(provider.sends).font(.footnote) }
                    switch form.saving {
                    case .checking: Busy(what: "checking the key")
                    case .keeping: Busy(what: "keeping the key")
                    case .idle: EmptyView()
                    }
                    if let said = form.said {
                        Text(said.text)
                            .font(.footnote)
                            .foregroundStyle(said.failed ? Color.red : Color.primary)
                    }
                    if let provider, provider.keyed, chat.kept[provider.id] == true {
                        Button("Forget key", role: .destructive) { askingForget = true }
                            .disabled(!idle)
                            .confirmationDialog(
                                forgetQuestion(provider.name),
                                isPresented: $askingForget,
                                titleVisibility: .visible
                            ) {
                                Button("Forget", role: .destructive) { chat.forget() }
                                Button("Cancel", role: .cancel) {}
                            }
                    }
                }
                Section {
                    Button("Check for updates") { chat.checkSkills() }
                        .disabled(!chat.state.skills.check)
                    if let label = chat.state.skills.download {
                        Button(label) { chat.downloadSkills() }
                    }
                } header: {
                    Text("RetroStack skills")
                } footer: {
                    Text(chat.state.skills.note)
                }
            }
            .navigationTitle("Chat settings")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close") { chat.close() }
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") { chat.save() }.disabled(!idle)
                }
            }
        }
    }
}

/// The model: picked from the provider's list once it is in, typed otherwise.
private struct ModelPicker: View {
    let chat: ChatModel
    @Bindable var form: ChatForm

    var body: some View {
        let list = chat.state.models.provider == form.provider ? chat.state.models : nil
        if let list, list.state == "listed", !list.models.isEmpty {
            Picker("Model", selection: $form.model) {
                if form.model.isEmpty { Text("choose one").tag("") }
                ForEach(list.models, id: \.id) { Text($0.name).tag($0.id) }
            }
            if !list.why.isEmpty { Text(list.why).font(.footnote) }
        } else {
            TextField("a model's id", text: $form.model)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .accessibilityLabel("Model")
            switch list?.state {
            case "listing"?:
                Busy(what: "listing the models")
            case "listed"?:
                Text("None of its models can call tools.").font(.footnote)
                if let why = list?.why, !why.isEmpty { Text(why).font(.footnote) }
            case "failed"?:
                Text(list?.why ?? "").font(.footnote).foregroundStyle(.red)
                Button("Try again") { chat.listAgain() }
            default:
                EmptyView()
            }
        }
    }
}

private struct Busy: View {
    let what: String

    var body: some View {
        HStack(spacing: 8) {
            ProgressView()
            Text(what).font(.footnote)
        }
    }
}

private extension String {
    var isBlank: Bool { allSatisfy(\.isWhitespace) }
}
