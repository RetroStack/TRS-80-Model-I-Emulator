package org.retrostack.trs80.ui

import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.retrostack.trs80.Machine
import org.retrostack.trs80.text

/**
 * The sheets: settings, media, the debugger and the game pad.
 *
 * All four are bottom sheets rather than screens, for one reason that matters more on a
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
