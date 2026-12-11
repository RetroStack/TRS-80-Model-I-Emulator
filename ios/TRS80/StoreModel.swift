import Foundation
import UIKit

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
