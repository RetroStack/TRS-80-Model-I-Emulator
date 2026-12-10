import Foundation
import UIKit

/// A request the RetroStore wants made, decoded from `trs80_store_next`.
struct StoreFetch {
    let ticket: UInt64
    let url: URL
    /// What to POST, or nil for a GET.
    let body: Data?
    /// The most the answer may be, in bytes: past it the request fails rather than fill memory.
    let maxBytes: Int

    static func of(_ json: String) -> StoreFetch? {
        guard let data = json.data(using: .utf8),
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let ticket = (object["ticket"] as? NSNumber)?.uint64Value,
              let url = (object["url"] as? String).flatMap(URL.init(string:))
        else { return nil }
        let body = (object["body"] as? String).flatMap { Data(base64Encoded: $0) }
        let most = (object["max_bytes"] as? NSNumber)?.intValue ?? 64 << 20
        return StoreFetch(ticket: ticket, url: url, body: body, maxBytes: most)
    }
}

/// The RetroStore tab, decoded from `trs80_store_rows`.
///
/// Decided in Rust (see `emu.rs`) and only drawn here: what has come, what each title needs
/// from this machine, and the words for its button, its reason and its switch. Those words are
/// the store crate's, so this tab says what the desktop's does.
struct StoreRows: Equatable {
    /// `fetching`, `failed` or `ready`.
    var status = "fetching"
    /// Why the catalogue could not be fetched, when it could not.
    var why = ""
    /// Whether something failed that asking again would fetch.
    var retry = false
    var titles: [Title] = []

    /// One title, judged against the machine as it is now.
    struct Title: Equatable, Identifiable {
        let id: String
        let name: String
        let author: String
        let year: Int?
        let description: String
        let size: Int?
        /// Whether its picture has come, to be read with `Machine.storePicture`.
        let picture: Bool
        /// `waiting`, `ready`, `blocked`, `failed` or `never`.
        let state: String
        /// Why it cannot be loaded, in every state but `waiting` and `ready`.
        let why: String?
        /// What the button that loads it says, when it is `ready`.
        let button: String?
        /// What the button that switches the machine for it says, when it is `blocked`.
        let switchLabel: String?

        /// Whether its name or author holds `filter`, ignoring case; a blank one holds anything.
        func matches(_ filter: String) -> Bool {
            let f = filter.trimmingCharacters(in: .whitespaces)
            return f.isEmpty || name.localizedCaseInsensitiveContains(f)
                || author.localizedCaseInsensitiveContains(f)
        }
    }

    static func of(_ json: String) -> StoreRows {
        guard let data = json.data(using: .utf8),
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        else { return StoreRows() }
        let titles = (object["titles"] as? [[String: Any]] ?? []).map { t in
            Title(
                id: t["id"] as? String ?? "",
                name: t["name"] as? String ?? "",
                author: t["author"] as? String ?? "",
                year: t["year"] as? Int,
                description: t["description"] as? String ?? "",
                size: t["size"] as? Int,
                picture: t["picture"] as? Bool ?? false,
                state: t["state"] as? String ?? "waiting",
                why: t["why"] as? String,
                button: t["button"] as? String,
                switchLabel: t["switch"] as? String
            )
        }
        return StoreRows(
            status: object["status"] as? String ?? "fetching",
            why: object["why"] as? String ?? "",
            retry: object["retry"] as? Bool ?? false,
            titles: titles
        )
    }
}

/// An answer that was not a 200, said the way the status bar shows a failure.
struct StoreRefused: LocalizedError {
    let host: String
    let status: Int
    var errorDescription: String? { "\(host) answered \(status)" }
}

/// Make one of the store's requests over URLSession: a POST when it carries a body, a GET when
/// it does not.
///
/// The Rust library links no TLS, so the bytes travel here and nothing else does: what to ask
/// for, and what an answer means, are Rust's. URLSession hands a 500 back as data rather than
/// failing, and the store answers a request it cannot read with a 500 and an HTML page, so
/// anything but a 200 is made a failure here. The timeout is the desktop's thirty seconds.
func fetchStore(_ request: StoreFetch) async throws -> Data {
    var asked = URLRequest(url: request.url, timeoutInterval: 30)
    if let body = request.body {
        asked.httpMethod = "POST"
        asked.httpBody = body
        asked.setValue("application/octet-stream", forHTTPHeaderField: "Content-Type")
    }
    let (bytes, response) = try await URLSession.shared.bytes(for: asked)
    let status = (response as? HTTPURLResponse)?.statusCode ?? 0
    guard status == 200 else {
        throw StoreRefused(host: request.url.host ?? "the store", status: status)
    }
    return try await readAtMost(bytes, declared: response.expectedContentLength, most: request.maxBytes)
}

/// What the RetroStore tab keeps while the media sheet is closed, and the requests it carries.
///
/// Held by `ContentView`, as the editor's model is. The sheet is built afresh each time it
/// opens, and a request cut off when it closed would never be answered, so the store would
/// wait on it for ever: each request runs in a task of its own rather than the sheet's. What
/// to fetch next and what has come are Rust's (see `emu.rs`). This carries each request over
/// `fetchStore` and hands the answer back on the main actor, where every call into the
/// machine is made.
@MainActor
@Observable
final class StoreModel {
    @ObservationIgnored private let machine: Machine

    /// What the tab draws, read again after every answer and every change to the machine.
    private(set) var rows = StoreRows()

    /// Each title's picture, once decoded.
    private(set) var pictures: [String: UIImage] = [:]

    /// The titles whose picture has been read, decoded or not, so none is read twice.
    @ObservationIgnored private var read: Set<String> = []

    init(machine: Machine) {
        self.machine = machine
    }

    /// Open the store, the first time the tab is shown, and start whatever it wants fetched.
    /// With `again`, ask again for what failed instead.
    func open(again: Bool = false) {
        machine.storeOpen(again: again)
        pump()
    }

    /// Read the rows again, and decode any picture that has come since.
    func refresh() {
        rows = machine.storeRows()
        for title in rows.titles where title.picture && !read.contains(title.id) {
            guard let png = machine.storePicture(title.id) else { continue }
            read.insert(title.id)
            pictures[title.id] = UIImage(data: png)
        }
    }

    /// Start every request the store wants made now. Each answer starts the next.
    private func pump() {
        while let request = machine.storeNext() {
            Task { [weak self] in
                let answer: Result<Data, Error>
                do {
                    answer = .success(try await fetchStore(request))
                } catch {
                    answer = .failure(error)
                }
                guard let self else { return }
                self.machine.storeDone(request.ticket, answer)
                self.pump()
            }
        }
        refresh()
    }
}
