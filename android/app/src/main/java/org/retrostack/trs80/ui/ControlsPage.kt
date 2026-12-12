package org.retrostack.trs80.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt
import org.retrostack.trs80.KeyLayout
import org.retrostack.trs80.Machine
import org.retrostack.trs80.Native
import org.retrostack.trs80.Pad
import org.retrostack.trs80.R

/**
 * The game pad's settings: how it looks, its profiles, and what each control posts, the drawn
 * pad's and a game controller's.
 *
 * A sheet of its own rather than a section of the main one, because it is the only thing here
 * you set up *while looking at it*: the pad is still drawn behind this, so the size and the
 * opacity sliders show their effect as they move.
 *
 * Every change goes straight to the machine and comes straight back. Rust owns the pad — it
 * repairs anything that no longer makes sense, and writes every edit into the profile in use — so
 * the sheet never holds a copy that could disagree with what is actually posted.
 */
@Composable
fun ControlsPage(machine: Machine, pad: Pad, onPad: (Pad) -> Unit) {
    val keys = remember { runCatching { KeyLayout.assignable() }.getOrDefault(emptyList()) }
    var picking by remember { mutableStateOf<Slot?>(null) }
    var naming by remember { mutableStateOf<Naming?>(null) }
    var deleting by remember { mutableStateOf<Int?>(null) }

    fun store(next: Pad) {
        machine.setPad(next.toJson())
        onPad(Pad.of(machine.padJson()))
    }

    fun profile(op: Int, index: Int, name: String = "") {
        machine.padProfile(op, index, name)
        onPad(Pad.of(machine.padJson()))
    }

    Column(Modifier.fillMaxWidth()) {
        Section(header = stringResource(R.string.game_pad)) {
            SwitchRow(stringResource(R.string.row_show_pad), stringResource(R.string.row_show_pad_info), pad.on) {
                store(pad.copy(on = it))
            }
            RowRule()
            SwitchRow(
                stringResource(R.string.row_left_handed),
                stringResource(R.string.row_left_handed_info),
                pad.leftHanded,
            ) { store(pad.copy(leftHanded = it)) }
        }

        Section(header = stringResource(R.string.size_and_opacity)) {
            Amount(stringResource(R.string.size), pad.scale, 70..140) { store(pad.copy(scale = it)) }
            RowRule()
            Amount(stringResource(R.string.opacity), pad.opacity, 20..100) { store(pad.copy(opacity = it)) }
            RowRule()
            Amount(stringResource(R.string.dead_zone), pad.deadZone, 10..50) { store(pad.copy(deadZone = it)) }
        }

        // One mapping per game, kept as it is edited: tap one to switch to it.
        Section(header = stringResource(R.string.profiles)) {
            pad.profiles.forEachIndexed { i, name ->
                if (i > 0) RowRule()
                val inUse = i == pad.profile
                val inUseWord = stringResource(R.string.in_use)
                Row(
                    Modifier
                        .fillMaxWidth()
                        .heightIn(min = 48.dp)
                        .clickable { if (!inUse) profile(Native.PadProfile.SWITCH, i) }
                        .semantics { if (inUse) stateDescription = inUseWord },
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        if (inUse) "$name  ✓" else name,
                        Modifier.weight(1f),
                        color = if (inUse) MaterialTheme.colorScheme.primary else Color.Unspecified,
                    )
                    TextButton(onClick = { naming = Naming.Rename(i, name) }) { Text(stringResource(R.string.rename_more)) }
                    TextButton(
                        onClick = { deleting = i },
                        enabled = pad.profiles.size > 1,
                    ) { Text(stringResource(R.string.delete)) }
                }
            }
            RowRule()
            TextButton(
                onClick = { naming = Naming.New },
                enabled = pad.profiles.size < pad.maxProfiles,
            ) { Text(stringResource(R.string.new_profile_more)) }
        }

        Section(header = stringResource(R.string.what_the_stick_does)) {
            Assign(stringResource(R.string.up), keyName(pad.stick.up)) { picking = Slot.Stick("up") }
            RowRule()
            Assign(stringResource(R.string.down), keyName(pad.stick.down)) { picking = Slot.Stick("down") }
            RowRule()
            Assign(stringResource(R.string.left), keyName(pad.stick.left)) { picking = Slot.Stick("left") }
            RowRule()
            Assign(stringResource(R.string.right), keyName(pad.stick.right)) { picking = Slot.Stick("right") }
            RowRule()
            // Worth saying plainly rather than leaving to be discovered: the ROM's own keyboard
            // scan reports only newly-pressed keys, so a game that goes through it sees one
            // direction at a time however many are held. Kept with each profile: a game decides.
            SwitchRow(
                stringResource(R.string.row_diagonals),
                stringResource(R.string.row_diagonals_info),
                pad.diagonals,
            ) { store(pad.copy(diagonals = it)) }
        }

        Section(header = stringResource(R.string.on_screen_buttons)) {
            pad.buttons.forEachIndexed { i, button ->
                if (i > 0) RowRule()
                // By number from the one under the thumb, as the drawn pad's grid sets them out.
                val title = stringResource(R.string.button_n, i + 1)
                SettingRow(title, info = "", modifier = Modifier.clickable { picking = Slot.Button(i) }) {
                    Text(keyName(button.code), color = MaterialTheme.colorScheme.primary)
                    TextButton(onClick = { naming = Naming.Label(i, button.label) }) {
                        Text("“${button.label}”")
                    }
                    TextButton(
                        onClick = { store(pad.copy(buttons = pad.buttons.filterIndexed { at, _ -> at != i })) },
                        enabled = pad.buttons.size > 1,
                    ) { Text(stringResource(R.string.remove)) }
                }
            }
            RowRule()
            TextButton(
                onClick = {
                    // A new button posts SPACE until told otherwise, labelled as its key is.
                    val space = keys.firstOrNull { it.label == "SPACE" } ?: keys.firstOrNull()
                    if (space != null) store(pad.copy(buttons = pad.buttons + Pad.PadButton(space.code, space.label)))
                },
                enabled = pad.buttons.size < pad.maxButtons,
            ) { Text(stringResource(R.string.add_a_button)) }
        }

        Section(header = stringResource(R.string.controller), footer = stringResource(R.string.controller_note)) {
            CONTROLS.forEachIndexed { control, name ->
                if (control > 0) RowRule()
                Assign(stringResource(name), bindingName(pad, control)) { picking = Slot.Control(control) }
            }
        }

        Spacer(Modifier.height(12.dp))
    }

    picking?.let { slot ->
        val choices = when (slot) {
            is Slot.Control -> listOf(
                Pad.SAME to stringResource(R.string.same_as_the_pad, followsName(pad, slot.control)),
                Pad.NOTHING to stringResource(R.string.nothing),
            ) + keys.map { it.code to it.label }
            else -> keys.map { it.code to it.label }
        }
        val current = when (slot) {
            is Slot.Stick -> when (slot.which) {
                "up" -> pad.stick.up
                "down" -> pad.stick.down
                "left" -> pad.stick.left
                else -> pad.stick.right
            }
            is Slot.Button -> pad.buttons.getOrNull(slot.index)?.code
            is Slot.Control -> pad.controller[slot.control]
        }
        KeyPicker(choices, current, onClose = { picking = null }) { chosen ->
            picking = null
            store(
                when (slot) {
                    is Slot.Stick -> pad.copy(
                        stick = when (slot.which) {
                            "up" -> pad.stick.copy(up = chosen)
                            "down" -> pad.stick.copy(down = chosen)
                            "left" -> pad.stick.copy(left = chosen)
                            else -> pad.stick.copy(right = chosen)
                        },
                    )
                    // The label goes as it is: Rust gives the button its new key's name unless
                    // the label was one somebody chose.
                    is Slot.Button -> pad.copy(
                        buttons = pad.buttons.mapIndexed { at, b -> if (at == slot.index) b.copy(code = chosen) else b },
                    )
                    is Slot.Control -> pad.copy(
                        controller = pad.controller.mapIndexed { at, c -> if (at == slot.control) chosen else c },
                    )
                },
            )
        }
    }

    naming?.let { asked ->
        NameDialog(
            title = stringResource(
                when (asked) {
                    Naming.New -> R.string.new_profile
                    is Naming.Rename -> R.string.rename_the_profile
                    is Naming.Label -> R.string.button_label
                },
            ),
            start = when (asked) {
                Naming.New -> ""
                is Naming.Rename -> asked.name
                is Naming.Label -> asked.label
            },
            longest = if (asked is Naming.Label) pad.labelMax else null,
            onClose = { naming = null },
        ) { typed ->
            naming = null
            when (asked) {
                Naming.New -> profile(Native.PadProfile.NEW, pad.profile, typed)
                is Naming.Rename -> profile(Native.PadProfile.RENAME, asked.index, typed)
                is Naming.Label -> store(
                    pad.copy(buttons = pad.buttons.mapIndexed { at, b -> if (at == asked.index) b.copy(label = typed) else b }),
                )
            }
        }
    }

    deleting?.let { i ->
        AlertDialog(
            onDismissRequest = { deleting = null },
            title = { Text(stringResource(R.string.delete_the_profile, pad.profiles.getOrElse(i) { "" })) },
            text = { Text(stringResource(R.string.delete_the_profile_info)) },
            confirmButton = {
                TextButton(onClick = {
                    deleting = null
                    profile(Native.PadProfile.DELETE, i)
                }) { Text(stringResource(R.string.delete)) }
            },
            dismissButton = { TextButton(onClick = { deleting = null }) { Text(stringResource(R.string.cancel)) } },
        )
    }
}

/** What is being given a key: one of the stick's four, a drawn button, or a controller's control. */
private sealed interface Slot {
    data class Stick(val which: String) : Slot
    data class Button(val index: Int) : Slot
    data class Control(val control: Int) : Slot
}

/** What is being named: a new profile, a profile again, or a button's label. */
private sealed interface Naming {
    data object New : Naming
    data class Rename(val index: Int, val name: String) : Naming
    data class Label(val index: Int, val label: String) : Naming
}

/** A controller's controls, by their number in [Native.PadControl], as the sheet names them. */
@StringRes
private val CONTROLS: List<Int> = listOf(
    R.string.control_dpad_up, R.string.control_dpad_down, R.string.control_dpad_left, R.string.control_dpad_right,
    R.string.control_a, R.string.control_b, R.string.control_x, R.string.control_y,
    R.string.control_left_shoulder, R.string.control_right_shoulder,
    R.string.control_left_trigger, R.string.control_right_trigger,
    R.string.control_left_stick_press, R.string.control_right_stick_press,
    R.string.control_menu, R.string.control_options,
    R.string.control_left_stick_up, R.string.control_left_stick_down,
    R.string.control_left_stick_left, R.string.control_left_stick_right,
    R.string.control_right_stick_up, R.string.control_right_stick_down,
    R.string.control_right_stick_left, R.string.control_right_stick_right,
)

private fun keyName(code: Int): String = KeyLayout.labelOf(code)

/** What the drawn pad's matching control posts, for "Same as the pad" to say. */
@Composable
private fun followsName(pad: Pad, control: Int): String =
    pad.follows.getOrElse(control) { -1 }.takeIf { it >= 0 }?.let { keyName(it) } ?: stringResource(R.string.nothing)

/** What a controller's control does now, in words. */
@Composable
private fun bindingName(pad: Pad, control: Int): String = when (val b = pad.controller.getOrElse(control) { Pad.SAME }) {
    Pad.SAME -> stringResource(R.string.same_as_the_pad, followsName(pad, control))
    Pad.NOTHING -> stringResource(R.string.nothing)
    else -> keyName(b)
}

/** A number with a slider and its value, for the three that are percentages. */
@Composable
internal fun Amount(label: String, value: Int, range: IntRange, steps: Int = 0, onChange: (Int) -> Unit) {
    Column(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(label, Modifier.weight(1f))
            Text("$value%", fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Slider(
            value = value.toFloat(),
            onValueChange = { onChange(it.roundToInt()) },
            valueRange = range.first.toFloat()..range.last.toFloat(),
            steps = steps,
            modifier = Modifier.semantics {
                contentDescription = label
                stateDescription = "$value%"
            },
        )
    }
}

/** One assignable slot: what it is, what it posts, and a tap to change it. */
@Composable
private fun Assign(label: String, posts: String, onPick: () -> Unit) {
    SettingRow(label, info = "", modifier = Modifier.clickable(onClick = onPick)) {
        Text(posts, color = MaterialTheme.colorScheme.primary)
    }
}

/** The keys whose names hold `typed`, ignoring case; all of them for nothing typed. */
fun keysMatching(keys: List<KeyLayout.Assignable>, typed: String): List<KeyLayout.Assignable> =
    keys.filter { typed.isBlank() || it.label.contains(typed.trim(), ignoreCase = true) }

/**
 * The key picker: the choices, filtered by what is typed, with the one assigned now marked. The
 * keys come from Rust, built from the same table the drawn keyboard is, so it cannot offer a key
 * that does not exist and cannot miss one that does; a controller's control also offers the drawn
 * pad's own and nothing.
 */
@Composable
private fun KeyPicker(
    choices: List<Pair<Int, String>>,
    current: Int?,
    onClose: () -> Unit,
    onPick: (Int) -> Unit,
) {
    var typed by remember { mutableStateOf("") }
    // A dialog and not a second bottom sheet: this one opens from inside the pad sheet, and
    // the app has exactly one `ModalBottomSheet`, in `MainActivity`, which owns all of them.
    AlertDialog(
        onDismissRequest = onClose,
        confirmButton = { TextButton(onClick = onClose) { Text(stringResource(R.string.cancel)) } },
        title = { Text(stringResource(R.string.pick_a_key)) },
        text = {
            Column(
                Modifier
                    .fillMaxWidth()
                    .heightIn(max = 380.dp)
                    .verticalScroll(rememberScrollState()),
            ) {
                OutlinedTextField(
                    value = typed,
                    onValueChange = { typed = it },
                    placeholder = { Text(stringResource(R.string.find_a_key)) },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                val assignedWord = stringResource(R.string.assigned)
                val shown = keysMatching(choices.map { KeyLayout.Assignable(it.first, it.second) }, typed)
                shown.forEach { key ->
                    val chosen = key.code == current
                    Text(
                        if (chosen) "${key.label}  ✓" else key.label,
                        Modifier
                            .fillMaxWidth()
                            .clickable { onPick(key.code) }
                            .semantics { if (chosen) stateDescription = assignedWord }
                            .padding(vertical = 10.dp),
                        color = if (chosen) MaterialTheme.colorScheme.primary else Color.Unspecified,
                    )
                }
            }
        },
    )
}

/**
 * A name to type: a profile's, or a button's label, at most [longest] characters when there is a
 * most. What makes a name acceptable is Rust's to say, and it says why when one is not.
 */
@Composable
private fun NameDialog(title: String, start: String, longest: Int?, onClose: () -> Unit, onDone: (String) -> Unit) {
    var typed by remember { mutableStateOf(start) }
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(title) },
        text = {
            OutlinedTextField(
                value = typed,
                onValueChange = { typed = if (longest != null) it.take(longest) else it },
                singleLine = true,
                // The keyboard covers the dialog's own Done on a phone on its side, so its own
                // Done key finishes.
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { if (typed.isNotBlank() || longest != null) onDone(typed) }),
                modifier = Modifier.fillMaxWidth().width(280.dp),
            )
        },
        confirmButton = {
            TextButton(onClick = { onDone(typed) }, enabled = typed.isNotBlank() || longest != null) {
                Text(stringResource(R.string.done))
            }
        },
        dismissButton = { TextButton(onClick = onClose) { Text(stringResource(R.string.cancel)) } },
    )
}
