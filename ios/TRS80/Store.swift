import Foundation
import UIKit

/// The RetroStore tab, decoded from `trs80_store_rows`.
///
/// Decided in Rust (see `emu/store.rs`) and only drawn here: what has come, what each title needs
/// from this machine, and the words for its button, its reason and its switch. Those words are
/// the store crate's, so this tab says what the desktop's does.
struct StoreRows: Equatable {
    /// `fetching`, `failed` or `ready`.
    var status = "fetching"
    /// Why the catalogue could not be fetched, when it could not.
    var why = ""
    /// Whether something failed that asking again would fetch.
    var retry = false
    /// What the tab says while the catalogue is asked for, from the store crate.
    var asking = ""
    /// How many titles came, with the noun agreeing, from the store crate.
    var heading = ""
    var titles: [Title] = []

    /// One title, judged against the machine as it is now.
    struct Title: Equatable, Identifiable {
        let id: String
        let name: String
        let author: String
        let year: Int?
        let description: String
        let size: Int?
        /// "author, year, size", with what the store left out left out, from the store crate.
        let about: String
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
        guard let object = Readout.object("store", json) else { return StoreRows() }
        let titles = (object["titles"] as? [[String: Any]] ?? []).map { t in
            Title(
                id: t["id"] as? String ?? "",
                name: t["name"] as? String ?? "",
                author: t["author"] as? String ?? "",
                year: t["year"] as? Int,
                description: t["description"] as? String ?? "",
                size: t["size"] as? Int,
                about: t["about"] as? String ?? "",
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
            asking: object["asking"] as? String ?? "",
            heading: object["heading"] as? String ?? "",
            titles: titles
        )
    }
}

/// What the RetroStore tab keeps while the media sheet is closed, and the requests it carries.
///
/// Held by `ContentView`, as the editor's model is. The sheet is built afresh each time it
/// opens, and a request cut off when it closed would never be answered, so the store would
/// wait on it for ever: each request runs in a task of its own rather than the sheet's. What
/// to fetch next and what has come are Rust's (see `emu/store.rs`). This carries each request over
/// the chat's carrier and hands the answer back on the main actor, where every call into the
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
            // Said once, as `read` keeps it from being tried again: the row showed no picture
            // and nothing said why.
            let picture = UIImage(data: png)
            if picture == nil { Diag.warn("the picture for store title \(title.id) could not be decoded") }
            pictures[title.id] = picture
        }
    }

    /// Start every request the store wants made now. Each answer starts the next.
    private func pump() {
        while let job = machine.storeNext() {
            guard case .fetch(let fetch) = job else {
                // The ticket only: never a URL or a body.
                let ticket = job.ticket
                Diag.warn("store request \(ticket) could not be read")
                machine.storeDone(ticket, .failure(UnreadableJob(ticket: ticket)))
                continue
            }
            Task { [weak self] in
                // Carried as the chat's are, with no key, by the one carrier the app has.
                let answer: Result<(status: Int, body: Data), Error>
                do {
                    answer = .success(try await ChatCarrier.carry(fetch, key: nil))
                } catch {
                    answer = .failure(error)
                }
                guard let self else { return }
                self.machine.storeDone(fetch.ticket, answer)
                self.pump()
            }
        }
        refresh()
    }
}
