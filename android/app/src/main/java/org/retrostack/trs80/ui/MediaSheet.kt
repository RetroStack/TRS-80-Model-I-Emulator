package org.retrostack.trs80.ui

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
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.io.File
import org.json.JSONObject
import org.retrostack.trs80.Machine
import java.util.Locale
import androidx.compose.ui.res.stringResource
import org.retrostack.trs80.R
import org.retrostack.trs80.text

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

internal enum class Action { DISK, TAPE, PROGRAM }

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
