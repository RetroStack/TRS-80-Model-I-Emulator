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
