package org.retrostack.trs80.ui

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.res.stringResource
import org.retrostack.trs80.R

/**
 * What the first launch says, once. The machine asks MEM SIZE? and waits, and nothing said what
 * to press or where software comes from. The Media button is named by its own caption, so the
 * two cannot come apart.
 */
internal fun firstRunTip(): String =
    "Press ENTER at MEM SIZE? to start BASIC. Tapes, disks and programs are under " +
        "${Tool.MEDIA.caption}."

/** The first-run tip, over the foot of the screen until it is dismissed. */
@Composable
fun FirstRunTip(onDismiss: () -> Unit, modifier: Modifier = Modifier) {
    Surface(
        modifier.padding(12.dp),
        shape = MaterialTheme.shapes.medium,
        color = MaterialTheme.colorScheme.surfaceVariant,
        tonalElevation = 3.dp,
    ) {
        Row(Modifier.padding(start = 12.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                firstRunTip(),
                Modifier.weight(1f, fill = false),
                style = MaterialTheme.typography.bodySmall,
            )
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.got_it)) }
        }
    }
}
