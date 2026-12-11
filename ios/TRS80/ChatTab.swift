import SwiftUI

/// What Clear asks before it empties the conversation. It acted on one tap, and took the only way
/// back to the source before the model's edits with it; it says so while there is one.
func clearQuestion(undoable: Bool) -> String {
    undoable ? "Clear the conversation? Undo AI edit goes with it." : "Clear the conversation?"
}

/// What Forget key asks before it takes the key out of the Keychain, as it did on one tap.
func forgetQuestion(_ provider: String) -> String {
    "Forget the \(provider) key? It has to be typed in again to use the chat."
}

/// The Chat tab: the conversation, newest at the foot, over the prompt.
///
/// `prompting` says when the prompt has the keyboard, so the editor can give the chat the room.
/// A question sent puts the keyboard away.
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
            Text(errorLine(row.text)).foregroundStyle(Palette.error).textSelection(.enabled)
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
    /// The form as the controller has it: every change goes to it, and comes back in this.
    let form: ChatSettingsState.Form
    @State private var askingForget = false
    @State private var revealKey = false

    var body: some View {
        let provider = chat.providerOf(form.provider)
        let idle = form.idle
        let key = Binding(get: { chat.key }, set: { chat.typeKey($0) })
        let address = Binding(
            get: { chat.settings.form?.address ?? "" }, set: { chat.typeAddress($0) }
        )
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
                                TextField(provider.hint, text: key)
                                    .textInputAutocapitalization(.never)
                                    .autocorrectionDisabled()
                                    .accessibilityLabel("Key")
                            } else {
                                SecureField(provider.hint, text: key)
                                    .textInputAutocapitalization(.never)
                                    .autocorrectionDisabled()
                                    .accessibilityLabel("Key")
                            }
                            Button(revealKey ? "Hide" : "Show") { revealKey.toggle() }
                                .buttonStyle(.borderless)
                        }
                    } else {
                        TextField("http://192.168.1.20:11434", text: address)
                            .keyboardType(.URL)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .accessibilityLabel("Address")
                    }
                    ModelPicker(chat: chat, form: form)
                } footer: {
                    if let provider, provider.keyed {
                        switch form.kept {
                        case true?: Text("A key is kept on this device, in its Keychain.")
                        case false?: Text("None kept yet. Save checks it, then keeps it on this device.")
                        case nil: EmptyView()
                        }
                    }
                }
                Section {
                    if let provider { Text(provider.sends).font(.footnote) }
                    switch form.saving {
                    case "checking": Busy(what: "checking the key")
                    case "keeping": Busy(what: "keeping the key")
                    default: EmptyView()
                    }
                    if let said = form.said {
                        Text(said)
                            .font(.footnote)
                            .foregroundStyle(form.failed ? Palette.error : Color.primary)
                    }
                    if let provider, provider.keyed, form.kept == true {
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
    let form: ChatSettingsState.Form

    var body: some View {
        let list = chat.state.models.provider == form.provider ? chat.state.models : nil
        let model = Binding(get: { chat.settings.form?.model ?? "" }, set: { chat.typeModel($0) })
        if let list, list.state == "listed", !list.models.isEmpty {
            Picker("Model", selection: model) {
                if form.model.isEmpty { Text("choose one").tag("") }
                ForEach(list.models, id: \.id) { Text($0.name).tag($0.id) }
            }
            if !list.why.isEmpty { Text(list.why).font(.footnote) }
        } else {
            TextField("a model's id", text: model)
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
                Text(list?.why ?? "").font(.footnote).foregroundStyle(Palette.error)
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
