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
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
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
 * Settings' Machine page.
 *
 * Unlike every other page, nothing here takes effect at once: a Model I sizes its memory once at
 * power-on, so changing the RAM or fitting a card is a power cycle. Apply says so rather than
 * pretending otherwise, and the page shows how many changes are waiting so nobody applies one
 * they have forgotten about.
 */
@Composable
@OptIn(ExperimentalFoundationApi::class)
fun MachinePage(
    machine: Machine,
    section: Lamp.Section,
    onClose: () -> Unit,
    onDirty: (Boolean) -> Unit = {},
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

    // Which part shows: where the tapped lamp's row is, or Model.
    var part by remember {
        mutableStateOf(
            when (lamp) {
                Lamp.CLOCK, Lamp.PRINTER, Lamp.RS232 -> MachinePart.EXPANSION
                Lamp.FLOPPY -> MachinePart.DRIVES
                else -> MachinePart.MODEL
            },
        )
    }
    /** Whether the value at [path] differs from the running machine's: its row is marked. */
    fun changed(vararg path: String): Boolean = at(draft, path) != at(config, path)
    val disks = disk?.optJSONArray("drives")
    fun driveChanged(i: Int, key: String): Boolean =
        disks?.optJSONObject(i)?.opt(key)?.toString() !=
            config.optJSONObject("ei")?.optJSONObject("disk")?.optJSONArray("drives")
                ?.optJSONObject(i)?.opt(key)?.toString()
    val partChanged = mapOf(
        MachinePart.MODEL to (changed("ram") || changed("ram_fill") || changed("lowercase_mod") ||
            changed("video", "allow_wide")),
        MachinePart.EXPANSION to ((ei == null) != (config.optJSONObject("ei") == null) ||
            changed("ei", "rtc") || changed("ei", "rs232") || printer != (opened?.printer ?: "none")),
        MachinePart.DRIVES to (changed("ei", "disk", "fitted") || changed("ei", "disk", "doubler") ||
            (0 until (disks?.length() ?: 0)).any { driveChanged(it, "present") || driveChanged(it, "tracks") }),
    )

    Column(Modifier.fillMaxWidth()) {
        PartSwitch(part, partChanged) { part = it }
        when (part) {
            MachinePart.MODEL -> {
                Section {
                    SettingRow(stringResource(R.string.row_start_from), stringResource(R.string.row_start_from_info)) {
                        Box {
                            OutlinedButton(onClick = { presetsOpen = true }) {
                                Text(stringResource(R.string.presets))
                            }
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
                                                    style = MaterialTheme.typography.bodySmall,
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
                    RowRule()
                    SettingRow(
                        stringResource(R.string.row_memory),
                        stringResource(R.string.row_memory_info),
                        changed = changed("ram"),
                    ) {}
                    RamRow(draft.optString("ram", "K16")) { set("ram", it) }
                    RowRule()
                    Pick(
                        stringResource(R.string.row_ram_fill),
                        stringResource(R.string.row_ram_fill_info),
                        choices["ramFills"].orEmpty(),
                        draft.opt("ram_fill"),
                        changed = changed("ram_fill"),
                    ) { set("ramFill", it) }
                    RowRule()
                    SwitchRow(
                        stringResource(R.string.row_lowercase),
                        captions["lowercase"].orEmpty(),
                        draft.optBoolean("lowercase_mod", false),
                        rowOf(Lamp.LOWERCASE),
                        changed = changed("lowercase_mod"),
                    ) { set("lowercase", it) }
                    RowRule()
                    SwitchRow(
                        stringResource(R.string.row_wide),
                        captions["allowWide"].orEmpty(),
                        draft.optJSONObject("video")?.optBoolean("allow_wide", false) ?: false,
                        changed = changed("video", "allow_wide"),
                    ) { set("allowWide", it) }
                }
                if (ei == null) Note(stringResource(R.string.memory_needs_ei))
            }
            MachinePart.EXPANSION -> Section {
                SwitchRow(
                    stringResource(R.string.row_ei),
                    captions["ei"].orEmpty(),
                    ei != null,
                    rowOf(null),
                    changed = (ei == null) != (config.optJSONObject("ei") == null),
                ) { set("ei", it) }
                if (ei != null) {
                    RowRule()
                    SwitchRow(
                        stringResource(R.string.row_rtc),
                        captions["rtc"].orEmpty(),
                        ei.optBoolean("rtc", true),
                        rowOf(Lamp.CLOCK),
                        changed = changed("ei", "rtc"),
                    ) { set("rtc", it) }
                    RowRule()
                    Pick(
                        stringResource(R.string.printer),
                        stringResource(R.string.row_printer_info),
                        choices["printers"].orEmpty(),
                        printer,
                        rowOf(Lamp.PRINTER),
                        changed = printer != (opened?.printer ?: "none"),
                    ) { set("printer", it) }
                    RowRule()
                    SwitchRow(
                        stringResource(R.string.row_rs232),
                        captions["rs232"].orEmpty(),
                        ei.optBoolean("rs232", false),
                        rowOf(Lamp.RS232),
                        changed = changed("ei", "rs232"),
                    ) { set("rs232", it) }
                }
            }
            MachinePart.DRIVES -> if (ei == null) {
                Note(stringResource(R.string.drives_need_ei))
            } else {
                Section {
                    SwitchRow(
                        stringResource(R.string.row_controller),
                        captions["controller"].orEmpty(),
                        disk?.optBoolean("fitted", false) ?: false,
                        changed = changed("ei", "disk", "fitted"),
                    ) { set("controller", it) }
                    if (disk?.optBoolean("fitted", false) == true) {
                        RowRule()
                        Pick(
                            stringResource(R.string.row_doubler),
                            stringResource(R.string.row_doubler_info),
                            choices["doublers"].orEmpty(),
                            disk.opt("doubler"),
                            changed = changed("ei", "disk", "doubler"),
                        ) { set("doubler", it) }
                        for (i in 0 until (disks?.length() ?: 0)) {
                            val spec = disks!!.getJSONObject(i)
                            val present = spec.optBoolean("present")
                            RowRule()
                            SwitchRow(
                                stringResource(R.string.row_drive, i),
                                captions[if (i == 0) "drive0" else "drive"].orEmpty(),
                                present,
                                changed = driveChanged(i, "present"),
                            ) { set("drivePresent", it, drive = i) }
                            if (present) {
                                RowRule()
                                Pick(
                                    stringResource(R.string.row_drive_tracks, i),
                                    stringResource(R.string.row_tracks_info),
                                    choices["tracks"].orEmpty(),
                                    spec.opt("tracks"),
                                    changed = driveChanged(i, "tracks"),
                                ) { set("driveTracks", it, drive = i) }
                            }
                        }
                    }
                }
            }
        }

        // What else moved with the last control, as the desktop says it under its form.
        for (note in notes) Note(note)
        problem?.let { Note(it, failed = true) }

        // Apply and Revert, under every part: the changes are the whole machine's.
        Row(
            Modifier.padding(top = 10.dp, bottom = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Button(
                onClick = { if (machine.reconfigure(edited)) onClose() },
                enabled = dirty && problem == null,
            ) { Text(if (dirty) applyLabel(changes) else stringResource(R.string.no_changes)) }
            OutlinedButton(
                enabled = dirty,
                onClick = {
                    edited = config.toString()
                    notes = emptyList()
                    problem = opened?.problem
                    printer = opened?.printer ?: "none"
                    changes = 0
                },
            ) { Text(stringResource(R.string.revert)) }
        }

        if (section == Lamp.Section.STORAGE) Note(stringResource(R.string.disks_and_tapes_are_in_media))
    }
}

/** The part switch: Model, Expansion and Drives, each marked while a change waits in it. */
@Composable
@OptIn(ExperimentalMaterial3Api::class)
private fun PartSwitch(part: MachinePart, changed: Map<MachinePart, Boolean>, onPart: (MachinePart) -> Unit) {
    val marked = stringResource(R.string.changed)
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
        MachinePart.entries.forEachIndexed { i, p ->
            val title = stringResource(p.title)
            SegmentedButton(
                selected = p == part,
                onClick = { onPart(p) },
                shape = SegmentedButtonDefaults.itemShape(i, MachinePart.entries.size),
                modifier = Modifier.semantics {
                    if (changed[p] == true) stateDescription = marked
                },
            ) { Text(if (changed[p] == true) "$title •" else title) }
        }
    }
}

/** The value at [path] in [o], as text, or null where any step of it is missing. */
private fun at(o: JSONObject, path: Array<out String>): String? {
    var here: Any? = o
    for (key in path) here = (here as? JSONObject)?.opt(key) ?: return null
    return here?.toString()
}

/**
 * One of the machine's lists, as a row whose control is a menu: what each choice says, and the
 * one the machine holds marked by matching its value as the bridge sent it.
 */
@Composable
private fun Pick(
    label: String,
    info: String,
    choices: List<org.retrostack.trs80.SetupChoice>,
    current: Any?,
    modifier: Modifier = Modifier,
    changed: Boolean = false,
    onPick: (Any) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    val now = choices.firstOrNull { sameValue(it.value, current) }
    SettingRow(label, info, modifier, changed) {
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

/**
 * Asked before what Settings holds unsaved goes: machine changes not applied, or a key typed for
 * the chat. A swipe, the scrim or Cancel threw them away unasked. [question] is [closeAsks]'s.
 */
@Composable
fun DiscardSetup(
    onDiscard: () -> Unit,
    onKeep: () -> Unit,
    question: String = "",
    machine: Boolean = true,
) {
    AlertDialog(
        onDismissRequest = onKeep,
        title = {
            Text(question.ifEmpty { stringResource(R.string.discard_the_changes_to_this_machine) })
        },
        text = {
            if (machine) Text(stringResource(R.string.they_have_not_been_applied_so_the_machine_is_as))
        },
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
