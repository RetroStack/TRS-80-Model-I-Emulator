package org.retrostack.trs80.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.ui.graphics.Color
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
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
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt
import org.retrostack.trs80.KeyLayout
import org.retrostack.trs80.Machine
import androidx.compose.ui.res.stringResource
import org.retrostack.trs80.Pad
import org.retrostack.trs80.R
import org.retrostack.trs80.text

/**
 * The game pad's settings.
 *
 * A sheet of its own rather than a section of the main one, because it is the only thing here
 * you set up *while looking at it*: the pad is still drawn behind this, so the size and the
 * opacity sliders show their effect as they move.
 *
 * Every change goes straight to the machine and comes straight back. Rust owns the pad — it
 * repairs anything that no longer makes sense — so the sheet never holds a copy that could
 * disagree with what is actually posted.
 */
@Composable
fun PadSheet(machine: Machine, pad: Pad, onPad: (Pad) -> Unit) {
    val keys = remember { runCatching { KeyLayout.assignable() }.getOrDefault(emptyList()) }
    var picking by remember { mutableStateOf<String?>(null) }

    fun store(next: Pad) {
        machine.setPad(next.toJson())
        onPad(Pad.of(machine.padJson()))
    }

    Column(
        Modifier
            .fillMaxWidth()
            .heightIn(max = 520.dp)
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 8.dp),
    ) {
        Text(stringResource(R.string.game_pad), style = MaterialTheme.typography.titleMedium)

        Toggle(
            "Show the pad",
            "A joystick for the arrows and two buttons, over the screen",
            pad.on,
        ) { store(pad.copy(on = it)) }

        Toggle(
            "Left-handed",
            "Stick on the right, buttons on the left",
            pad.leftHanded,
        ) { store(pad.copy(leftHanded = it)) }

        Toggle(
            "Diagonals",
            // Worth saying plainly rather than leaving to be discovered: the ROM's own
            // keyboard scan reports only newly-pressed keys, so a game that goes through it
            // sees one direction at a time however many are held.
            "Hold two arrows at once. Only games that read the matrix themselves will notice",
            pad.diagonals,
        ) { store(pad.copy(diagonals = it)) }

        Heading(stringResource(R.string.size_and_opacity))
        Amount(stringResource(R.string.size), pad.scale, 70..140) { store(pad.copy(scale = it)) }
        Amount(stringResource(R.string.opacity), pad.opacity, 20..100) { store(pad.copy(opacity = it)) }
        Amount(stringResource(R.string.dead_zone), pad.deadZone, 10..50) { store(pad.copy(deadZone = it)) }

        Heading(stringResource(R.string.what_the_stick_does))
        Assign(stringResource(R.string.up), pad.stick.up) { picking = "up" }
        Assign(stringResource(R.string.down), pad.stick.down) { picking = "down" }
        Assign(stringResource(R.string.left), pad.stick.left) { picking = "left" }
        Assign(stringResource(R.string.right), pad.stick.right) { picking = "right" }

        Heading(stringResource(R.string.what_the_buttons_do))
        pad.buttons.forEachIndexed { i, button ->
            // Named by where the thumb finds them, not by their index: "button 1" means
            // nothing when you are looking at two circles.
            val where = if (i == 0) "Bottom" else if (i == 1) "Top" else "Button ${i + 1}"
            Assign(where, button.code) { picking = "button$i" }
        }

        Spacer(Modifier.height(12.dp))
    }

    picking?.let { slot ->
        val current = when {
            slot == "up" -> pad.stick.up
            slot == "down" -> pad.stick.down
            slot == "left" -> pad.stick.left
            slot == "right" -> pad.stick.right
            slot.startsWith("button") ->
                pad.buttons.getOrNull(slot.removePrefix("button").toInt())?.code
            else -> null
        }
        KeyPicker(keys, current, onClose = { picking = null }) { chosen ->
            picking = null
            store(
                when {
                    slot == "up" -> pad.copy(stick = pad.stick.copy(up = chosen.code))
                    slot == "down" -> pad.copy(stick = pad.stick.copy(down = chosen.code))
                    slot == "left" -> pad.copy(stick = pad.stick.copy(left = chosen.code))
                    slot == "right" -> pad.copy(stick = pad.stick.copy(right = chosen.code))
                    slot.startsWith("button") -> {
                        val i = slot.removePrefix("button").toInt()
                        pad.copy(
                            buttons = pad.buttons.mapIndexed { at, b ->
                                if (at == i) Pad.PadButton(chosen.code, chosen.label) else b
                            },
                        )
                    }
                    else -> pad
                },
            )
        }
    }
}

/** A number with a slider and its value, for the three that are percentages. */
@Composable
private fun Amount(label: String, value: Int, range: IntRange, onChange: (Int) -> Unit) {
    Column(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(label, Modifier.weight(1f))
            Text("$value%", fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Slider(
            value = value.toFloat(),
            onValueChange = { onChange(it.roundToInt()) },
            valueRange = range.first.toFloat()..range.last.toFloat(),
            modifier = Modifier.semantics {
                contentDescription = label
                stateDescription = "$value%"
            },
        )
    }
}

/** One assignable slot: what it is, what it posts, and a tap to change it. */
@Composable
private fun Assign(label: String, code: Int, onPick: () -> Unit) {
    val key = remember(code) { KeyLayout.labelOf(code) }
    Row(
        Modifier
            .fillMaxWidth()
            .clickable(onClick = onPick)
            .padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, Modifier.weight(1f))
        Text(key, color = MaterialTheme.colorScheme.primary)
    }
}

/**
 * Every key the matrix has, to choose from.
 *
 * The list comes from Rust, built from the same table the drawn keyboard is, so it cannot
 * offer a key that does not exist and cannot miss one that does.
 */
/** The keys whose names hold `typed`, ignoring case; all of them for nothing typed. */
fun keysMatching(keys: List<KeyLayout.Assignable>, typed: String): List<KeyLayout.Assignable> =
    keys.filter { typed.isBlank() || it.label.contains(typed.trim(), ignoreCase = true) }

/**
 * The key picker: about sixty keys, filtered by what is typed, with the one assigned now marked.
 * It marked nothing and could only be scrolled.
 */
@Composable
private fun KeyPicker(
    keys: List<KeyLayout.Assignable>,
    current: Int?,
    onClose: () -> Unit,
    onPick: (KeyLayout.Assignable) -> Unit,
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
                keysMatching(keys, typed).forEach { key ->
                    val chosen = key.code == current
                    Text(
                        if (chosen) "${key.label}  ✓" else key.label,
                        Modifier
                            .fillMaxWidth()
                            .clickable { onPick(key) }
                            .semantics { if (chosen) stateDescription = assignedWord }
                            .padding(vertical = 10.dp),
                        color = if (chosen) MaterialTheme.colorScheme.primary else Color.Unspecified,
                    )
                }
            }
        },
    )
}
