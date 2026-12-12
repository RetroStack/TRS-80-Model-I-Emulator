package org.retrostack.trs80.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch
import org.json.JSONObject
import org.retrostack.trs80.Machine
import org.retrostack.trs80.MediaKind
import org.retrostack.trs80.R
import org.retrostack.trs80.text
import java.io.File
import java.util.Locale

/** The row shown while a file is copied into the library, or null when none is. */
fun addingLine(name: String?): String? = name?.let { "Adding $it…" }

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
fun MediaPane(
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

    Column(Modifier.fillMaxWidth()) {
        // The tabs and Add a file share one row, 36 dp tall.
        Row(Modifier.heightIn(min = 36.dp), verticalAlignment = Alignment.CenterVertically) {
            MediaTabs(tab, onTab)
            Spacer(Modifier.weight(1f))
            if (tab == MediaTab.LIBRARY) SmallButton(stringResource(R.string.add_a_file_more), onPick, style = SmallStyle.FILLED)
        }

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

/**
 * The inspector's Storage pane: the drives and the decks, with what is in each and what can be
 * done to it, recording from the cassette port, and what the printer printed.
 */
@Composable
fun StoragePane(
    machine: Machine,
    details: JSONObject,
    sound: Boolean,
    onSound: (Boolean) -> Unit,
    disksDirty: Boolean,
    onFilesChanged: () -> Unit,
) {
    val disk = details.optJSONObject("disk")
    val diskFitted = disk?.optBoolean("fitted", false) ?: false
    val drives = disk?.optJSONArray("drives")
    val cassette = details.optJSONObject("cassette")
    val decks = cassette?.optJSONArray("decks")
    var drivesOpen by rememberSaveable { mutableStateOf(true) }
    var cassetteOpen by rememberSaveable { mutableStateOf(true) }
    var printerOpen by rememberSaveable { mutableStateOf(true) }
    val loaded = (0 until (drives?.length() ?: 0)).count { drives!!.getJSONObject(it).text("label") != null }
    Column(Modifier.fillMaxWidth()) {
        // What acts on everything here at once, as the desktop's pane opens with them.
        Row(Modifier.padding(bottom = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Tile(Icon.WRITE_DISKS, stringResource(R.string.write_back), enabled = disksDirty) { machine.flushDisks() }
            Tile(Icon.SPEAKER, stringResource(R.string.speaker), on = sound) { onSound(!sound) }
        }
        Fold(
            stringResource(R.string.drives),
            summary = if (!diskFitted) null else "$loaded in",
            open = drivesOpen,
            onToggle = { drivesOpen = !drivesOpen },
        ) {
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

        }
        Fold(stringResource(R.string.cassette), summary = null, open = cassetteOpen, onToggle = { cassetteOpen = !cassetteOpen }) {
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
        }
        details.optJSONObject("printout")?.takeIf { it.optBoolean("capturing") }?.let { printout ->
            Fold(stringResource(R.string.printer), summary = printout.optString("line"), open = printerOpen, onToggle = { printerOpen = !printerOpen }) {
                PrinterRow(printout, machine::printout, machine::clearPrintout)
            }
        }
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
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.heightIn(min = 36.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(stringResource(R.string.record), style = Mono, modifier = Modifier.width(56.dp))
            Text(
                cassette?.optString("recordingLine").orEmpty(),
                Modifier.weight(1f),
                fontSize = 12.sp,
                color = colors.onSurfaceVariant,
            )
            if (recording) {
                SmallButton(stringResource(R.string.stop), onStop, style = SmallStyle.OUTLINED)
            } else {
                SmallButton(stringResource(R.string.record), {
                    if (recordAsks(unsaved, recording)) asking = true else onRecord()
                }, style = SmallStyle.OUTLINED)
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
    SmallButton(stringResource(R.string.clear), onClear, enabled = held > 0, style = SmallStyle.OUTLINED)
}

/** Which of the media sheet's two tabs is showing. */
enum class MediaTab { LIBRARY, STORE }

/** The two tabs, in the editor panel's style: the one showing is in the theme's colour. */
@Composable
private fun MediaTabs(tab: MediaTab, onTab: (MediaTab) -> Unit) {
    Row(Modifier.selectableGroup(), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        for ((t, name) in listOf(MediaTab.LIBRARY to stringResource(R.string.library), MediaTab.STORE to "RetroStore")) {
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
    // One line, about 36 dp: what is in it and where it is, then its buttons. The where was a
    // second line under the name.
    Row(
        Modifier.fillMaxWidth().heightIn(min = 36.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(title, style = Mono, modifier = Modifier.width(56.dp))
        Text(
            holding ?: "empty",
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            color = if (holding == null) MaterialTheme.colorScheme.onSurfaceVariant
            else MaterialTheme.colorScheme.onSurface,
            modifier = Modifier.weight(1f, fill = false),
        )
        if (extra != null) {
            Text(
                " · $extra",
                fontSize = 11.sp,
                maxLines = 1,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Spacer(Modifier.weight(0.001f))
        for ((caption, act) in actions) {
            SmallButton(caption, act)
        }
        if (holding != null) {
            SmallButton(stringResource(R.string.eject), onEject, style = SmallStyle.OUTLINED)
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
    // About 40 dp: the name over its size, the action and More, all 32 dp or less. It was 60.
    Row(
        Modifier.fillMaxWidth().heightIn(min = 40.dp),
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
            SmallButton(choice.says, { onLoad(action, choice.into) }, style = SmallStyle.FILLED)
            if (choice.choosable) {
                Box {
                    SmallButton(stringResource(R.string.other_more), { choosing = true })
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
            SmallButton(button, { onLoad(action, 0) }, style = SmallStyle.FILLED)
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
            IconOnlyButton(Icon.MORE, stringResource(R.string.more), { menu = true }, width = 36f, height = 36f)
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
