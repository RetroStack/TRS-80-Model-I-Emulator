package org.retrostack.trs80.ui

import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import kotlinx.coroutines.delay
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.io.File
import org.json.JSONObject
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import org.retrostack.trs80.Machine
import org.retrostack.trs80.MediaKind
import java.util.Locale
import androidx.compose.ui.res.stringResource
import org.retrostack.trs80.R
import org.retrostack.trs80.text

/**
 * The sheets: settings, media, and the debugger.
 *
 * All three are bottom sheets rather than screens, for one reason that matters more on a
 * phone than anywhere else: the machine is still running behind them, and a full screen
 * would hide the one thing the person is trying to change something *about*. Putting a
 * disk in and watching the drive light come on is the whole interaction.
 */

/** A heading, spelled once. */
@Composable
internal fun Heading(text: String) {
    Text(
        text,
        style = MaterialTheme.typography.titleSmall,
        fontWeight = FontWeight.SemiBold,
        // A heading to TalkBack too, so a long sheet can be moved through by its sections.
        modifier = Modifier.padding(top = 12.dp, bottom = 4.dp).semantics { heading() },
    )
}

/** A switch with a label and a sentence under it. */
@Composable
internal fun Toggle(
    label: String,
    why: String,
    checked: Boolean,
    modifier: Modifier = Modifier,
    onChange: (Boolean) -> Unit,
) {
    // One switch with its words, and one stop for a screen reader: the row and the switch were
    // two, and the switch's had no label.
    Row(
        modifier
            .fillMaxWidth()
            .toggleable(value = checked, role = Role.Switch, onValueChange = onChange)
            .padding(vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(label)
            Text(
                why,
                fontSize = 11.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Switch(checked = checked, onCheckedChange = null)
    }
}

/**
 * The failure to show inside a sheet: one raised since it opened, [before] being the message
 * there was then. Every result goes to the one status line, which every sheet covers, so
 * Apply refused, a title that would not load or an eject that could not write back used to
 * leave the sheet open and say nothing anyone could see.
 */
internal fun failureSince(message: Machine.Message?, before: Machine.Message?): Machine.Message? =
    message?.takeIf { it.failed && it != before }

/** A failure raised while a sheet is open, shown at its top. */
@Composable
fun SheetFailure(message: Machine.Message?, before: Machine.Message?) {
    val failure = failureSince(message, before) ?: return
    Text(
        failure.text,
        color = MaterialTheme.colorScheme.error,
        style = MaterialTheme.typography.bodySmall,
        modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
    )
}

/**
 * The recorder, on deck 0 as the desktop's is: Record, then Stop, then Save into the library.
 * What CSAVE wrote went nowhere on a phone, though both bridges could record.
 */
@Composable
internal fun RecordingRow(
    cassette: JSONObject?,
    onRecord: () -> Unit,
    onStop: () -> Unit,
    onSave: (String) -> Unit,
) {
    val recording = cassette != null && !cassette.isNull("recording")
    val unsaved = cassette?.optBoolean("unsavedTake") ?: false
    val offered = cassette?.optString("takeName").orEmpty().ifEmpty { "recording.cas" }
    var typed by remember { mutableStateOf("") }
    var asking by remember { mutableStateOf(false) }
    val colors = MaterialTheme.colorScheme
    Column(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(stringResource(R.string.record), style = Mono, modifier = Modifier.width(64.dp))
            Text(
                cassette?.optString("recordingLine").orEmpty(),
                Modifier.weight(1f),
                fontSize = 12.sp,
                color = colors.onSurfaceVariant,
            )
            if (recording) {
                OutlinedButton(onClick = onStop) { Text(stringResource(R.string.stop)) }
            } else {
                OutlinedButton(onClick = {
                    if (recordAsks(unsaved, recording)) asking = true else onRecord()
                }) { Text(stringResource(R.string.record)) }
            }
        }
        if (unsaved && !recording) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                OutlinedTextField(
                    value = typed,
                    onValueChange = { typed = it },
                    placeholder = { Text(offered) },
                    singleLine = true,
                    modifier = Modifier.weight(1f),
                )
                Spacer(Modifier.width(8.dp))
                val file = takeFile(typed, offered)
                Button(enabled = file != null, onClick = {
                    file?.let(onSave)
                    typed = ""
                }) { Text(stringResource(R.string.save)) }
            }
        }
    }
    if (asking) {
        AlertDialog(
            onDismissRequest = { asking = false },
            text = { Text(stringResource(R.string.record_again_the_take_that_was_not_saved_is_thro)) },
            confirmButton = {
                TextButton(onClick = {
                    asking = false
                    onRecord()
                }) { Text(stringResource(R.string.record), color = colors.error) }
            },
            dismissButton = { TextButton(onClick = { asking = false }) { Text(stringResource(R.string.cancel)) } },
        )
    }
}

/**
 * What the printer printed, with the printer set to capture: the end of it, how much, and
 * Clear. The phone could set the printer to capture and showed nothing, so LPRINT went
 * nowhere anyone could read.
 */
@Composable
internal fun PrinterRow(printout: JSONObject?, text: () -> String, onClear: () -> Unit) {
    if (printout == null || !printout.optBoolean("capturing")) return
    val held = printout.optLong("held")
    val dropped = printout.optLong("dropped")
    // Read again only when the count moves, not every time the sheet redraws.
    val shown = remember(held, dropped) { text() }
    Heading(stringResource(R.string.printer))
    Text(
        printout.optString("line"),
        fontSize = 12.sp,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    if (shown.isNotEmpty()) {
        Text(
            shown,
            style = Mono,
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(max = 180.dp)
                .verticalScroll(rememberScrollState()),
        )
    }
    OutlinedButton(enabled = held > 0, onClick = onClear) { Text(stringResource(R.string.clear)) }
}

/** Which of the media sheet's two tabs is showing. */
enum class MediaTab { LIBRARY, STORE }

/** The two tabs, in the editor panel's style: the one showing is in the theme's colour. */
@Composable
internal fun MediaTabs(tab: MediaTab, onTab: (MediaTab) -> Unit) {
    Row(Modifier.selectableGroup(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        for ((t, name) in listOf(MediaTab.LIBRARY to "Library", MediaTab.STORE to "RetroStore")) {
            Tab(name, selected = t == tab) { onTab(t) }
        }
    }
}

@Composable
internal fun Slot(
    title: String,
    holding: String?,
    extra: String?,
    onEject: () -> Unit,
    actions: List<Pair<String, () -> Unit>> = emptyList(),
) {
    Row(
        Modifier.fillMaxWidth().padding(vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(title, style = Mono, modifier = Modifier.width(64.dp))
        Column(Modifier.weight(1f)) {
            Text(
                holding ?: "empty",
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                color = if (holding == null) MaterialTheme.colorScheme.onSurfaceVariant
                else MaterialTheme.colorScheme.onSurface,
            )
            if (extra != null) {
                Text(extra, fontSize = 11.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        for ((caption, act) in actions) {
            TextButton(onClick = act) { Text(caption) }
        }
        if (holding != null) {
            OutlinedButton(onClick = onEject) { Text(stringResource(R.string.eject)) }
        }
    }
}

/**
 * One file, with the button that does the right thing with it.
 *
 * The extension decides. A `.dsk` goes in a drive, a `.cas` in a deck, a `.cmd` straight
 * into memory — and the button says which, rather than offering one "Load" that behaves
 * differently depending on something the person cannot see.
 */
@Composable
internal fun LibraryRow(
    file: File,
    diskChoice: Choice?,
    tapeChoice: Choice?,
    onShare: () -> Unit,
    onExport: () -> Unit,
    onDelete: () -> Unit,
    onRename: () -> Unit,
    onLoad: (Action, Int) -> Unit,
) {
    var menu by remember { mutableStateOf(false) }
    var choosing by remember { mutableStateOf(false) }
    // The host's table, which says what the desktop and the agent say about the same file.
    val media = MediaKind.of(Machine.media, file.name)
    val action = when (media?.kind) {
        "disk" -> Action.DISK
        "tape" -> Action.TAPE
        "program" -> Action.PROGRAM
        else -> null
    }
    Row(
        Modifier.fillMaxWidth().padding(vertical = 3.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(file.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                listOfNotNull(human(file.length()), media?.hint).joinToString(" · "),
                fontSize = 11.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        val button = media?.button
        // A disk or a tape goes where the bridge says a tap puts it, the first empty slot, and
        // the others are a menu away: it went into drive 0 or deck 0, whatever was there.
        val choice = when (action) {
            Action.DISK -> diskChoice
            Action.TAPE -> tapeChoice
            else -> null
        }
        if (action != null && choice != null) {
            Button(onClick = { onLoad(action, choice.into) }) { Text(choice.says) }
            if (choice.choosable) {
                Box {
                    TextButton(onClick = { choosing = true }) { Text(stringResource(R.string.other_more)) }
                    DropdownMenu(expanded = choosing, onDismissRequest = { choosing = false }) {
                        for ((slot, says) in choice.targets) {
                            DropdownMenuItem(text = { Text(says) }, onClick = {
                                choosing = false
                                onLoad(action, slot)
                            })
                        }
                    }
                }
            }
        } else if (action == Action.PROGRAM && button != null) {
            Button(onClick = { onLoad(action, 0) }) { Text(button) }
        } else if (action != null) {
            // A disk with no controller to put it in, or a tape with no deck.
            Text(
                if (action == Action.DISK) "no floppy controller" else "no deck",
                fontSize = 11.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        } else {
            // Said rather than hidden: a file that is here and cannot be used is a
            // question, and a row that silently has no button does not answer it.
            Text(
                media?.whyNot ?: "not a tape, disk or program",
                fontSize = 11.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        // Share, Export and Delete: the only ways a file leaves the app's private storage. And
        // Rename, so a library is not stuck with the names files arrived with.
        Box {
            IconButton(Icon.MORE, stringResource(R.string.more), { menu = true })
            DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                DropdownMenuItem(text = { Text(stringResource(R.string.share)) }, onClick = { menu = false; onShare() })
                DropdownMenuItem(text = { Text(stringResource(R.string.export_more)) }, onClick = { menu = false; onExport() })
                DropdownMenuItem(text = { Text(stringResource(R.string.rename_more)) }, onClick = { menu = false; onRename() })
                DropdownMenuItem(text = { Text(stringResource(R.string.delete)) }, onClick = { menu = false; onDelete() })
            }
        }
    }
}

internal fun human(bytes: Long): String = when {
    bytes < 1024 -> "$bytes B"
    // With a dot whatever the phone's locale, as the English around it and iOS write it.
    bytes < 1024 * 1024 -> "%.0f KB".format(Locale.ROOT, bytes / 1024.0)
    else -> "%.1f MB".format(Locale.ROOT, bytes / (1024.0 * 1024.0))
}

/**
 * What the debugger's reads are keyed on: the stop the machine is at, which a Step moves though
 * the machine stays paused, or null while it runs, when they are read on a timer instead.
 */
internal fun debuggerKey(paused: Boolean, cycles: Long): Long? = cycles.takeIf { paused }

/** How often the debugger reads the machine again while it runs, in milliseconds. */
private const val DEBUGGER_MS = 250L

/**
 * The debugger.
 *
 * Registers, a disassembly window and a memory window, refreshed while the machine runs
 * — which is only safe because every read goes through `peek`, the machine's `&self` path.
 * A reader that went through the CPU's path would acknowledge interrupts and consume the
 * floppy's data register just by being open, so opening the debugger to find out why a
 * driver was stuck would be what stopped it.
 */
@Composable
fun DebuggerSheet(machine: Machine, onClose: () -> Unit) {
    var at by remember { mutableStateOf("") }
    var memAt by remember { mutableStateOf("3C00") }
    // Collected here, so the sheet follows the machine. It read the status's current value
    // while composing, and nothing it was given changes on a Step, which leaves the machine
    // paused: the sheet was skipped and showed the stop before.
    val status by machine.status.collectAsStateWithLifecycle()
    val paused = status.paused
    val memAddr = memAt.toIntOrNull(16) ?: 0x3C00
    fun from() = at.toIntOrNull(16) ?: machine.status.value.pc
    var debug by remember { mutableStateOf(machine.debug()) }
    var listing by remember { mutableStateOf(machine.disassemble(from(), 16)) }
    var page by remember { mutableStateOf(machine.memory(memAddr, 8, 16, memAddr)) }
    // Read again at each new stop, when a field changes, and on a timer while it runs.
    LaunchedEffect(debuggerKey(paused, status.cycles), at, memAddr) {
        while (true) {
            debug = machine.debug()
            listing = machine.disassemble(from(), 16)
            page = machine.memory(memAddr, 8, 16, memAddr)
            if (machine.status.value.paused) break
            delay(DEBUGGER_MS)
        }
    }

    Column(
        Modifier
            .fillMaxWidth()
            .heightIn(max = 520.dp)
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 8.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(stringResource(R.string.debugger), style = MaterialTheme.typography.titleMedium)
            Spacer(Modifier.weight(1f))
            // The editor's strip draws the same five.
            DebugControls(machine, paused, atPc = true, onAtPc = { at = "" })
        }
        // A halted processor and dropped audio frames: read every frame and shown nowhere.
        debug.condition?.let { Text(it, fontSize = 12.sp, color = MaterialTheme.colorScheme.error) }

        Heading(stringResource(R.string.registers))
        RegisterPills(debug.groups, debug.flash)

        Heading(stringResource(R.string.disassembly))
        OutlinedTextField(
            value = at,
            // Hex digits only, as the memory pane keeps them: any letter got in, and a field
            // that did not read as hex silently showed PC instead.
            onValueChange = { at = hexOnly(it) },
            label = { Text(stringResource(R.string.from_hex_blank_for_pc)) },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        Text(listing, style = Mono)

        Heading(stringResource(R.string.memory))
        OutlinedTextField(
            value = memAt,
            onValueChange = { memAt = hexOnly(it) },
            label = { Text(stringResource(R.string.at_hex)) },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        // The browser's page, so the character column is the machine's own set: a graphics byte
        // shows as the shape the screen would draw rather than as a dot.
        Text(
            page.rows.joinToString("\n") { row ->
                hex4(row.addr) + "  " +
                    row.bytes.joinToString(" ") { it.toString(16).uppercase().padStart(2, '0') } +
                    "  " + row.text
            },
            style = Mono,
        )

        Spacer(Modifier.padding(6.dp))
        OutlinedButton(onClick = onClose) { Text(stringResource(R.string.close)) }
    }
}
