package org.retrostack.trs80.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.retrostack.trs80.Debug
import org.retrostack.trs80.Machine
import androidx.compose.ui.res.stringResource
import org.retrostack.trs80.R

/**
 * The memory browser and the watch list, in the editor below the source.
 *
 * Draws what Rust decides and decides nothing: the paging, the character column, every reading of
 * the cursor's bytes and the search are all `trs80-agent`'s `browse`, so this and every other
 * front end show the same bytes the same way. Everything here is layout and wiring.
 *
 * Read-only, like the engine it draws.
 */

/** Bytes a row. Eight fit a phone held upright, with the characters beside them. */
const val BROWSER_WIDTH = 8

/** Rows a page. */
const val BROWSER_ROWS = 8

/**
 * Which of the panel's six things is showing. Errors comes second, beside the registers, because
 * a build that fails turns the panel to it.
 */
enum class Pane { SCREEN, REGISTERS, ERRORS, REPORT, MEMORY, WATCH, CHAT }

/** What the browser remembers between openings of the editor. */
@Stable
class MemoryState {
    /** The first address on the page. */
    var at by mutableIntStateOf(0x3C00)

    /** The address field as typed, left alone when it does not parse. */
    var atText by mutableStateOf("3C00")

    /** The byte whose readings are shown: tapped in the grid, or the top of the page. */
    var cursor by mutableIntStateOf(0x3C00)
    var needle by mutableStateOf("")
    var found by mutableStateOf<String?>(null)
    var watchLo by mutableStateOf("")
    var watchHi by mutableStateOf("")

    /** Turn to the page holding [addr], with the cursor on it. */
    fun go(addr: Int) {
        val a = addr and 0xFFFF
        at = a and (BROWSER_WIDTH - 1).inv()
        atText = hex4(at)
        cursor = a
    }
}

/**
 * The tabs over the panel, and the chevron that folds the panel down to them.
 *
 * The tabs scroll sideways where the six do not fit, and the chevron stays put at the end. A tab
 * pressed while the panel is folded opens it on that tab. With [onGear], the chat's gear sits
 * beside the chevron.
 */
/**
 * One tab: the one showing is in the theme's colour, heavier and underlined, so it is told apart
 * without the colour, and a screen reader hears it as a tab and whether it is selected. The
 * editor panel's tabs and the media sheet's share it.
 */
@Composable
internal fun Tab(name: String, selected: Boolean, onClick: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    val ink = if (selected) colors.primary else colors.onSurfaceVariant
    Box(
        Modifier
            .heightIn(min = 48.dp)
            .selectable(selected = selected, role = Role.Tab, onClick = onClick)
            .drawBehind {
                if (selected) {
                    val y = size.height - 4.dp.toPx()
                    drawLine(ink, Offset(8.dp.toPx(), y), Offset(size.width - 8.dp.toPx(), y), 2.dp.toPx())
                }
            }
            .padding(horizontal = 12.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(name, color = ink, fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal)
    }
}

@Composable
fun PaneTabs(
    pane: Pane,
    open: Boolean,
    onPane: (Pane) -> Unit,
    onFold: () -> Unit,
    onGear: (() -> Unit)? = null,
) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Row(
            Modifier.weight(1f).horizontalScroll(rememberScrollState()).selectableGroup(),
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            for ((p, name) in listOf(
                // The machine's own screen, so what a program prints can be watched while it is
                // stepped through: the editor covers the main one.
                Pane.SCREEN to "Screen",
                Pane.REGISTERS to "Registers",
                Pane.ERRORS to "Errors",
                Pane.REPORT to "Report",
                Pane.MEMORY to "Memory",
                Pane.WATCH to "Watch",
                Pane.CHAT to "Chat",
            )) {
                Tab(name, selected = p == pane) { onPane(p) }
            }
        }
        onGear?.let { EndButton(Icon.GEAR, "Chat settings", it) }
        EndButton(
            if (open) Icon.CHEVRON_DOWN else Icon.CHEVRON_UP,
            if (open) "Hide the panel" else "Show the panel",
            onFold,
        )
    }
}

/** A drawn button at the end of the tab row: the fold, and the chat's gear. */
@Composable
private fun EndButton(icon: Icon, label: String, onClick: () -> Unit) {
    val ink = MaterialTheme.colorScheme.onSurfaceVariant
    Box(
        Modifier
            .size(48.dp)
            .clip(RoundedCornerShape(8.dp))
            .clickable(role = Role.Button, onClick = onClick)
            .semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        Canvas(Modifier.size(24.dp)) {
            drawIcon(icon, Rect(0f, 0f, size.width, size.height), ink)
        }
    }
}

/**
 * A page of memory, the cursor's readings, and Find.
 *
 * Read again whenever the page or the cursor moves and whenever [debug] changes — a stop, a
 * step — which is when the bytes a person is looking at are likely to have changed.
 */
@Composable
fun MemoryPane(machine: Machine, memory: MemoryState, debug: Debug) {
    val colors = MaterialTheme.colorScheme
    val page = remember(memory.at, memory.cursor, debug) {
        machine.memory(memory.at, BROWSER_ROWS, BROWSER_WIDTH, memory.cursor)
    }
    // Room enough to tap one byte and not its neighbour: it was about 18 by 16.
    val mono = Modifier.padding(horizontal = 5.dp, vertical = 8.dp)

    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        OutlinedTextField(
            value = memory.atText,
            onValueChange = { typed ->
                memory.atText = hexOnly(typed)
                memory.atText.toIntOrNull(16)?.let {
                    memory.at = it
                    memory.cursor = it
                }
            },
            label = { Text(stringResource(R.string.at)) },
            singleLine = true,
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Characters),
            modifier = Modifier.width(96.dp),
        )
        // Named, or a screen reader says "less than" and "greater than".
        val previousName = stringResource(R.string.previous_page)
        val nextName = stringResource(R.string.next_page)
        TextButton(
            onClick = { memory.go(memory.at - BROWSER_WIDTH * BROWSER_ROWS) },
            modifier = Modifier.semantics { contentDescription = previousName },
        ) { Text("<") }
        TextButton(
            onClick = { memory.go(memory.at + BROWSER_WIDTH * BROWSER_ROWS) },
            modifier = Modifier.semantics { contentDescription = nextName },
        ) { Text(">") }
        // The three places anybody debugging actually wants to look.
        TextButton(onClick = { memory.go(debug.pc) }) { Text("PC") }
        TextButton(onClick = { memory.go(debug.sp) }) { Text("SP") }
        TextButton(onClick = { memory.go(debug.hl) }) { Text("HL") }
    }

    page.rows.forEach { row ->
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                hex4(row.addr),
                fontFamily = FontFamily.Monospace,
                fontSize = 12.sp,
                color = colors.onSurfaceVariant,
            )
            Spacer(Modifier.width(6.dp))
            row.bytes.forEachIndexed { i, byte ->
                val addr = (row.addr + i) and 0xFFFF
                Text(
                    byte.toString(16).uppercase().padStart(2, '0'),
                    fontFamily = FontFamily.Monospace,
                    fontSize = 12.sp,
                    color = if (addr == memory.cursor) colors.onPrimary else colors.onSurface,
                    modifier = Modifier
                        .background(if (addr == memory.cursor) colors.primary else Color.Transparent)
                        // Tapping a byte makes it the cursor: how its readings are asked for.
                        .clickable { memory.cursor = addr }
                        .then(mono),
                )
            }
            Spacer(Modifier.width(6.dp))
            // The machine's own characters, so a graphics byte is a shape rather than a dot.
            Text(
                row.text,
                fontFamily = FontFamily.Monospace,
                fontSize = 12.sp,
                color = colors.onSurfaceVariant,
            )
        }
    }

    // Every reading at once — unsigned, signed, binary, both byte orders — rather than behind a
    // radix switch, which is a mode that has to be checked before a number can be read.
    Text(
        page.values,
        fontFamily = FontFamily.Monospace,
        fontSize = 10.sp,
        lineHeight = 13.sp,
        modifier = Modifier.padding(top = 4.dp),
    )
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(
            "as an address: ${page.pointsAt}",
            fontSize = 11.sp,
            color = colors.onSurfaceVariant,
            modifier = Modifier.weight(1f),
        )
        TextButton(onClick = { memory.go(page.word) }) { Text(stringResource(R.string.follow)) }
    }

    Row(verticalAlignment = Alignment.CenterVertically) {
        OutlinedTextField(
            value = memory.needle,
            onValueChange = { memory.needle = it },
            label = { Text(stringResource(R.string.find_3e_05_score_or_7d00)) },
            singleLine = true,
            modifier = Modifier.weight(1f),
        )
        Spacer(Modifier.width(6.dp))
        // Greyed until there is something to look for. What is typed is still only read on
        // pressing, so a needle that does not parse gets a sentence rather than a silent grey.
        Button(enabled = memory.needle.isNotBlank(), onClick = {
            machine.find(memory.needle, (memory.cursor + 1) and 0xFFFF).fold(
                onSuccess = { hit ->
                    if (hit == null) {
                        memory.found = "not found anywhere"
                    } else {
                        memory.go(hit)
                        memory.found = "found at ${hex4(hit)}"
                    }
                },
                onFailure = { memory.found = it.message ?: "that cannot be looked for" },
            )
        }) { Text(stringResource(R.string.next)) }
    }
    memory.found?.let { Text(it, fontSize = 11.sp, color = colors.onSurfaceVariant) }
}

/**
 * The watched ranges, and a way to add one.
 *
 * Two things are said here rather than left to be discovered: a watch stops the machine on the
 * instruction *after* the access, because it is noticed once the access has happened; and watches
 * are part of a saved state while breakpoints are not, so loading a state replaces them.
 */
@Composable
fun WatchPane(machine: Machine, memory: MemoryState, debug: Debug, onChanged: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    if (debug.watches.isEmpty()) {
        Text(stringResource(R.string.nothing_is_watched), fontSize = 12.sp, color = colors.onSurfaceVariant)
    }
    debug.watches.forEach { w ->
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                "${hex4(w.lo)}-${hex4(w.hi)}  ${if (w.write) "writes" else "reads"}",
                fontFamily = FontFamily.Monospace,
                fontSize = 12.sp,
                modifier = Modifier.weight(1f),
            )
            TextButton(onClick = {
                machine.watch(w.lo, w.hi, w.write, on = false)
                onChanged()
            }) { Text(stringResource(R.string.remove)) }
        }
    }

    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        OutlinedTextField(
            value = memory.watchLo,
            onValueChange = { memory.watchLo = hexOnly(it) },
            label = { Text(stringResource(R.string.from)) },
            singleLine = true,
            modifier = Modifier.weight(1f),
        )
        OutlinedTextField(
            value = memory.watchHi,
            onValueChange = { memory.watchHi = hexOnly(it) },
            // One address is the common case, so an empty "to" means just "from".
            label = { Text(stringResource(R.string.to_blank_for_one)) },
            singleLine = true,
            modifier = Modifier.weight(1f),
        )
    }
    val lo = memory.watchLo.toIntOrNull(16)
    val hi = memory.watchHi.toIntOrNull(16) ?: lo
    // Not a range already watched the same way: the machine would hold two copies, and the one
    // Remove beside them takes both. Low to high, as the machine stores it.
    fun fresh(write: Boolean): Boolean =
        lo != null && hi != null &&
            Debug.Watch(minOf(lo, hi), maxOf(lo, hi), write) !in debug.watches
    Row(
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        modifier = Modifier.padding(top = 4.dp),
    ) {
        Button(enabled = fresh(write = true), onClick = {
            machine.watch(lo!!, hi!!, write = true, on = true)
            onChanged()
        }) { Text(stringResource(R.string.watch_writes)) }
        Button(enabled = fresh(write = false), onClick = {
            machine.watch(lo!!, hi!!, write = false, on = true)
            onChanged()
        }) { Text(stringResource(R.string.watch_reads)) }
    }
    Text(
        "It stops on the instruction after the one that touched the range. Watches are part of " +
            "a saved state, so loading one (Load, on the toolbar) replaces them; breakpoints are " +
                "not, and stay.",
        fontSize = 11.sp,
        lineHeight = 14.sp,
        color = colors.onSurfaceVariant,
        modifier = Modifier.padding(top = 6.dp),
    )
}

/** Four hex digits, the way every address here is written. */
fun hex4(v: Int): String = (v and 0xFFFF).toString(16).uppercase().padStart(4, '0')

/**
 * What an address field keeps of what was typed: up to four hex digits, in capitals. A pasted
 * `0x7D00` keeps its digits: filtered as it came, its `0` stayed and it kept `07D0`. The other
 * markers, `$`, `&H` and a trailing `h`, are not hex digits, so filtering drops them.
 */
internal fun hexOnly(typed: String): String {
    val t = typed.trim()
    val bare = if (t.startsWith("0x", ignoreCase = true)) t.substring(2) else t
    return bare.filter { it.isDigit() || it.uppercaseChar() in 'A'..'F' }.take(4).uppercase()
}
