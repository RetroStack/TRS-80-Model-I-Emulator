package org.retrostack.trs80.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import kotlinx.coroutines.delay
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.material3.RadioButton
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.json.JSONObject
import org.retrostack.trs80.Lamp
import org.retrostack.trs80.Look
import org.retrostack.trs80.Machine
import androidx.compose.ui.res.stringResource
import org.retrostack.trs80.R
import org.retrostack.trs80.text

/**
 * The settings sheet.
 *
 * Two halves, and the difference between them is the whole design. The **display**
 * settings take effect at once, because they are this app's. The **machine** settings do
 * not: a Model I sizes its memory once at power-on, so changing the RAM or fitting a card
 * is a power cycle. Apply says so rather than pretending otherwise, and the sheet shows
 * how many changes are waiting so nobody applies one they have forgotten about.
 */
@Composable
@OptIn(ExperimentalFoundationApi::class)
fun SettingsSheet(
    machine: Machine,
    look: Look,
    section: Lamp.Section,
    onLook: (Look) -> Unit,
    onClose: () -> Unit,
    onDirty: (Boolean) -> Unit = {},
    sound: Boolean = false,
    onSound: (Boolean) -> Unit = {},
    lamp: Lamp? = null,
) {
    val config = remember { JSONObject(machine.configJson()) }
    var edited by remember { mutableStateOf(config.toString()) }
    val draft = remember(edited) { JSONObject(edited) }
    val presets = remember { runCatching { Machine.presets() }.getOrDefault(emptyList()) }
    val captions = remember { runCatching { Machine.setupCaptions }.getOrDefault(emptyMap()) }
    var presetsOpen by remember { mutableStateOf(false) }

    // What else moved with the last control, why the machine cannot be built if it cannot, and
    // the printer as the sheet shows it: all decided by the bridge, by the desktop's rules.
    val opened = remember { machine.editConfig(config.toString(), "none", from = config.toString()) }
    var notes by remember { mutableStateOf(emptyList<String>()) }
    var problem by remember { mutableStateOf(opened?.problem) }
    var printer by remember { mutableStateOf(opened?.printer ?: "none") }
    var changes by remember { mutableStateOf(0) }
    // The preset the running machine is, marked in the list: nothing said which it was.
    val running = opened?.preset

    /** Move one control, and take the machine it makes. */
    fun set(field: String, value: Any?, drive: Int = 0) {
        machine.editConfig(edited, field, value, drive, from = config.toString())?.let {
            edited = it.config
            notes = it.notes
            problem = it.problem
            printer = it.printer
            changes = it.changes
        }
    }

    val ei = draft.optJSONObject("ei")
    val disk = ei?.optJSONObject("disk")
    val dirty = edited != config.toString()
    val choices = Machine.setupChoices
    // Told upward, so a swipe that would throw the edits away can ask first.
    LaunchedEffect(dirty) { onDirty(dirty) }
    DisposableEffect(Unit) { onDispose { onDirty(false) } }
    var asking by remember { mutableStateOf(false) }
    if (asking) {
        DiscardSetup(onDiscard = { asking = false; onClose() }, onKeep = { asking = false })
    }

    // The row of the lamp that was tapped, brought into view once the sheet is up: a tap on the
    // clock lamp opened Setup at its top, with the clock's switch out of sight below. A card
    // that needs the Expansion Interface is its switch while the interface is off.
    val lampRow = remember { BringIntoViewRequester() }
    val shown = when (lamp) {
        Lamp.CLOCK, Lamp.PRINTER, Lamp.RS232 -> if (ei == null) null else lamp
        else -> lamp
    }
    fun rowOf(which: Lamp?) = if (lamp != null && which == shown) {
        Modifier.bringIntoViewRequester(lampRow)
    } else {
        Modifier
    }
    LaunchedEffect(lamp) {
        if (lamp == null) return@LaunchedEffect
        delay(300)
        lampRow.bringIntoView()
    }

    Column(
        Modifier
            .fillMaxWidth()
            .heightIn(max = 520.dp)
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 8.dp),
    ) {
        Text(stringResource(R.string.settings), style = MaterialTheme.typography.titleMedium)

        Heading(stringResource(R.string.display))
        Toggle(
            "Green phosphor",
            "For anyone who had a monitor rather than a television",
            look.green,
        ) { onLook(look.copy(green = it)) }
        Toggle(
            "Scanline gaps",
            "A softening between scans, half a dot tall — not a fence",
            look.scanlines,
        ) { onLook(look.copy(scanlines = it)) }

        // The same switch as the speaker lamp, which was the only one.
        Heading(stringResource(R.string.sound))
        Toggle(
            "Sound",
            "What the cassette port plays, through the speaker. The speaker lamp on the " +
                "status bar switches it too.",
            sound,
        ) { onSound(it) }

        HorizontalDivider(Modifier.padding(vertical = 10.dp))

        Row(verticalAlignment = Alignment.CenterVertically) {
            Heading(stringResource(R.string.machine))
            Spacer(Modifier.weight(1f))
            Box {
                OutlinedButton(onClick = { presetsOpen = true }) { Text(stringResource(R.string.presets)) }
                DropdownMenu(presetsOpen, onDismissRequest = { presetsOpen = false }) {
                    presets.forEach { (name, describes) ->
                        // What it is first, its id under it: an id like ei-48k-doubler led.
                        DropdownMenuItem(
                            leadingIcon = { RadioButton(selected = name == running, onClick = null) },
                            text = {
                                Column {
                                    Text(describes)
                                    Text(
                                        name,
                                        fontSize = 11.sp,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    )
                                }
                            },
                            onClick = {
                                presetsOpen = false
                                if (machine.reconfigure(name)) onClose()
                            },
                        )
                    }
                }
            }
        }

        Text(
            "Changing any of these powers the machine off and on: the ROM sizes memory " +
                "once, at power-on, so a Model I cannot gain RAM while it is running.",
            fontSize = 11.sp,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )

        RamRow(draft.optString("ram", "K16")) { set("ram", it) }
        if (ei == null) {
            Text(
                "32K and 48K are on the Expansion Interface, so they need it switched on below.",
                fontSize = 11.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }

        Pick(
            "RAM at power-on",
            choices["ramFills"].orEmpty(),
            draft.opt("ram_fill"),
        ) { set("ramFill", it) }

        Toggle(
            "Expansion Interface",
            captions["ei"].orEmpty(),
            ei != null,
            rowOf(null),
        ) { set("ei", it) }

        if (ei != null) {
            Toggle(
                "Real-time clock",
                captions["rtc"].orEmpty(),
                ei.optBoolean("rtc", true),
                rowOf(Lamp.CLOCK),
            ) { set("rtc", it) }
            Pick(stringResource(R.string.printer), choices["printers"].orEmpty(), printer, rowOf(Lamp.PRINTER)) {
                set("printer", it)
            }
            Toggle(
                "RS-232 card",
                captions["rs232"].orEmpty(),
                ei.optBoolean("rs232", false),
                rowOf(Lamp.RS232),
            ) { set("rs232", it) }
            Toggle(
                "Floppy controller",
                captions["controller"].orEmpty(),
                disk?.optBoolean("fitted", false) ?: false,
            ) { set("controller", it) }
            if (disk?.optBoolean("fitted", false) == true) {
                Pick(
                    "Doubler",
                    choices["doublers"].orEmpty(),
                    disk.opt("doubler"),
                ) { set("doubler", it) }
                val drives = disk.optJSONArray("drives")
                for (i in 0 until (drives?.length() ?: 0)) {
                    val spec = drives!!.getJSONObject(i)
                    val present = spec.optBoolean("present")
                    Toggle(
                        "Drive $i on the cable",
                        captions[if (i == 0) "drive0" else "drive"].orEmpty(),
                        present,
                    ) { set("drivePresent", it, drive = i) }
                    if (present) {
                        Pick(
                            "Drive $i tracks",
                            choices["tracks"].orEmpty(),
                            spec.opt("tracks"),
                        ) { set("driveTracks", it, drive = i) }
                    }
                }
            }
        }

        Toggle(
            "Lowercase modification",
            captions["lowercase"].orEmpty(),
            draft.optBoolean("lowercase_mod", false),
            rowOf(Lamp.LOWERCASE),
        ) { set("lowercase", it) }
        Toggle(
            "Wide mode",
            captions["allowWide"].orEmpty(),
            draft.optJSONObject("video")?.optBoolean("allow_wide", false) ?: false,
        ) { set("allowWide", it) }

        // What else moved with the last control, as the desktop says it under its form.
        for (note in notes) {
            Text(note, fontSize = 11.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        problem?.let {
            Text(it, fontSize = 12.sp, color = MaterialTheme.colorScheme.error)
        }

        Spacer(Modifier.padding(6.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(
                onClick = { if (machine.reconfigure(edited)) onClose() },
                enabled = dirty && problem == null,
            ) { Text(if (dirty) applyLabel(changes) else "No changes") }
            // Cancel while there are edits, and it asks before throwing them away.
            OutlinedButton(onClick = { if (dirty) asking = true else onClose() }) {
                Text(if (dirty) "Cancel" else "Done")
            }
        }

        if (section == Lamp.Section.STORAGE) {
            Text(
                "Disks and tapes are in Media, on the toolbar.",
                fontSize = 11.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 8.dp),
            )
        }

        AboutBlock(machine)
    }
}

/**
 * One of Setup's lists, as a menu: what each choice says, and the one the machine holds marked
 * by matching its value as the bridge sent it.
 */
@Composable
private fun Pick(
    label: String,
    choices: List<org.retrostack.trs80.SetupChoice>,
    current: Any?,
    modifier: Modifier = Modifier,
    onPick: (Any) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    val now = choices.firstOrNull { sameValue(it.value, current) }
    Row(
        modifier.fillMaxWidth().padding(vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, Modifier.weight(1f))
        Box {
            OutlinedButton(onClick = { open = true }) {
                Text(now?.says ?: "other", maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            DropdownMenu(open, onDismissRequest = { open = false }) {
                for (choice in choices) {
                    DropdownMenuItem(text = { Text(choice.says) }, onClick = {
                        open = false
                        onPick(choice.value)
                    })
                }
            }
        }
    }
}

/**
 * Whether a choice's value is the one the machine holds. Compared as text, which is how both
 * came: a string, a number, or a small object such as `{"Pattern":229}`.
 */
internal fun sameValue(choice: Any?, held: Any?): Boolean =
    choice != null && held != null && choice.toString() == held.toString()

/** The four RAM sizes, which are the ones the machine was sold with. */
/** Apply's caption: how many changes it will make, and that the machine restarts. */
internal fun applyLabel(changes: Int): String = when (changes) {
    0 -> "Apply and restart"
    1 -> "Apply 1 change and restart"
    else -> "Apply $changes changes and restart"
}

/** Asked before unapplied Setup edits go: a swipe, the scrim or Cancel threw them away unasked. */
@Composable
fun DiscardSetup(onDiscard: () -> Unit, onKeep: () -> Unit) {
    AlertDialog(
        onDismissRequest = onKeep,
        title = { Text(stringResource(R.string.discard_the_changes_to_this_machine)) },
        text = { Text(stringResource(R.string.they_have_not_been_applied_so_the_machine_is_as)) },
        confirmButton = { TextButton(onClick = onDiscard) { Text(stringResource(R.string.discard)) } },
        dismissButton = { TextButton(onClick = onKeep) { Text(stringResource(R.string.keep_editing)) } },
    )
}

@Composable
@OptIn(ExperimentalMaterial3Api::class)
private fun RamRow(current: String, onPick: (String) -> Unit) {
    // One choice of four, marked with a tick and reported as selected: colour and weight were
    // all that said which it was.
    val sizes = listOf("K4" to "4K", "K16" to "16K", "K32" to "32K", "K48" to "48K")
    SingleChoiceSegmentedButtonRow(Modifier.padding(vertical = 6.dp)) {
        sizes.forEachIndexed { i, (id, label) ->
            SegmentedButton(
                selected = id == current,
                onClick = { onPick(id) },
                shape = SegmentedButtonDefaults.itemShape(i, sizes.size),
            ) { Text(label) }
        }
    }
}
