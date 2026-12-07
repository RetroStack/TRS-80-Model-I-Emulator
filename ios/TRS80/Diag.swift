import os

/// What the app says about itself in the unified log, under one subsystem:
/// `log stream --predicate 'subsystem == "org.retrostack.trs80"'`, or Console.app.
///
/// Before this the app logged nothing at all. A failure reached the person as one line in the
/// status bar, overwritten by the next, and a report of "Insert did nothing" had no trace to go
/// with it. Every failure the app shows is now also a warning here.
///
/// Messages are marked public: they are the same words the status bar shows, and a log whose
/// every line reads `<private>` is no help in a bug report. Never a key, a prompt or what a
/// file holds, and nothing from the paths that run every frame (polling, drawing, pulling
/// audio), which would bury everything else. Debug lines cost nothing unless a log stream asks
/// for them, which is the unified log's own switch.
enum Diag {
    static let log = Logger(subsystem: "org.retrostack.trs80", category: "app")

    static func warn(_ message: String) {
        log.warning("\(message, privacy: .public)")
    }

    /// A panic in the library: its thread, place and message, which the status bar never shows.
    static func fault(_ message: String) {
        log.fault("\(message, privacy: .public)")
    }

    static func debug(_ message: @autoclosure () -> String) {
        let text = message()
        log.debug("\(text, privacy: .public)")
    }
}
