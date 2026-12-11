package org.retrostack.trs80.ui

import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.platform.LocalContext
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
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

/** The row shown while a file is copied into the library, or null when none is. */
fun addingLine(name: String?): String? = name?.let { "Adding $it…" }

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
 * The media sheet: what is in the library, and what is in the machine, on one tab, and the
 * RetroStore's titles on the other ([StoreTab]).
 *
 * Files arrive through the system document picker and are **copied** into the app's own
 * storage rather than opened where they lie. Two reasons, and the second is the one that
 * matters: a `content://` grant does not survive a reboot, so a disk opened in place
 * could not be written back after one — and a disk that cannot be written back loses
 * whatever was saved to it.
 */
@Composable
fun MediaSheet(
    machine: Machine,
    files: List<File>,
    details: JSONObject,
    store: StoreModel,
    tab: MediaTab,
    onTab: (MediaTab) -> Unit,
    onPick: () -> Unit,
    onSwitched: () -> Unit,
    onClose: () -> Unit,
    onFilesChanged: () -> Unit,
    adding: String? = null,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    // A row's file waiting for a place to be exported to, and one waiting for a yes to delete.
    var exporting by remember { mutableStateOf<File?>(null) }
    var deleting by remember { mutableStateOf<File?>(null) }
    var renaming by remember { mutableStateOf<File?>(null) }
    val exporter = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("application/octet-stream"),
    ) { uri ->
        val file = exporting
        exporting = null
        if (uri != null && file != null) {
            scope.launch {
                runCatching { export(context, file, uri) }
                    .onSuccess { machine.say("exported ${file.name}") }
                    .onFailure { machine.fail(it.message ?: "${file.name} was not exported") }
            }
        }
    }
    val disk = details.optJSONObject("disk")
    val diskFitted = disk?.optBoolean("fitted", false) ?: false
    val drives = disk?.optJSONArray("drives")
    val cassette = details.optJSONObject("cassette")
    val decks = cassette?.optJSONArray("decks")
    val diskChoice = choiceOf(disk)
    val tapeChoice = choiceOf(cassette)

    Column(
        Modifier
            .fillMaxWidth()
            .heightIn(max = 520.dp)
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 8.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(stringResource(R.string.media), style = MaterialTheme.typography.titleMedium)
            Spacer(Modifier.weight(1f))
            if (tab == MediaTab.LIBRARY) Button(onClick = onPick) { Text(stringResource(R.string.add_a_file_more)) }
        }
        MediaTabs(tab, onTab)

        if (tab == MediaTab.STORE) {
            StoreTab(
                store,
                onLoad = { id -> if (machine.storeLoad(id)) onClose() },
                // Kept open: the title the switch was for is now one tap from loading.
                onSwitch = { id ->
                    if (machine.storeSwitch(id)) {
                        onSwitched()
                        store.refresh()
                    }
                },
            )
            return@Column
        }

        Heading(stringResource(R.string.drives))
        if (!diskFitted) {
            Text(
                "No floppy controller fitted. Switch one on in Settings — the controller " +
                    "lives on the Expansion Interface, so that comes with it.",
                fontSize = 12.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        } else {
            for (i in 0 until (drives?.length() ?: 0)) {
                val d = drives!!.getJSONObject(i)
                // A drive that is not on the cable is not "empty", and listing it sent people
                // looking for somewhere to put a disk.
                if (!d.optBoolean("present", true)) continue
                val label = d.text("label")
                val protected = d.optBoolean("writeProtect")
                Slot(
                    title = "Drive $i",
                    holding = label,
                    extra = label?.let {
                        slotLine(d.optInt("track"), d.optBoolean("dirty"), protected)
                    },
                    onEject = { machine.ejectDisk(i) },
                    actions = if (label != null) {
                        listOf((if (protected) "Unprotect" else "Protect") to {
                            machine.protectDisk(i, !protected)
                        })
                    } else {
                        listOf("New blank" to {
                            machine.newBlankDisk(
                                i,
                                "media/" + (disk?.optString("blankName") ?: "blank.dsk"),
                            )
                            onFilesChanged()
                        })
                    },
                )
            }
        }

        Heading(stringResource(R.string.decks))
        for (i in 0 until (decks?.length() ?: 0)) {
            val d = decks!!.getJSONObject(i)
            // Deck 1 only where an Expansion Interface can select it.
            if (!d.optBoolean("usable", true)) continue
            val label = d.text("label")
            Slot(
                title = "Deck $i",
                holding = label,
                extra = label?.let { "at %.1fs".format(Locale.ROOT, d.optDouble("at", 0.0)) },
                onEject = { machine.ejectTape(i) },
                actions = if (label != null) listOf("Rewind" to { machine.rewindTape(i) }) else emptyList(),
            )
        }
        RecordingRow(
            cassette = details.optJSONObject("cassette"),
            onRecord = { machine.record(0) },
            onStop = { machine.stopRecording() },
            onSave = { name ->
                machine.saveTape(name)
                onFilesChanged()
            },
        )
        PrinterRow(details.optJSONObject("printout"), machine::printout, machine::clearPrintout)

        Heading(stringResource(R.string.library))
        // While a picked or opened file is copied in: a large .wav took long enough that the
        // sheet looked as if nothing had happened.
        addingLine(adding)?.let { line ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                Spacer(Modifier.width(8.dp))
                Text(line, fontSize = 12.sp)
            }
        }
        if (files.isEmpty() && adding == null) {
            Text(
                "Nothing here yet. Add a tape, a disk or a program with the button above.",
                fontSize = 12.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        files.forEach { file ->
            LibraryRow(
                file,
                diskChoice = diskChoice,
                tapeChoice = tapeChoice,
                onShare = { share(context, file) },
                onExport = {
                    exporting = file
                    exporter.launch(file.name)
                },
                onDelete = { deleting = file },
                onRename = { renaming = file },
            ) { action, slot ->
                val name = "media/${file.name}"
                when (action) {
                    Action.DISK -> machine.insertDisk(slot, name)
                    Action.TAPE -> machine.insertTape(slot, name)
                    Action.PROGRAM -> machine.loadProgram(name)?.let { machine.startAt(it) }
                }
                onClose()
            }
        }
    }

    fun names(list: org.json.JSONArray?) = (0 until (list?.length() ?: 0)).map {
        val o = list!!.getJSONObject(it)
        o.text("label")
    }

    // A library only grew: a file could be deleted but not given a better name.
    renaming?.let { file ->
        val held = inUse(file.name, names(drives), names(decks))
        var typed by remember(file) { mutableStateOf(file.name) }
        val problem = renameProblem(file.name, typed, files.map { it.name }.toSet(), held)
        AlertDialog(
            onDismissRequest = { renaming = null },
            title = { Text("Rename ${file.name}") },
            text = {
                Column {
                    OutlinedTextField(
                        value = typed,
                        onValueChange = { typed = it },
                        singleLine = true,
                        enabled = held == null,
                        label = { Text(stringResource(R.string.new_name)) },
                    )
                    // Why Rename is greyed, said as it is typed.
                    if (problem != null && typed != file.name || held != null) {
                        Text(
                            problem ?: "",
                            fontSize = 12.sp,
                            color = MaterialTheme.colorScheme.error,
                            modifier = Modifier.padding(top = 4.dp),
                        )
                    }
                }
            },
            confirmButton = {
                TextButton(
                    enabled = problem == null,
                    onClick = {
                        renaming = null
                        val to = File(file.parentFile, typed.trim())
                        if (file.renameTo(to)) machine.say("renamed ${file.name} to ${to.name}")
                        else machine.fail("${file.name} could not be renamed")
                        onFilesChanged()
                    },
                ) { Text(stringResource(R.string.rename)) }
            },
            dismissButton = { TextButton(onClick = { renaming = null }) { Text(stringResource(R.string.cancel)) } },
        )
    }

    deleting?.let { file ->
        val held = inUse(file.name, names(drives), names(decks))
        AlertDialog(
            onDismissRequest = { deleting = null },
            text = {
                Text(
                    held?.let { "${file.name} is in $it. Take it out first, so nothing is lost." }
                        ?: "Delete ${file.name}? It cannot be brought back.",
                )
            },
            confirmButton = {
                if (held == null) {
                    TextButton(onClick = {
                        deleting = null
                        if (file.delete()) machine.say("deleted ${file.name}")
                        else machine.fail("${file.name} could not be deleted")
                        onFilesChanged()
                    }) { Text(stringResource(R.string.delete), color = MaterialTheme.colorScheme.error) }
                }
            },
            dismissButton = {
                TextButton(onClick = { deleting = null }) { Text(if (held == null) "Cancel" else "OK") }
            },
        )
    }
}

private enum class Action { DISK, TAPE, PROGRAM }

/**
 * Where a library row can put a disk or a tape, as the bridge words it: the slot a tap fills and
 * what the button says, and every slot there is, each named with what is in it.
 */
internal data class Choice(val says: String, val into: Int, val targets: List<Pair<Int, String>>) {
    /** Whether there is anything to choose between, and so a menu to offer. */
    val choosable get() = targets.size > 1
}

private fun choiceOf(json: JSONObject?): Choice? {
    if (json == null || json.isNull("insertInto")) return null
    val list = json.optJSONArray("targets")
    val targets = (0 until (list?.length() ?: 0)).map {
        val t = list!!.getJSONObject(it)
        t.optInt("slot") to t.optString("says")
    }
    return Choice(json.optString("insertSays"), json.optInt("insertInto"), targets)
}

/** A drive's line under its disk: the track, and whether it was written to or is protected. */
internal fun slotLine(track: Int, dirty: Boolean, protected: Boolean): String =
    listOfNotNull(
        "track $track",
        "written to".takeIf { dirty },
        "write-protected".takeIf { protected },
    ).joinToString(" · ")

/**
 * Where a take is saved: `media/` and a plain file name, the one offered when nothing was typed,
 * and `.cas` when the name has no extension. `null` for a name that is not a plain file name.
 * The bridge refuses a file already there, so nothing in the library is written over.
 */
internal fun takeFile(typed: String, offered: String): String? {
    val name = typed.trim().ifEmpty { offered.trim() }
    if (name.isEmpty() || name.startsWith(".") || '/' in name || '\\' in name) return null
    return "media/" + if ('.' in name) name else "$name.cas"
}

/** Whether Record has to ask first: arming again throws away a take that was not saved. */
internal fun recordAsks(unsavedTake: Boolean, recording: Boolean) = unsavedTake && !recording

/**
 * The recorder, on deck 0 as the desktop's is: Record, then Stop, then Save into the library.
 * What CSAVE wrote went nowhere on a phone, though both bridges could record.
 */
@Composable
private fun RecordingRow(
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
private fun PrinterRow(printout: JSONObject?, text: () -> String, onClear: () -> Unit) {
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
private fun MediaTabs(tab: MediaTab, onTab: (MediaTab) -> Unit) {
    Row(Modifier.selectableGroup(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        for ((t, name) in listOf(MediaTab.LIBRARY to "Library", MediaTab.STORE to "RetroStore")) {
            Tab(name, selected = t == tab) { onTab(t) }
        }
    }
}

@Composable
private fun Slot(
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
private fun LibraryRow(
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
