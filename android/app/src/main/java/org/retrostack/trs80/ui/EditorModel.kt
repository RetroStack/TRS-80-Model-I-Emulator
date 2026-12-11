package org.retrostack.trs80.ui

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/**
 * What the editor keeps while it is closed.
 *
 * Held by the activity rather than inside the sheet, which is composed from nothing every time
 * it opens: a source typed, compiled and stopped at a breakpoint would otherwise be gone the
 * moment the sheet was closed to watch the program run. The breakpoints are not here — they are
 * lines kept in Rust, beside the machine, and they outlive the sheet on their own.
 */
@Stable
class EditorModel {
    var name by mutableStateOf(DEFAULT_NAME)

    /**
     * Whether [name] was chosen: by opening a source or saving under a name. Not for the template,
     * whose name nobody chose, so its Save asks before it replaces a file already there.
     */
    var named by mutableStateOf(false)
    var build by mutableStateOf<Build?>(null)
    var note by mutableStateOf<String?>(null)
    var failed by mutableStateOf(false)

    /** The buffer as it was when the sheet last closed, put back when it opens. */
    var text: String = TEMPLATE

    /** Whether the buffer is empty, so there is nothing to assemble. */
    var blank by mutableStateOf(TEMPLATE.isBlank())

    /**
     * Whether it has changed since it was opened or saved. Not at first: the template is a place
     * to start, not work to keep.
     */
    var unsaved by mutableStateOf(false)

    /**
     * Where a source with no `ORG` of its own goes, in hex as typed. Empty for the assembler's
     * default, which the field shows greyed. The desktop has had this field all along.
     */
    var origin by mutableStateOf("")

    /** Which of the panel's tabs is showing. */
    var pane by mutableStateOf(Pane.REGISTERS)

    /** Whether the panel is open, rather than folded down to its tabs. */
    var panelOpen by mutableStateOf(true)

    /** The memory browser's page, cursor and fields. */
    val memory = MemoryState()

    /**
     * The source view while the editor is open, so the chat can read and edit what is being
     * typed. Null while it is closed, when [text] is the buffer.
     */
    var live: CodeEditText? = null

    /** The buffer to keep while the app is away, or null when there is nothing unsaved. */
    internal fun draft(): Draft? =
        if (unsaved) Draft(name, named, origin, live?.source() ?: text) else null

    /** Put back a buffer kept while the app was away, still unsaved, and say so. */
    internal fun restore(draft: Draft) {
        name = draft.name
        named = draft.named
        origin = draft.origin
        text = draft.text
        blank = draft.text.isBlank()
        unsaved = true
        note = "${draft.name.substringAfterLast('/')}: put back as it was left, not yet saved"
        failed = false
    }
}
