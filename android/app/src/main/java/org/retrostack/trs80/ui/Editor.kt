package org.retrostack.trs80.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.delay
import org.json.JSONObject
import org.retrostack.trs80.Debug
import org.retrostack.trs80.Machine
import org.retrostack.trs80.Status
import java.io.File

/**
 * What the editor keeps while it is closed.
 *
 * Held by the activity rather than inside the sheet, which is composed from nothing every time
 * it opens: a source typed, compiled and stopped at a breakpoint would otherwise be gone the
 * moment the sheet was closed to watch the program run. The breakpoints are not here — they are
 * lines kept in Rust, beside the machine, and they outlive the sheet on their own.
 */
@Stable
class EditorState {
    var name by mutableStateOf("src/program.asm")
    var report by mutableStateOf<Build?>(null)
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

    /** Which of the report, the memory browser and the watch list is showing. */
    var pane by mutableStateOf(Pane.REPORT)

    /** The memory browser's page, cursor and fields. */
    val memory = MemoryState()
}

/**
 * The assembly editor, and the debugger in it.
 *
 * Three buttons, not one with tick boxes: what to do with the program is a decision made at the
 * moment of pressing, and a mode you have to check first is a mode you get wrong. **Compile**
 * alone changes nothing in the machine, which is what makes it the button you lean on while
 * fixing errors. **Load** puts it in and stops at the entry, which is where debugging starts.
 *
 * Everything it reports comes from Rust — which button was pressed, where a tap on a line lands,
 * whether the marks can be trusted and why the machine stopped are all decisions, and they are
 * made once there rather than here and again in Swift.
 */
@Composable
fun EditorSheet(machine: Machine, state: EditorState, status: Status) {
    val colors = MaterialTheme.colorScheme
    var view by remember { mutableStateOf<CodeEditText?>(null) }
    val sources = remember(machine) { sourcesIn(machine.root) }
    var debug by remember { mutableStateOf(Debug()) }
    // Moved on by anything here that changes what the readout would say, so it is read again.
    var asked by remember { mutableIntStateOf(0) }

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
        onDispose { view?.let { state.text = it.source() } }
    }

    fun say(text: String, wrong: Boolean = false) {
        state.note = text
        state.failed = wrong
    }

    fun build(inject: Boolean, run: Boolean) {
        val editor = view ?: return
        val out = Build.of(machine.assemble(editor.source(), ORIGIN, inject, run))
        state.report = out
        asked++
        val at = out.started?.let { it.toString(16).uppercase().padStart(4, '0') }
        when {
            !out.ok -> {
                say("${out.errors} error${if (out.errors == 1) "" else "s"}", wrong = true)
                // Straight to the first, which is where you were going anyway.
                out.problems.firstOrNull()?.let { editor.goTo(it.line, it.column, it.length) }
            }
            out.refused != null -> say("not loaded: ${out.refused}", wrong = true)
            out.wrote != null && !run -> say(
                if (at != null) "loaded ${out.wrote} bytes, stopped at $at - step or continue"
                else "loaded ${out.wrote} bytes - no END directive, so nowhere to stop",
            )
            out.wrote != null -> say(
                "loaded ${out.wrote} bytes" + (at?.let { ", running at $it" } ?: ""),
            )
            else -> say("assembled ${out.bytes} bytes - ${out.where}")
        }
    }

    Column(
        Modifier
            .fillMaxWidth()
            // Scrolls as a whole, so what is below the source — the registers, the report — can
            // be reached on a screen too short for all of it. The source scrolls itself: a drag
            // that starts on the text moves the text, and one anywhere else moves the sheet.
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 8.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Assembler", style = MaterialTheme.typography.titleMedium)
            Spacer(Modifier.weight(1f))
            OutlinedButton(enabled = state.unsaved, onClick = {
                if (view?.let { machine.writeSource(state.name, it.source()) } == true) {
                    state.unsaved = false
                    say("saved ${state.name}")
                } else {
                    say("${state.name} was not saved", wrong = true)
                }
            }) { Text("Save") }
        }

        Row(
            Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState())
                .padding(vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            // Nothing to assemble in an empty buffer.
            val ready = !state.blank
            Button(enabled = ready, onClick = { build(inject = false, run = false) }) {
                Text("Compile")
            }
            Button(enabled = ready, onClick = { build(inject = true, run = false) }) {
                Text("Load")
            }
            Button(enabled = ready, onClick = { build(inject = true, run = true) }) {
                Text("Compile & run")
            }
        }

        DebugStrip(machine, debug, onShowPc = { debug.line?.let { view?.showLine(it) } })

        // The sources already in the app's storage, so a file can be opened without a picker.
        if (sources.isNotEmpty()) {
            Row(
                Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                sources.forEach { file ->
                    TextButton(onClick = {
                        machine.readSource(file)?.let {
                            view?.setSource(it)
                            // Set here, because `setSource` does not report an edit.
                            state.blank = it.isBlank()
                            state.unsaved = false
                            // A different document: its line 40 is not the last one's.
                            machine.edited(newDocument = true)
                            asked++
                            state.name = file
                            state.report = null
                            say("opened $file")
                        }
                    }) { Text(file.substringAfterLast('/'), fontSize = 12.sp) }
                }
            }
        }

        val dark = isSystemInDarkTheme()
        AndroidView(
            factory = { context ->
                CodeEditText(context).also {
                    it.paint(
                        colors.onSurface.toArgb(),
                        colors.onSurfaceVariant.toArgb(),
                        colors.error.toArgb(),
                    )
                    // Colouring comes from the assembler, so the editor cannot disagree with
                    // the compiler about what a word is — see `syntax.rs`.
                    it.classify = machine::highlight
                    it.palette = Machine.syntaxPalette(dark)
                    it.setSource(state.text)
                    // An edit makes the map stale — its line numbers may no longer describe the
                    // buffer — which only this side can see happen.
                    it.onEdited = {
                        machine.edited(newDocument = false)
                        if (debug.live) asked++
                        state.unsaved = true
                        state.blank = it.isBlank()
                    }
                    it.onGutterTap = { line ->
                        machine.toggleBreak(line)
                        asked++
                    }
                    view = it
                }
            },
            update = {
                it.breaks = debug.breaks.toSet()
                it.live = debug.live
                it.current = debug.line
            },
            modifier = Modifier.fillMaxWidth().height(260.dp),
        )

        // Said in words, because a hollow dot does not explain itself.
        if (debug.breaks.isNotEmpty() && debug.note.isNotEmpty()) {
            Text(
                "breakpoints: ${debug.note}",
                color = colors.error,
                fontSize = 11.sp,
                modifier = Modifier.padding(top = 4.dp),
            )
        }

        // The registers, the flags and the top of the stack, as the core renders them for every
        // front end. They wrap at the spaces between fields, which on a phone is what lays them
        // out in rows.
        Text(
            debug.registers,
            fontFamily = FontFamily.Monospace,
            fontSize = 10.sp,
            // Set with the size: the theme's body line height is 24 sp, which at 10 sp leaves
            // every wrapped row of registers a blank row apart.
            lineHeight = 13.sp,
            color = colors.onSurfaceVariant,
            modifier = Modifier.padding(top = 4.dp),
        )

        state.note?.let {
            Text(
                it,
                color = if (state.failed) colors.error else colors.onSurfaceVariant,
                fontSize = 12.sp,
                modifier = Modifier.padding(top = 6.dp),
            )
        }

        PaneTabs(state.pane) { state.pane = it }
        when (state.pane) {
            Pane.MEMORY -> MemoryPane(machine, state.memory, debug)
            Pane.WATCH -> WatchPane(machine, state.memory, debug) { asked++ }
            Pane.REPORT -> state.report?.let { out ->
                Column(
                    Modifier
                        .fillMaxWidth()
                        .heightIn(max = 180.dp)
                        .verticalScroll(rememberScrollState()),
                ) {
                    // Where the bytes would go, and whether that is anywhere useful.
                    out.segments.forEach { segment ->
                        Text(
                            segment.note,
                            color = if (segment.lands) colors.onSurfaceVariant else colors.error,
                            fontFamily = FontFamily.Monospace,
                            fontSize = 11.sp,
                        )
                    }
                    // One tappable row per problem, because "go to the mistake" is the only thing
                    // anybody wants to do with one.
                    out.problems.forEach { problem ->
                        Text(
                            "${problem.line}:${problem.column + 1}  ${problem.message}",
                            color = if (problem.error) colors.error else colors.onSurfaceVariant,
                            fontFamily = FontFamily.Monospace,
                            fontSize = 11.sp,
                            modifier = Modifier
                                .fillMaxWidth()
                                .clickable {
                                    view?.goTo(problem.line, problem.column, problem.length)
                                }
                                .padding(vertical = 4.dp),
                        )
                    }
                    if (out.truncated > 0) {
                        Text(
                            "... and ${out.truncated} more, not listed",
                            color = colors.error,
                            fontSize = 11.sp,
                        )
                    }
                }
            }
        }
    }
}

/**
 * Continue, pause, step, step over, and why the machine is where it is.
 *
 * The same five the desktop's editor has, drawn the way this app draws its toolbar. Continue
 * goes through Resume, which steps off a breakpoint the machine is sitting on — so it makes
 * progress even when the stop was on the very instruction it is at.
 *
 * Each is greyed while it could do nothing useful. Step and Over wait for a stopped machine:
 * stepping a running one stops it wherever it happens to be, which is Pause's job. Show PC waits
 * for a line, and the sentence under the buttons says why there is none.
 */
@Composable
private fun DebugStrip(machine: Machine, debug: Debug, onShowPc: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Row(verticalAlignment = Alignment.CenterVertically) {
        IconButton(Icon.PLAY, "Continue", { machine.resume() }, enabled = debug.paused)
        IconButton(Icon.PAUSE, "Pause", { machine.pause() }, enabled = !debug.paused)
        IconButton(Icon.STEP, "Step", { machine.step() }, enabled = debug.paused)
        IconButton(Icon.OVER, "Over", { machine.stepOver() }, enabled = debug.paused)
        IconButton(Icon.AT_PC, "Show PC", onShowPc, enabled = debug.line != null)
    }
    // Why it stopped or where it is, and — when no line is marked — why not, from Rust like
    // every other front end's. A row of its own under the buttons, which left it a narrow
    // column beside them that cut the reason off.
    Text(
        debug.place,
        color = if (debug.stopped != null) colors.error else colors.onSurfaceVariant,
        fontSize = 11.sp,
        lineHeight = 14.sp,
        maxLines = 3,
        modifier = Modifier.fillMaxWidth(),
    )
}

/** What one assembly came back as. */
data class Build(
    val ok: Boolean,
    val bytes: Int,
    val where: String,
    val problems: List<Problem>,
    val segments: List<Segment>,
    val truncated: Int,
    val wrote: Int?,
    val started: Int?,
    val refused: String?,
) {
    val errors: Int get() = problems.count { it.error }

    data class Problem(
        val line: Int,
        val column: Int,
        val length: Int,
        val message: String,
        val error: Boolean,
    )

    data class Segment(val note: String, val lands: Boolean)

    companion object {
        fun of(json: String): Build {
            val top = runCatching { JSONObject(json) }.getOrDefault(JSONObject())
            val r = top.optJSONObject("report") ?: JSONObject()
            val problems = r.optJSONArray("problems")
            val segments = r.optJSONArray("segments")
            val loaded = top.optJSONObject("loaded")
            return Build(
                ok = r.optBoolean("ok"),
                bytes = r.optInt("bytes"),
                where = (0 until (segments?.length() ?: 0))
                    .firstNotNullOfOrNull { segments?.getJSONObject(it)?.optString("note") }
                    ?: "nothing to load",
                problems = (0 until (problems?.length() ?: 0)).map { i ->
                    val p = problems!!.getJSONObject(i)
                    Problem(
                        line = p.optInt("line", 1),
                        // `col` is null where the assembler could not place the problem —
                        // which is a real answer, not a gap. Column 0 then means the line.
                        column = if (p.isNull("col")) 0 else p.optInt("col"),
                        length = p.optInt("len"),
                        message = p.optString("message"),
                        error = p.optString("severity") == "error",
                    )
                },
                segments = (0 until (segments?.length() ?: 0)).map { i ->
                    val s = segments!!.getJSONObject(i)
                    Segment(s.optString("note"), s.optBoolean("lands"))
                },
                truncated = r.optInt("truncated"),
                wrote = loaded?.optInt("wrote"),
                started = loaded?.let { if (it.isNull("started")) null else it.optInt("started") },
                refused = if (top.isNull("refused")) null else top.optString("refused"),
            )
        }
    }
}

/** Where a source with no `ORG` of its own is assembled. */
private const val ORIGIN = 0x7D00

private val TEMPLATE = """
	ORG	7D00h

START:	RET

	END	START
""".trimIndent()

/** The assembly already in the app's storage, so a file can be opened without a picker. */
private fun sourcesIn(root: File): List<String> =
    listOf("src", "media").flatMap { dir ->
        File(root, dir).listFiles().orEmpty()
            .filter { it.isFile && it.extension.lowercase() in setOf("asm", "z80", "s", "mac") }
            .map { "$dir/${it.name}" }
    }.sorted()
