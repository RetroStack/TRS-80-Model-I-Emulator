import Foundation

/// `json` as an object, or nil when it is none: for JSON whose caller says its own failure, in its
/// own words, where a readout's is said by ``Readout``.
func jsonObject(_ json: String?) -> [String: Any]? {
    guard let json else { return nil }
    return (try? JSONSerialization.jsonObject(with: Data(json.utf8))) as? [String: Any]
}

/// JSON the library hands over, read.
///
/// A readout that will not parse is a bug in the Rust side's contract, and was met with an empty
/// value and no word: a sheet drew nothing, or a default. The fallback is the caller's, as it was;
/// the failure is now said, once per readout, since most are read every few hundred milliseconds
/// and a broken one would otherwise fill the log.
enum Readout {
    private static var said = Set<String>()
    private static let lock = NSLock()

    /// Where a failure goes: the log, or a test's list.
    static var sink: (String) -> Void = { Diag.warn($0) }

    /// `json` as an object, or nil, said, when it is not one.
    static func object(_ name: String, _ json: String?) -> [String: Any]? {
        guard let parsed = value(name, json) else { return nil }
        guard let object = parsed as? [String: Any] else {
            failed(name, "it is not an object")
            return nil
        }
        return object
    }

    /// `json` as a list of objects, or nil, said, when it is not one.
    static func rows(_ name: String, _ json: String?) -> [[String: Any]]? {
        guard let parsed = value(name, json) else { return nil }
        guard let rows = parsed as? [[String: Any]] else {
            failed(name, "it is not a list of objects")
            return nil
        }
        return rows
    }

    private static func value(_ name: String, _ json: String?) -> Any? {
        guard let json else {
            failed(name, "the library gave no answer")
            return nil
        }
        do {
            return try JSONSerialization.jsonObject(with: Data(json.utf8))
        } catch {
            failed(name, error.localizedDescription)
            return nil
        }
    }

    /// Say that `name` could not be read, the first time only.
    static func failed(_ name: String, _ why: String) {
        lock.lock()
        let first = said.insert(name).inserted
        lock.unlock()
        if first { sink("the library's \(name) readout could not be read: \(why)") }
    }
}
