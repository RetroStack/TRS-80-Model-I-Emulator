import Foundation

/// Everything already in the library, newest first.
func library(in root: URL) -> [URL] {
    let media = root.appendingPathComponent("media")
    let keys: [URLResourceKey] = [.contentModificationDateKey, .fileSizeKey]
    let found = (try? FileManager.default.contentsOfDirectory(
        at: media,
        includingPropertiesForKeys: keys
    )) ?? []
    return found.sorted { a, b in
        let dateA = (try? a.resourceValues(forKeys: [.contentModificationDateKey]))?
            .contentModificationDate ?? .distantPast
        let dateB = (try? b.resourceValues(forKeys: [.contentModificationDateKey]))?
            .contentModificationDate ?? .distantPast
        return dateA > dateB
    }
}

/// Copy a file the document picker granted into the app's own storage.
///
/// The emulator reads only inside its container, which is a rule it enforces itself rather
/// than leaving to the sandbox — so a picked file is copied in rather than opened where it
/// lies. That is also what makes a disk writable: a security-scoped URL is not guaranteed
/// past the launch that produced it, and a disk that could not be written back afterwards
/// would lose whatever was saved to it.
///
/// Never over a file that is there. This used to delete `media/<name>` and copy, which replaced
/// a disk the machine had written to with a fresh copy, and when Files handed back a library
/// file itself (open in place, with file sharing on) deleted it outright: the source and the
/// target were the same file. A file already in the library is now used as it is, and anything
/// else is placed by the library, which takes "name (2)" rather than replace one.
///
/// The path inside the app's storage, or nil once the reason has been shown.
func copyIntoLibrary(_ source: URL, machine: Machine) -> String? {
    let media = machine.root.appendingPathComponent("media")
    let name = source.lastPathComponent
    let scoped = source.startAccessingSecurityScopedResource()
    defer { if scoped { source.stopAccessingSecurityScopedResource() } }

    let folder = source.deletingLastPathComponent().resolvingSymlinksInPath().standardizedFileURL
    if folder == media.resolvingSymlinksInPath().standardizedFileURL {
        return "media/\(name)"
    }
    do {
        let bytes = try Data(contentsOf: source)
        let added = machine.addToLibrary(name, bytes)
        // A file another app opened in this one arrives as a copy in Documents/Inbox, which the
        // system leaves for the app to remove. Kept, every file opened that way was there
        // twice, and Inbox grew for good.
        let inbox = machine.root.appendingPathComponent("Inbox").resolvingSymlinksInPath()
            .standardizedFileURL
        if added != nil, folder == inbox {
            try? FileManager.default.removeItem(at: source)
        }
        return added
    } catch {
        machine.fail("\(name) could not be read: \(error.localizedDescription)")
        return nil
    }
}

/// The assembly already in the app's storage, so a file can be opened without a picker.
func sourceFiles(in root: URL) -> [String] {
    let exts = sourceExtensions
    return ["src", "media"].flatMap { dir -> [String] in
        let at = root.appendingPathComponent(dir)
        let names = (try? FileManager.default.contentsOfDirectory(atPath: at.path)) ?? []
        return names
            .filter { exts.contains(($0 as NSString).pathExtension.lowercased()) }
            .map { "\(dir)/\($0)" }
    }.sorted()
}
