import Foundation

/// A provider the chat can talk to, from `Native.Text.chatProviders`.
struct ChatProvider: Equatable, Identifiable {
    /// What it is saved and its key kept under.
    let id: String
    let name: String
    /// Whether it needs a key. Only Ollama does not.
    let keyed: Bool
    /// What a key looks like, for an empty key field.
    let hint: String
    /// The one line saying what goes to it.
    let sends: String
    /// Whether its models can be listed without a key. The others' wait until one is kept.
    let openList: Bool
    /// Where it is looked for by default, for one on this machine: Ollama's.
    var address: String? = nil

    static func all(_ json: String) -> [ChatProvider] {
        let rows = Readout.rows("chat providers", json) ?? []
        return rows.map { o in
            ChatProvider(
                id: o["id"] as? String ?? "",
                name: o["name"] as? String ?? "",
                keyed: o["keyed"] as? Bool ?? false,
                hint: o["hint"] as? String ?? "",
                sends: o["sends"] as? String ?? "",
                openList: o["open_list"] as? Bool ?? false,
                address: o["address"] as? String
            )
        }
    }
}

/// Something the chat needs the app to do, decoded from `trs80_chat_next`.
enum ChatJob {
    /// A request to carry.
    case fetch(ChatFetch)
    /// A call on the editor's source, answered with `Machine.chatEditor`.
    case editor(ticket: UInt64)
    /// A job whose ticket could be read and nothing else, answered with `UnreadableJob`. Rust has
    /// taken it off its queue already, so a job dropped here was never answered, and the chat
    /// said it was working until Stop.
    case unreadable(ticket: UInt64, kind: String)

    /// The job, or one only its ticket could be read of; nil when not even that could.
    static func of(_ json: String) -> ChatJob? {
        guard let o = jsonObject(json),
              let ticket = (o["ticket"] as? NSNumber)?.uint64Value
        else { return nil }
        let kind = o["kind"] as? String ?? ""
        switch kind {
        case "editor": return .editor(ticket: ticket)
        case "fetch":
            return ChatFetch.of(o, ticket: ticket).map(ChatJob.fetch)
                ?? .unreadable(ticket: ticket, kind: kind)
        default: return .unreadable(ticket: ticket, kind: kind)
        }
    }
}

extension ChatJob {
    /// The ticket a job is answered by, whatever it is.
    var ticket: UInt64 {
        switch self {
        case .fetch(let fetch): fetch.ticket
        case .editor(let ticket), .unreadable(let ticket, _): ticket
        }
    }
}

/// What an unreadable job is answered with: which one, and never what it held.
struct UnreadableJob: LocalizedError {
    let ticket: UInt64
    var errorDescription: String? { "the app could not read request \(ticket)" }
}

/// A request to carry. It holds no key: `key` says whose the app adds, `kept` or `typed`, for
/// `provider`, in the header `authHeader` after `authPrefix`; `none` adds nothing.
struct ChatFetch {
    let ticket: UInt64
    let method: String
    let url: URL
    let headers: [(name: String, value: String)]
    let body: Data?
    let timeout: TimeInterval
    /// The most the answer may be, in bytes: past it the request fails rather than fill memory.
    let maxBytes: Int
    /// Whether a redirect may be followed. Never while a key goes with the request.
    let follow: Bool
    /// Whether plain `http://` may be used, for Ollama on the person's own network.
    let cleartext: Bool
    let authHeader: String?
    let authPrefix: String
    let key: String
    let provider: String?

    static func of(_ o: [String: Any], ticket: UInt64) -> ChatFetch? {
        guard let method = o["method"] as? String,
              let url = (o["url"] as? String).flatMap(URL.init(string:)),
              let key = o["key"] as? String
        else { return nil }
        let auth = o["auth"] as? [String: Any]
        return ChatFetch(
            ticket: ticket,
            method: method,
            url: url,
            headers: (o["headers"] as? [[String]] ?? []).compactMap { pair in
                pair.count == 2 ? (pair[0], pair[1]) : nil
            },
            body: (o["body"] as? String).flatMap { Data(base64Encoded: $0) },
            timeout: (o["timeout"] as? NSNumber)?.doubleValue ?? 60,
            maxBytes: (o["max_bytes"] as? NSNumber)?.intValue ?? 32 << 20,
            follow: o["follow"] as? Bool ?? false,
            cleartext: o["cleartext"] as? Bool ?? false,
            authHeader: auth?["header"] as? String,
            authPrefix: auth?["prefix"] as? String ?? "",
            key: key,
            provider: o["provider"] as? String
        )
    }
}

/// What the Chat tab and its settings show, decoded from `Native.Text.chat`.
///
/// Decided in Rust (see `emu/chat.rs`) and only drawn here, so the chat on an iPhone or an iPad says
/// what the desktop's does.
struct ChatState: Equatable {
    var version: UInt64 = 0
    /// Whether a question is being answered: Send is Stop, and the version is polled.
    var busy = false
    /// Whether there is an edit of the model's to undo.
    var undo = false
    var rows: [Row] = []
    /// The RetroStack skills: what is kept, and the settings' buttons.
    var skills = Skills()
    var check = Progress()
    var models = Progress()
    /// What the chat was last set up with.
    var provider = ""
    var model = ""
    var address = ""

    /// A part of the transcript. `kind` is `you`, `prose`, `code`, `tool`, `note` or `error`.
    struct Row: Equatable {
        let kind: String
        let text: String
    }

    /// Where a key check or a list of models has got, for `provider`: `idle`, `checking` or
    /// `listing`, `passed` or `listed`, or `failed` with `why`. A list has its `models`, the
    /// `best` of them to start with, and in `why` the reason it is short when it is.
    struct Progress: Equatable {
        var state = "idle"
        var provider = ""
        var why = ""
        var models: [Model] = []
        var best: String?
    }

    /// What the settings say of the skills: the `note`, whether Check can be pressed, and what
    /// the Download button says when there is one.
    struct Skills: Equatable {
        var note = ""
        var check = false
        var download: String?

        static func of(_ value: Any?) -> Skills {
            guard let o = value as? [String: Any] else { return Skills() }
            return Skills(
                note: o["note"] as? String ?? "",
                check: o["check"] as? Bool ?? false,
                download: o["download"] as? String
            )
        }
    }

    struct Model: Equatable, Hashable {
        let id: String
        let name: String
    }

    static func of(_ json: String) -> ChatState {
        guard let o = Readout.object("chat", json) else { return ChatState() }
        let setup = o["setup"] as? [String: Any] ?? [:]
        return ChatState(
            version: (o["version"] as? NSNumber)?.uint64Value ?? 0,
            busy: o["busy"] as? Bool ?? false,
            undo: o["undo"] as? Bool ?? false,
            rows: (o["rows"] as? [[String: Any]] ?? []).map {
                Row(kind: $0["kind"] as? String ?? "prose", text: $0["text"] as? String ?? "")
            },
            skills: Skills.of(o["skills"]),
            check: progress(o["check"]),
            models: progress(o["models"]),
            provider: setup["provider"] as? String ?? "",
            model: setup["model"] as? String ?? "",
            address: setup["address"] as? String ?? ""
        )
    }

    private static func progress(_ value: Any?) -> Progress {
        guard let o = value as? [String: Any] else { return Progress() }
        return Progress(
            state: o["state"] as? String ?? "idle",
            provider: o["provider"] as? String ?? "",
            why: o["why"] as? String ?? "",
            models: (o["models"] as? [[String: Any]] ?? []).map {
                Model(id: $0["id"] as? String ?? "", name: $0["name"] as? String ?? "")
            },
            best: o["best"] as? String
        )
    }
}

/// The chat's settings as the desktop's controller has them (`emu/chat_settings.rs`): what is in
/// use, the hint, whether an Ollama off the device must be confirmed before anything goes to it,
/// and the form while it is open.
struct ChatSettingsState: Equatable {
    var provider = ""
    var model = ""
    var address = ""
    var hint = ""
    var confirm = false
    var form: Form?

    /// The form: its provider, address and model; whether a key is typed, never the key; where a
    /// Save has got, `idle`, `checking` or `keeping`; whether a key is kept for its provider, nil
    /// while that is found out; and what it said, and whether that failed.
    struct Form: Equatable {
        var provider: String
        var address: String
        var model: String
        var typed: Bool
        var saving: String
        var kept: Bool?
        var said: String?
        var failed: Bool
        /// Whether nothing is under way: the form's buttons wait while a Save is.
        var idle: Bool { saving == "idle" }
    }

    static func of(_ json: String) -> ChatSettingsState {
        guard let o = Readout.object("chat settings", json) else { return ChatSettingsState() }
        let setup = o["setup"] as? [String: Any] ?? [:]
        let form = (o["form"] as? [String: Any]).map { f in
            let said = f["said"] as? [String: Any]
            return Form(
                provider: f["provider"] as? String ?? "",
                address: f["address"] as? String ?? "",
                model: f["model"] as? String ?? "",
                typed: f["typed"] as? Bool ?? false,
                saving: f["saving"] as? String ?? "idle",
                kept: f["kept"] as? Bool,
                said: said?["text"] as? String,
                failed: said?["failed"] as? Bool ?? false
            )
        }
        return ChatSettingsState(
            provider: setup["provider"] as? String ?? "",
            model: setup["model"] as? String ?? "",
            address: setup["address"] as? String ?? "",
            hint: o["hint"] as? String ?? "",
            confirm: o["confirm"] as? Bool ?? false,
            form: form
        )
    }
}

/// Something only the app can do for the chat's settings: see `Machine.chatWant`.
enum ChatWant: Equatable {
    /// Say whether a key is kept for the provider.
    case lookUp(String)
    /// Keep this key for the provider: its check passed.
    case keep(String, String)
    /// Take the provider's key away.
    case forget(String)
    /// Remember these Ollama addresses off the device, which the person saved, for next time.
    case confirmed([String])
    /// Remember what is in use for next time: provider, model and address.
    case remember(String, String, String)

    static func of(_ json: String) -> ChatWant? {
        guard let o = Readout.object("chat want", json) else { return nil }
        let p = o["provider"] as? String ?? ""
        switch o["want"] as? String {
        case "look_up": return .lookUp(p)
        case "keep": return .keep(p, o["key"] as? String ?? "")
        case "forget": return .forget(p)
        case "confirmed": return .confirmed(o["addresses"] as? [String] ?? [])
        case "remember": return .remember(p, o["model"] as? String ?? "", o["address"] as? String ?? "")
        default:
            Diag.warn("a chat settings request this build does not know")
            return nil
        }
    }
}
