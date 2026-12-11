package org.retrostack.trs80.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import org.retrostack.trs80.MenuGroup
import org.retrostack.trs80.R
import org.retrostack.trs80.Shortcut
import org.retrostack.trs80.keyText

/**
 * The More menu, always on the bar: every command the phone has, grouped as the desktop's menus
 * group them, under each group's name and with a rule between groups. An item that opens
 * something further ends in "…", a choice that is on carries a tick, and each says its key.
 */
@Composable
internal fun MoreMenu(
    paused: Boolean,
    ticked: (Shortcut) -> Boolean,
    enabled: (Shortcut) -> Boolean,
    onCommand: (Shortcut) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    val tick = stringResource(R.string.ticked)
    Box {
        IconButton(Icon.MORE, stringResource(R.string.more), { open = true })
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            MenuGroup.entries.forEachIndexed { g, group ->
                if (g > 0) HorizontalDivider()
                Text(
                    stringResource(group.title),
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 12.dp, vertical = 4.dp).semantics { heading() },
                )
                for (s in Shortcut.entries.filter { it.group == group }) {
                    val on = ticked(s)
                    val label = if (s == Shortcut.PAUSE_RESUME && paused) R.string.resume else s.label
                    DropdownMenuItem(
                        text = { Text(stringResource(label)) },
                        leadingIcon = { Box(Modifier.size(18.dp)) { if (on) Tick() } },
                        trailingIcon = keyText(s)?.let { key ->
                            { Text(key, style = MaterialTheme.typography.labelMedium) }
                        },
                        enabled = enabled(s),
                        modifier = Modifier.semantics { if (on) stateDescription = tick },
                        onClick = {
                            open = false
                            onCommand(s)
                        },
                    )
                }
            }
        }
    }
}

/** A drawn tick, for a choice that is on. */
@Composable
private fun Tick() {
    val ink = MaterialTheme.colorScheme.primary
    Canvas(Modifier.size(18.dp)) {
        val w = size.width
        val stroke = w * 0.12f
        drawLine(ink, Offset(w * 0.18f, w * 0.52f), Offset(w * 0.42f, w * 0.76f), stroke, StrokeCap.Round)
        drawLine(ink, Offset(w * 0.42f, w * 0.76f), Offset(w * 0.84f, w * 0.26f), stroke, StrokeCap.Round)
    }
}

/**
 * Keyboard Reference: every key the phone answers to from a hardware keyboard, by group, as the
 * desktop's Input settings list them. The machine's own keys are the keyboard's.
 */
@Composable
internal fun KeyboardReference(onDismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.keyboard_reference)) },
        confirmButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.close)) } },
        text = {
            Column(Modifier.heightIn(max = 440.dp).verticalScroll(rememberScrollState())) {
                for (group in MenuGroup.entries) {
                    val keyed = Shortcut.entries.filter { it.group == group && keyText(it) != null }
                    if (keyed.isEmpty()) continue
                    Text(
                        stringResource(group.title),
                        style = MaterialTheme.typography.titleSmall,
                        modifier = Modifier.padding(top = 8.dp, bottom = 2.dp).semantics { heading() },
                    )
                    for (s in keyed) {
                        Row(Modifier.fillMaxWidth().padding(vertical = 2.dp), verticalAlignment = Alignment.CenterVertically) {
                            Text(stringResource(s.label), modifier = Modifier.weight(1f))
                            Text(keyText(s)!!, style = Mono)
                        }
                    }
                }
            }
        },
    )
}
