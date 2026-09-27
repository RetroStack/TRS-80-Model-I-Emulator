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
import androidx.compose.runtime.getValue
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
import org.json.JSONObject
import org.retrostack.trs80.Machine
import java.io.File

/**
 * The assembly editor.
 *
 * Two buttons, not one with a tick box: whether to run it is a decision made at the moment
 * of pressing, and a mode you have to check first is a mode you get wrong. **Compile** alone
 * changes nothing in the machine, which is what makes it the button you lean on while fixing
 * errors.
 *
 * Everything it reports comes from one call — `Machine.assemble` — because *which button was
 * pressed* is a decision and it belongs in Rust: Compile must write nothing, and Compile &
 * run must refuse a program that would not all arrive rather than half-loading it and hanging
 * the machine.
 */
@Composable
fun EditorSheet(machine: Machine) {
    val colors = MaterialTheme.colorScheme
    var view by remember { mutableStateOf<CodeEditText?>(null) }
    var name by remember { mutableStateOf("src/program.asm") }
    var report by remember { mutableStateOf<Build?>(null) }
    var note by remember { mutableStateOf<String?>(null) }
    var failed by remember { mutableStateOf(false) }
    val sources = remember(machine) { sourcesIn(machine.root) }

    fun say(text: String, wrong: Boolean = false) {
        note = text
        failed = wrong
    }

    fun build(inject: Boolean, run: Boolean) {
        val editor = view ?: return
        val out = Build.of(machine.assemble(editor.source(), ORIGIN, inject, run))
        report = out
        when {
            !out.ok -> {
                say("${out.errors} error${if (out.errors == 1) "" else "s"}", wrong = true)
                // Straight to the first, which is where you were going anyway.
                out.problems.firstOrNull()?.let { editor.goTo(it.line, it.column, it.length) }
            }
            out.refused != null -> say("not loaded: ${out.refused}", wrong = true)
            out.wrote != null -> say("loaded ${out.wrote} bytes" + (out.started?.let {
                ", running at ${it.toString(16).uppercase().padStart(4, '0')}"
            } ?: ""))
            else -> say("assembled ${out.bytes} bytes - ${out.where}")
        }
    }

    Column(
        Modifier
            .fillMaxWidth()
            .heightIn(max = 560.dp)
            .padding(horizontal = 16.dp, vertical = 8.dp),
    ) {
        Text("Assembler", style = MaterialTheme.typography.titleMedium)

        Row(
            Modifier.fillMaxWidth().padding(vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Button(onClick = { build(inject = false, run = false) }) { Text("Compile") }
            Button(onClick = { build(inject = true, run = true) }) { Text("Compile & run") }
            Spacer(Modifier.weight(1f))
            OutlinedButton(onClick = {
                view?.let { machine.writeSource(name, it.source()) }
                say("saved $name")
            }) { Text("Save") }
        }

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
                            name = file
                            report = null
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
                    it.paint(colors.onSurface.toArgb(), colors.onSurfaceVariant.toArgb())
                    // Colouring comes from the assembler, so the editor cannot disagree with
                    // the compiler about what a word is — see `syntax.rs`.
                    it.classify = machine::highlight
                    it.palette = Machine.syntaxPalette(dark)
                    it.setSource(TEMPLATE)
                    view = it
                }
            },
            modifier = Modifier.fillMaxWidth().height(260.dp),
        )

        note?.let {
            Text(
                it,
                color = if (failed) colors.error else colors.onSurfaceVariant,
                fontSize = 12.sp,
                modifier = Modifier.padding(top = 6.dp),
            )
        }

        report?.let { out ->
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

/** What one assembly came back as. */
private data class Build(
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
