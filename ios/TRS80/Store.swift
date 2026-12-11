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
