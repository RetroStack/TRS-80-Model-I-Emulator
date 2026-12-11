import SwiftUI

/// What the editor keeps while it is closed.
///
/// Held by `ContentView` rather than inside the editor, which is built afresh every time it
/// opens: a source typed, compiled and stopped at a breakpoint would otherwise be gone the moment
/// the editor was closed to watch the program run. The breakpoints are not here — they are lines
/// kept in Rust, beside the machine, and they outlive the editor on their own.
@Observable
final class EditorModel {
    var text = EditorView.template
    var name = EditorView.defaultName
    /// Whether `name` was chosen: by opening a source or saving under a name. Not for the
    /// template, whose name nobody chose, so its Save asks before it replaces a file already there.
    var named = false
    var build: Build?
    var note: String?
    var failed = false
    /// Whether the buffer is empty, so there is nothing to assemble. Stored rather than worked out
    /// from `text` in `body`, which would rebuild the editor on every keystroke.
    var blank = false
    /// Whether it has changed since it was opened or saved. Not at first: the template is a place
    /// to start, not work to keep.
    var unsaved = false
    /// Where a source with no `ORG` of its own goes, in hex as typed. Empty for the assembler's
    /// default, which the field shows greyed. The desktop has had this field all along.
    var origin = ""
    /// Which of the panel's tabs is showing.
    var pane = Pane.registers
    /// Whether the panel is open, rather than folded down to its tabs.
    var panelOpen = true
    /// The memory browser's page, cursor and fields.
    let memory = MemoryState()
}
