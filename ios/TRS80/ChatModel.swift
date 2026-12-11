import SwiftUI

/// What the Chat tab keeps while the editor is closed, and the jobs it carries.
///
/// Held by `ContentView`, as the store's model is: an answer still coming when the editor closes
/// must still be carried, or the conversation would wait on it for ever. What to send, what came
/// back and what happens next are Rust's (see `emu/chat.rs`), and so is the settings' flow, on the
/// desktop's own controller (`emu/chat_settings.rs`). This carries each request over
/// `ChatCarrier`, adding the key the request names, answers the model's calls on the source, and
/// does what the settings ask: the key in `ChatKeys`, and the provider, model, Ollama's address
/// and the confirmed addresses in the app's defaults.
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
    /// What the settings say, read again after every change: their form while it is open.
    private(set) var settings = ChatSettingsState()
    /// The key as typed in the form. Never shown, and handed to the form as it is typed.
    private(set) var key = ""
    /// Shows Settings' Chat page: set by the view that hosts Settings.
    @ObservationIgnored var showSettings: () -> Void = {}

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
    /// With no key kept, or nothing to choose a model from, the settings open by themselves: the
    /// controller asks whether a key is kept, and opens them on the answer.
    func open() {
        guard !begun else { return }
        begun = true
        if let file = Self.skillsFile() { machine.chatKeep(file) }
        let confirmed = defaults.stringArray(forKey: Self.confirmedKey) ?? []
        machine.chatBegin(provider: provider, model: model, address: address, confirmed: confirmed)
        pump()
    }

    // MARK: - The conversation

    /// Asks the model what the prompt says. A question that would go to an Ollama off the device
    /// that the person has not confirmed opens the settings on its address instead, saying why.
    func ask() -> Bool {
        if settings.confirm {
            setting("confirm")
            showSettings()
            return false
        }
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
            let typed = machine.chatTypedKey(p)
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
        let now = machine.chatSettings()
        if now != settings { settings = now }
        serve()
    }

    // MARK: - The settings

    /// Changes the settings, and carries whatever that asks for: a check, a list of models.
    private func setting(_ action: String, _ value: String = "") {
        machine.chatSettingsDo(action, value)
        pump()
    }

    /// Changes a field of the form as it is typed in: nothing goes anywhere until Save.
    private func type(_ field: String, _ value: String) {
        machine.chatSettingsDo(field, value)
        refresh()
    }

    /// The gear: opens the settings, or closes them.
    func toggleSettings() {
        if settings.form != nil { close() } else { openSettings() }
    }

    func openSettings() {
        key = ""
        setting("open")
    }

    /// Closes the settings, keeping nothing typed in them.
    func close() {
        key = ""
        setting("close")
    }

    /// The settings now show `p`: its form starts afresh, with no key typed.
    func showing(_ p: String) {
        if settings.form?.provider != p { key = "" }
        setting("provider", p)
    }

    func typeKey(_ text: String) {
        key = text
        type("key", text)
    }

    func typeAddress(_ text: String) { type("address", text) }

    func typeModel(_ text: String) { type("model", text) }

    /// Asks for the models again, at the address as typed now, after a list that failed.
    func listAgain() { setting("list_again") }

    /// Save: checks the key typed, keeps it once the check passes, and only then uses what the
    /// settings say. A key whose check fails is kept nowhere.
    func save() { setting("save") }

    func forget() { setting("forget") }

    /// Does what the settings ask of the app: the Keychain off the main actor, the defaults.
    private func serve() {
        while let want = machine.chatWant() {
            switch want {
            case .lookUp(let p):
                Task { [weak self] in
                    let state = await Task.detached { ChatKeys.state(p) }.value
                    switch state {
                    case .kept: self?.answer("look_up", p, "kept")
                    case .none: self?.answer("look_up", p, "none")
                    case .unreadable(let why): self?.answer("look_up", p, "failed", why)
                    }
                }
            case .keep(let p, let key):
                Task { [weak self] in
                    let done = await Task.detached { Result { try ChatKeys.set(p, key) } }.value
                    self?.answered("keep", p, done)
                }
            case .forget(let p):
                Task { [weak self] in
                    let done = await Task.detached { Result { try ChatKeys.forget(p) } }.value
                    self?.answered("forget", p, done)
                }
            case .confirmed(let addresses):
                defaults.set(addresses, forKey: Self.confirmedKey)
            case .remember(let p, let model, let address):
                defaults.set(p, forKey: Self.providerKey)
                defaults.set(model, forKey: Self.modelKey)
                defaults.set(address, forKey: Self.addressKey)
            }
        }
    }

    private func answer(_ want: String, _ provider: String, _ outcome: String, _ why: String = "") {
        machine.chatAnswer(want, provider, outcome, why)
        pump()
    }

    /// Answers a keep or a forget with how the Keychain took it.
    private func answered(_ want: String, _ provider: String, _ done: Result<Void, Error>) {
        switch done {
        case .success: answer(want, provider, "done")
        case .failure(let error): answer(want, provider, "failed", ChatKeys.sentence(error.localizedDescription))
        }
    }

    /// What the prompt says before anything is typed: who will be asked, or what is missing.
    var hint: String { settings.hint }

    private static let providerKey = "chat.provider"
    private static let modelKey = "chat.model"
    private static let addressKey = "chat.address"
    /// The Ollama addresses off the device the person pressed Save on.
    private static let confirmedKey = "chat.confirmed"
    private static let pollMilliseconds = 100
}
