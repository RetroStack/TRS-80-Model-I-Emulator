package org.retrostack.trs80.ui

import androidx.compose.foundation.Canvas
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.DropdownMenu
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.border
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.layout.width
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.delay
import org.retrostack.trs80.Debug
import org.retrostack.trs80.Diag
import org.retrostack.trs80.EditorKey
import org.retrostack.trs80.editorKeyOf
import org.retrostack.trs80.KeyLayout
import org.retrostack.trs80.Machine
import org.retrostack.trs80.sourcesIn
import org.retrostack.trs80.Status
import java.io.File
import androidx.compose.ui.res.stringResource
import org.retrostack.trs80.R

/**
 * An unsaved buffer, kept in a file while the app is away.
 *
 * The buffer was only ever in memory. A font-scale or locale change the manifest did not absorb
 * destroyed the activity, and Android kills a process in the background when it likes; either
 * way unsaved source was gone. The activity keeps it at `onStop` and puts it back at the next
 * start. Lines rather than JSON, so the JVM tests can read it: the name and the origin cannot
 * hold a line break, and the text comes last, whole.
 */
internal data class Draft(val name: String, val named: Boolean, val origin: String, val text: String) {
    fun encode(): String = "$name\n${if (named) 1 else 0}\n$origin\n$text"

    companion object {
        fun decode(kept: String): Draft? {
            val parts = kept.split('\n', limit = 4)
            if (parts.size < 4 || parts[0].isEmpty()) return null
            return Draft(parts[0], parts[1] == "1", parts[2], parts[3])
        }
    }
}

/**
 * Whether a draft written at [draftAt] goes back over the source saved at [savedAt], which is
 * null for a source never saved: only when it is the newer of the two.
 */
internal fun restoresDraft(draftAt: Long, savedAt: Long?): Boolean = savedAt == null || draftAt > savedAt

/** Keep [draft] in [file], or with nothing unsaved, remove the one kept before. */
internal fun keepDraft(file: File, draft: Draft?) {
    if (draft == null) {
        file.delete()
        return
    }
    runCatching { file.writeText(draft.encode()) }
        .onFailure { Diag.warn("the unsaved source could not be kept", it) }
}

/**
 * The draft in [file] to put back, its source found under [root], or null. Taken either way:
 * one older than its source, saved since, is dropped, and one put back is unsaved work again,
 * which the next `onStop` keeps afresh.
 */
internal fun takeDraft(file: File, root: File): Draft? {
    if (!file.exists()) return null
    val draft = runCatching { Draft.decode(file.readText()) }.getOrNull()
    val saved = draft?.let { File(root, it.name) }?.takeIf { it.exists() }?.lastModified()
    val back = draft?.takeIf { restoresDraft(file.lastModified(), saved) }
    file.delete()
    return back
}

/** What to do with unsaved work that opening another source would replace. */
enum class Answer { SAVE, DISCARD, CANCEL }

/**
 * Whether a tapped source can replace the buffer at once. Not over unsaved work: one tap used to
 * lose it, though the desktop asks first and the media library refuses outright.
 */
internal fun opensNow(unsaved: Boolean): Boolean = !unsaved

/**
 * What to go on with once the question is answered: what was waiting, or nothing. A save that
 * failed goes on with nothing, so the work is still there to try again.
 */
internal fun <T> afterAnswer(answer: Answer, waiting: T, saved: Boolean): T? = when (answer) {
    Answer.DISCARD -> waiting
    Answer.SAVE -> waiting.takeIf { saved }
    Answer.CANCEL -> null
}

/** What was asked for over unsaved work: another source opened, or a new one started. */
sealed interface Pending {
    data class Open(val file: String) : Pending
    data object New : Pending
}

/**
 * What a source given the name [typed] is saved as: a plain file name under `src/`, with `.asm`
 * added unless it already names an assembly source. Null for a name that is not a plain file name:
 * empty, a path, or hidden.
 */
internal fun savedAsName(typed: String, extensions: Set<String> = SOURCE_EXTENSIONS): String? {
    val t = typed.trim()
    if (t.isEmpty() || t.startsWith('.') || '/' in t || '\\' in t) return null
    val ext = t.substringAfterLast('.', "").lowercase()
    return "src/" + if (ext in extensions) t else "$t.asm"
}

/**
 * Whether Save can write where the buffer's name points without asking. A buffer started from the
 * template carries a name nobody chose, and must not replace a file already there under it: it
 * did, on every fresh launch, until there was a Save as.
 */
internal fun savesWithoutAsking(named: Boolean, exists: Boolean): Boolean = named || !exists

/**
 * The editor's handle row: its title at the left, the usual drag handle in the middle, and the X
 * that closes the editor at its right-hand end. The title had a row of its own under this, with
 * New, Save as and Save, which the one row of icons now holds.
 *
 * In the sheet's handle slot rather than in the editor's own header, because the slot stays put:
 * the header scrolls away on a phone on its side and is hidden while the source is being typed in,
 * and the way out should always be in the same place. The keyboard goes down first, so it does not
 * hang over the screen while the editor slides away.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun EditorHandle(onClose: () -> Unit) {
    val keyboard = LocalSoftwareKeyboardController.current
    val closeName = stringResource(R.string.close_the_editor)
    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
        Text(
            stringResource(R.string.assembler),
            style = MaterialTheme.typography.titleSmall,
            modifier = Modifier.align(Alignment.CenterStart).padding(start = 16.dp),
        )
        BottomSheetDefaults.DragHandle()
        Box(
            Modifier
                .align(Alignment.CenterEnd)
                .padding(end = 4.dp)
                .size(48.dp)
                .clip(RoundedCornerShape(8.dp))
                .clickable(role = Role.Button) {
                    keyboard?.hide()
                    onClose()
                }
                .semantics { contentDescription = closeName },
            contentAlignment = Alignment.Center,
        ) {
            val ink = MaterialTheme.colorScheme.onSurfaceVariant
            Canvas(Modifier.size(20.dp)) {
                drawIcon(Icon.CLOSE, Rect(0f, 0f, size.width, size.height), ink)
            }
        }
    }
}

/**
 * The assembly editor, and the debugger in it.
 *
 * Three buttons, not one with tick boxes: what to do with the program is a decision made at the
 * moment of pressing, and a mode you have to check first is a mode you get wrong. **Compile**
 * alone changes nothing in the machine, which is what makes it the button you lean on while
 * fixing errors. **Load** puts it in and stops at the entry, which is where debugging starts.
 *
 * Under the source are a panel of five tabs, which folds down to the tabs, and a status bar: where
 * the machine is, and what the editor last did. [below] is how far the sheet is off the screen,
 * for [EditorLayout], which keeps the status bar on it.
 *
 * Everything it reports comes from Rust — which button was pressed, where a tap on a line lands,
 * whether the marks can be trusted and why the machine stopped are all decisions, and they are
 * made once there rather than here and again in Swift.
 */
@OptIn(ExperimentalLayoutApi::class, ExperimentalMaterial3Api::class)
@Composable
fun EditorSheet(
    machine: Machine,
    state: EditorModel,
    chat: ChatModel,
    status: Status,
    below: () -> Float?,
    // Read only by the Screen tab, so the rest of the sheet is not recomposed with every frame.
    generation: () -> Long = { 0L },
) {
    val colors = MaterialTheme.colorScheme
    var view by remember { mutableStateOf<CodeEditText?>(null) }
    var sources by remember(machine) { mutableStateOf(sourcesIn(machine.root)) }
    var debug by remember { mutableStateOf(Debug()) }
    // Moved on by anything here that changes what the readout would say, so it is read again.
    var asked by remember { mutableIntStateOf(0) }
    // Whether the source has the focus: with the keyboard up as well, it is being typed in.
    var focused by remember { mutableStateOf(false) }
    // Whether the chat's prompt has it, likewise.
    var prompting by remember { mutableStateOf(false) }
    // A source tapped, or New, over unsaved work, waiting for Save, Discard or Cancel.
    var waiting by remember { mutableStateOf<Pending?>(null) }
    // The name being typed for Save as, while that question is open.
    var naming by remember { mutableStateOf<String?>(null) }
    val focus = LocalFocusManager.current

    // The chat begins the first time its tab shows: nothing is fetched before.
    LaunchedEffect(state.pane) {
        if (state.pane == Pane.CHAT) chat.open()
    }

    // At every stop and every step; while the machine runs, twice a second is enough to watch
    // the registers go by. Keyed on where it stopped only while paused, or a running machine
    // would restart this sixty times a second — and on the cycle count as well as the program
    // counter, because a breakpoint hit again at the same address is a new stop with new
    // registers.
    LaunchedEffect(
        status.paused,
        status.pc.takeIf { status.paused },
        status.cycles.takeIf { status.paused },
        asked,
    ) {
        debug = machine.debug()
        // Once more when the machine has had a slice to act on it: a watch or a breakpoint is
        // posted to the machine thread and reaches the published view a moment later.
        delay(100)
        debug = machine.debug()
        if (!status.paused) {
            while (true) {
                delay(500)
                debug = machine.debug()
            }
        }
    }

    // Follow the machine: scroll once to each new stop's line — a breakpoint, a step, a pause, a
    // Load — so the view is otherwise left where the reader put it. Keyed on the stop rather than
    // the program counter, which a breakpoint hit again at the same address, or a second Load
    // onto the same entry, leaves unchanged. While it runs there is no stop and no line.
    LaunchedEffect(debug.rest) {
        debug.line?.let { view?.showLine(it) }
    }

    DisposableEffect(Unit) {
        onDispose {
            view?.let { state.text = it.source() }
            state.live = null
        }
    }

    fun say(text: String, wrong: Boolean = false) {
        state.note = text
        state.failed = wrong
    }

    /** Write the buffer to [name], which it is called from then on. True when it was written. */
    fun write(name: String): Boolean {
        val saved = view?.let { machine.writeSource(name, it.source()) } == true
        if (saved) {
            state.name = name
            state.named = true
            state.unsaved = false
            sources = sourcesIn(machine.root)
            say("saved ${name.substringAfterLast('/')}")
        } else {
            // The reason, as iOS gives it. The machine's message row has it, behind this editor.
            say(machine.message.value?.text ?: "$name was not saved", wrong = true)
        }
        return saved
    }

    /**
     * Write the buffer back to its file. True when it was written. A buffer whose name nobody
     * chose asks for one instead of replacing a file already there.
     */
    fun save(): Boolean {
        if (!savesWithoutAsking(state.named, File(machine.root, state.name).exists())) {
            naming = ""
            return false
        }
        return write(state.name)
    }

    /** Start again from the template, under the name nobody chose. */
    fun startNew() {
        view?.setSource(TEMPLATE)
        state.blank = TEMPLATE.isBlank()
        state.unsaved = false
        state.name = DEFAULT_NAME
        state.named = false
        // A different document: its line 40 is not the last one's.
        machine.edited(newDocument = true)
        asked++
        state.build = null
        say("a new source")
    }

    /** Put [file] in the buffer in place of what is there. */
    fun open(file: String) {
        val text = machine.readSource(file)
        if (text == null) {
            // Said here: the machine's message row, which has the reason, is behind this editor.
            val why = machine.message.value?.text
            say(why ?: "could not open ${file.substringAfterLast('/')}", wrong = true)
            return
        }
        text.let {
            view?.setSource(it)
            // Set here, because `setSource` does not report an edit.
            state.blank = it.isBlank()
            state.unsaved = false
            // A different document: its line 40 is not the last one's.
            machine.edited(newDocument = true)
            asked++
            state.name = file
            state.named = true
            state.build = null
            say("opened ${file.substringAfterLast('/')}")
        }
    }

    // A source tapped while the buffer held unsaved work, until the question is answered.
    waiting?.let { pending ->
        fun answer(a: Answer) {
            val saved = a == Answer.SAVE && save()
            waiting = null
            when (val next = afterAnswer(a, pending, saved)) {
                is Pending.Open -> open(next.file)
                Pending.New -> startNew()
                null -> {}
            }
        }
        val replacing = when (pending) {
            is Pending.Open -> "Opening ${pending.file.substringAfterLast('/')}"
            Pending.New -> "Starting a new source"
        }
        AlertDialog(
            onDismissRequest = { answer(Answer.CANCEL) },
            title = { Text(stringResource(R.string.unsaved_changes)) },
            text = {
                Text(
                    "${state.name.substringAfterLast('/')} has changes that are not saved. " +
                        "$replacing replaces them.",
                )
            },
            confirmButton = { TextButton(onClick = { answer(Answer.SAVE) }) { Text(stringResource(R.string.save)) } },
            dismissButton = {
                Row {
                    TextButton(onClick = { answer(Answer.CANCEL) }) { Text(stringResource(R.string.cancel)) }
                    TextButton(onClick = { answer(Answer.DISCARD) }) { Text(stringResource(R.string.discard)) }
                }
            },
        )
    }

    // Save as: a name for the source, kept in src/.
    naming?.let { typed ->
        val target = savedAsName(typed)
        AlertDialog(
            onDismissRequest = { naming = null },
            title = { Text(stringResource(R.string.save_as)) },
            text = {
                Column {
                    Text(stringResource(R.string.a_name_for_the_source_kept_in_src))
                    OutlinedTextField(
                        value = typed,
                        onValueChange = { naming = it },
                        singleLine = true,
                        placeholder = { Text(stringResource(R.string.game)) },
                    )
                    if (target != null && File(machine.root, target).exists()) {
                        Text(
                            "${target.substringAfterLast('/')} is there already, and saving " +
                                "replaces it.",
                            color = MaterialTheme.colorScheme.error,
                        )
                    }
                }
            },
            confirmButton = {
                TextButton(enabled = target != null, onClick = {
                    naming = null
                    target?.let(::write)
                }) { Text(stringResource(R.string.save)) }
            },
            dismissButton = { TextButton(onClick = { naming = null }) { Text(stringResource(R.string.cancel)) } },
        )
    }

    fun build(inject: Boolean, run: Boolean) {
        val editor = view ?: return
        val origin = state.origin.toIntOrNull(16) ?: ORIGIN
        val out = Build.of(machine.assemble(editor.source(), origin, inject, run))
        state.build = out
        asked++
        // Worded in Rust, as every editor words it.
        say(out.said, wrong = out.failed)
        if (!out.ok) {
            // Open on the errors, and straight to the first, which is where you were going anyway.
            state.pane = Pane.ERRORS
            state.panelOpen = true
            out.problems.firstOrNull()?.let { editor.goTo(it.line, it.column, it.length) }
        }
    }

    // Ctrl+S, B, L and R from a hardware keyboard, the desktop's keys. A key whose button is
    // greyed does nothing, as the button would.
    fun shortcut(key: EditorKey): Boolean {
        val ready = !state.blank
        when (key) {
            EditorKey.SAVE -> if (state.unsaved) save()
            EditorKey.COMPILE -> if (ready) build(inject = false, run = false)
            EditorKey.LOAD -> if (ready) build(inject = true, run = false)
            EditorKey.RUN -> if (ready) build(inject = true, run = true)
        }
        return true
    }

    val dark = isSystemInDarkTheme()
    val chatShows = state.pane == Pane.CHAT && state.panelOpen
    EditorLayout(
        below = below,
        open = state.panelOpen,
        // The keyboard squeezes the sheet. While it is up for the source, the source has the room,
        // and while it is up for the chat's prompt, the chat has it.
        typing = focused && WindowInsets.isImeVisible,
        chat = chatShows,
        chatting = chatShows && prompting && WindowInsets.isImeVisible,
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp)
            // The same keys while the origin or the chat's prompt has the focus. The source's own
            // text view takes them itself: see `CodeEditText.onShortcut`.
            .onPreviewKeyEvent { e ->
                val n = e.nativeKeyEvent
                if (n.action != android.view.KeyEvent.ACTION_DOWN || n.repeatCount != 0) {
                    return@onPreviewKeyEvent false
                }
                editorKeyOf(n.keyCode, n.isCtrlPressed || n.isMetaPressed, n.isShiftPressed)
                    ?.let(::shortcut) ?: false
            },
        top = {
            // One row, as icons: the origin; Compile, Load and Compile & Run; the files and Save;
            // and the debugger's five. It scrolls sideways in a window too narrow for it.
            Row(
                Modifier
                    .fillMaxWidth()
                    .horizontalScroll(rememberScrollState())
                    .padding(vertical = 2.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                OriginField(
                    value = state.origin,
                    placeholder = "%04X".format(ORIGIN),
                    // Four hex digits at most, the way every address here is written.
                    onChange = { typed ->
                        state.origin = typed.uppercase().filter { it in '0'..'9' || it in 'A'..'F' }.take(4)
                    },
                )
                Spacer(Modifier.width(ORIGIN_GAP.dp))
                // Nothing to assemble in an empty buffer.
                val ready = !state.blank
                IconOnlyButton(Icon.COMPILE, stringResource(R.string.compile), { build(inject = false, run = false) }, ready)
                IconOnlyButton(Icon.LOAD_PROGRAM, stringResource(R.string.load), { build(inject = true, run = false) }, ready)
                IconOnlyButton(Icon.COMPILE_RUN, stringResource(R.string.compile_run), { build(inject = true, run = true) }, ready)
                GroupRule()
                FileMenu(
                    sources = sources,
                    canSaveAs = !state.blank,
                    onNew = { if (opensNow(state.unsaved)) startNew() else waiting = Pending.New },
                    onSaveAs = { naming = "" },
                    onOpen = { file -> if (opensNow(state.unsaved)) open(file) else waiting = Pending.Open(file) },
                )
                IconOnlyButton(Icon.SAVE_FILE, stringResource(R.string.save), { save() }, state.unsaved)
                GroupRule()
                // Resume steps off a breakpoint the machine is sitting on, so it makes progress
                // even when the stop was on the very instruction it is at. At PC waits for a line,
                // and the status bar says why there is none. The debug sheet draws the same five.
                DebugControls(
                    machine,
                    debug.paused,
                    atPc = debug.line != null,
                    onAtPc = { debug.line?.let { view?.showLine(it) } },
                    compact = true,
                )
            }
        },
        source = {
            // Clipped, because the text view draws its first line whatever height it is given,
            // and at none that line lands on the tabs.
            Column(Modifier.clipToBounds()) {
                AndroidView(
                    factory = { context ->
                        CodeEditText(context).also {
                            it.paint(
                                colors.onSurface.toArgb(),
                                colors.onSurfaceVariant.toArgb(),
                                colors.error.toArgb(),
                            )
                            // Colouring comes from the assembler, so the editor cannot disagree
                            // with the compiler about what a word is — see `syntax.rs`.
                            it.classify = machine::highlight
                            it.palette = KeyLayout.syntaxPalette(dark)
                            it.setSource(state.text)
                            // An edit makes the map stale — its line numbers may no longer
                            // describe the buffer — which only this side can see happen.
                            it.onEdited = {
                                machine.edited(newDocument = false)
                                if (debug.live) asked++
                                state.unsaved = true
                                state.blank = it.isBlank()
                                // What the model changed before this is the person's now: an
                                // undo of it would throw away what they typed.
                                chat.edited()
                            }
                            it.onGutterTap = { line ->
                                machine.toggleBreak(line)
                                asked++
                            }
                            it.onFocus = { has -> focused = has }
                            // A tap on a word while not typing, or a mouse resting on one, asks
                            // Rust what it holds.
                            it.onInspect = { text, at -> machine.inspect(text, at) }
                            view = it
                            state.live = it
                        }
                    },
                    update = {
                        // A light or dark switch while the editor is open: the colours were set
                        // once, when the view was made, and stayed as they were.
                        val palette = KeyLayout.syntaxPalette(dark)
                        if (!it.palette.contentEquals(palette)) {
                            it.paint(
                                colors.onSurface.toArgb(),
                                colors.onSurfaceVariant.toArgb(),
                                colors.error.toArgb(),
                            )
                            it.palette = palette
                        }
                        it.breaks = debug.breaks.toSet()
                        it.live = debug.live
                        it.current = debug.line
                        it.onShortcut = ::shortcut
                    },
                    modifier = Modifier.fillMaxWidth().weight(1f),
                )

                // Said in words, because a hollow dot does not explain itself.
                if (debug.breaks.isNotEmpty() && debug.note.isNotEmpty()) {
                    Text(
                        "breakpoints: ${debug.note}",
                        color = colors.error,
                        fontSize = 11.sp,
                        modifier = Modifier.padding(top = 4.dp),
                    )
                } else if (debug.breaks.isEmpty() && !state.blank) {
                    // How to set one: nothing on screen said a line number could be tapped.
                    Text(
                        "Tap a line number to set a breakpoint.",
                        color = colors.onSurfaceVariant,
                        fontSize = 11.sp,
                        modifier = Modifier.padding(top = 4.dp),
                    )
                }
            }
        },
        tabs = {
            Column {
                BarRule()
                PaneTabs(
                    state.pane,
                    state.panelOpen,
                    onPane = {
                        state.pane = it
                        state.panelOpen = true
                    },
                    onFold = { state.panelOpen = !state.panelOpen },
                    onGear = { chat.showSettings() }.takeIf { chatShows },
                )
            }
        },
        body = {
            // The chat scrolls its own transcript, and holds its prompt at the foot of the panel.
            if (chatShows) {
                ChatPane(chat, onFocus = { prompting = it }, onSent = { focus.clearFocus() })
            } else if (state.panelOpen) {
                Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState())) {
                    when (state.pane) {
                        Pane.SCREEN -> LiveScreen(
                            machine,
                            generation,
                            Modifier.fillMaxWidth().aspectRatio(SCREEN_ASPECT),
                        )
                        Pane.REGISTERS -> RegistersPane(debug)
                        Pane.ERRORS -> ErrorsPane(state.build) {
                            view?.goTo(it.line, it.column, it.length)
                        }
                        Pane.REPORT -> ReportPane(state.build)
                        Pane.MEMORY -> MemoryPane(machine, state.memory, debug)
                        Pane.WATCH -> WatchPane(machine, state.memory, debug) { asked++ }
                        Pane.CHAT -> {}
                    }
                }
            }
        },
        status = {
            // Opaque, and taking the taps that land on it, because what scrolls passes behind it.
            Column(
                Modifier
                    .background(BottomSheetDefaults.ContainerColor)
                    .pointerInput(Unit) {},
            ) {
                BarRule()
                StatusLine(debug, state.note, state.failed)
            }
        },
    )
}

/** How wide the origin field is, and the room after it, in dp. */
internal const val ORIGIN_W = 64f
internal const val ORIGIN_GAP = 4f

/**
 * How wide the editor's row is: the origin, three build buttons, a rule, the files and Save, a
 * rule, and the debugger's five. A phone on its side has at least 569 dp less the sheet's 32 of
 * margin, so it fits in one row there.
 */
internal fun editorBarWidth(): Float =
    ORIGIN_W + ORIGIN_GAP + (3 + 2 + DebugControl.entries.size) * ICON_ONLY_W + 2 * GROUP_RULE_W

/** The rule between groups, with its margins. */
internal const val GROUP_RULE_W = 9f

/**
 * The origin, where the program is assembled to: four hex digits under a small label, in a box
 * the height of the row's icons rather than a full text field's 64.
 */
@Composable
private fun OriginField(value: String, placeholder: String, onChange: (String) -> Unit) {
    val colors = MaterialTheme.colorScheme
    val label = stringResource(R.string.origin)
    val digits = TextStyle(fontFamily = FontFamily.Monospace, fontSize = 14.sp, color = colors.onSurface)
    BasicTextField(
        value = value,
        onValueChange = onChange,
        singleLine = true,
        textStyle = digits,
        cursorBrush = SolidColor(colors.primary),
        keyboardOptions = KeyboardOptions(
            capitalization = KeyboardCapitalization.Characters,
            autoCorrectEnabled = false,
            keyboardType = KeyboardType.Ascii,
        ),
        modifier = Modifier
            .width(ORIGIN_W.dp)
            .height(40.dp)
            .semantics { contentDescription = label },
        decorationBox = { inner ->
            Column(
                Modifier
                    .border(1.dp, colors.outline, RoundedCornerShape(6.dp))
                    .padding(horizontal = 8.dp, vertical = 2.dp),
            ) {
                Text(label, fontSize = 9.sp, color = colors.onSurfaceVariant, maxLines = 1)
                Box {
                    if (value.isEmpty()) Text(placeholder, style = digits.copy(color = colors.onSurfaceVariant))
                    inner()
                }
            }
        },
    )
}

/**
 * The editor's files: New, Save as, and every source already in the app's storage, so one can be
 * opened without a picker. They were a row of their own, under a row of their own for New and Save
 * as.
 */
@Composable
private fun FileMenu(
    sources: List<String>,
    canSaveAs: Boolean,
    onNew: () -> Unit,
    onSaveAs: () -> Unit,
    onOpen: (String) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    Box {
        IconOnlyButton(Icon.FILE_MENU, stringResource(R.string.files), { open = true })
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            DropdownMenuItem(text = { Text(stringResource(R.string.new_label)) }, onClick = {
                open = false
                onNew()
            })
            DropdownMenuItem(text = { Text(stringResource(R.string.save_as)) }, enabled = canSaveAs, onClick = {
                open = false
                onSaveAs()
            })
            if (sources.isNotEmpty()) HorizontalDivider()
            sources.forEach { file ->
                DropdownMenuItem(text = { Text(file.substringAfterLast('/')) }, onClick = {
                    open = false
                    onOpen(file)
                })
            }
        }
    }
}

/**
 * The registers, the flags and the top of the stack, as pills in the core's groups, with what the
 * last stop changed lit for a moment.
 */
@Composable
private fun RegistersPane(debug: Debug) {
    RegisterPills(debug.groups, debug.flash, Modifier.padding(top = 4.dp))
}

/**
 * What is wrong with the last build: one tappable row per problem, because "go to the mistake" is
 * the only thing anybody wants to do with one.
 */
@Composable
private fun ErrorsPane(out: Build?, onGo: (Build.Problem) -> Unit) {
    val colors = MaterialTheme.colorScheme
    when {
        out == null -> Text(
            "Compile to see any problems here.",
            fontSize = 12.sp,
            color = colors.onSurfaceVariant,
        )
        out.problems.isEmpty() -> Text(
            "No problems.",
            fontSize = 12.sp,
            color = colors.onSurfaceVariant,
        )
        else -> {
            out.problems.forEach { problem ->
                // A finger's height to tap: a row was about 23 dp.
                Box(
                    Modifier
                        .fillMaxWidth()
                        .heightIn(min = 48.dp)
                        .clickable { onGo(problem) }
                        .padding(vertical = 4.dp),
                    contentAlignment = Alignment.CenterStart,
                ) {
                    Text(
                        "${problem.line}:${problem.column + 1}  ${problem.message}",
                        color = if (problem.error) colors.error else colors.onSurfaceVariant,
                        fontFamily = FontFamily.Monospace,
                        fontSize = 11.sp,
                    )
                }
            }
            if (out.truncated > 0) {
                Text(
                    "… and ${out.truncated} more, not listed",
                    color = colors.error,
                    fontSize = 11.sp,
                )
            }
        }
    }
}

/** Where the bytes would go, on what machine, and whether that is anywhere useful. */
@Composable
private fun ReportPane(out: Build?) {
    val colors = MaterialTheme.colorScheme
    if (out == null) {
        Text(
            "Compile to see where this would land in the machine.",
            fontSize = 12.sp,
            color = colors.onSurfaceVariant,
        )
    } else {
        // The machine it was measured against, the origin, the entry and the size, in the one
        // line every editor shows.
        Text(out.summary, fontSize = 11.sp, color = colors.onSurfaceVariant)
        out.segments.forEach { segment ->
            Text(
                segment.note,
                color = if (segment.lands) colors.onSurfaceVariant else colors.error,
                fontFamily = FontFamily.Monospace,
                fontSize = 11.sp,
            )
        }
    }
}

/**
 * The editor's status bar: where the machine is on the left, in red when it stopped itself, and
 * what the editor last did on the right, in red when that failed.
 *
 * Two lines a side, always, so the bar keeps its height as the machine starts and stops. The
 * message has at most 45% of the width, so a long one cannot squeeze out why the machine stopped;
 * until there is one, where the machine is has all of it.
 */
@Composable
private fun StatusLine(debug: Debug, said: String?, failed: Boolean) {
    val colors = MaterialTheme.colorScheme
    Row(
        Modifier.fillMaxWidth().padding(vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        // Why it stopped or where it is, and — when no line is marked — why not, from Rust like
        // every other front end's.
        Text(
            debug.place,
            color = if (debug.stopped != null) colors.error else colors.onSurfaceVariant,
            fontSize = 11.sp,
            lineHeight = 14.sp,
            minLines = 2,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(0.55f),
        )
        said?.let {
            Text(
                it,
                color = if (failed) colors.error else colors.onSurfaceVariant,
                fontSize = 11.sp,
                lineHeight = 14.sp,
                minLines = 2,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                textAlign = TextAlign.End,
                modifier = Modifier.weight(0.45f),
            )
        }
    }
}

/** Where a source with no `ORG` of its own is assembled, from the assembler. */
private val ORIGIN: Int get() = Machine.editorStart.origin

/** What the template is called until it is saved under a name of its own, from Rust. */
internal val DEFAULT_NAME: String get() = Machine.editorStart.name

/** What an assembly source can be called, here and in the source strip, from the host. */
private val SOURCE_EXTENSIONS: Set<String> get() = Machine.editorStart.extensions

/** What a new buffer holds: the agent's template, from Rust, as the desktop's would be. */
internal val TEMPLATE: String get() = Machine.editorStart.template
