package org.retrostack.trs80.ui

import androidx.compose.foundation.selection.toggleable
import kotlinx.coroutines.delay
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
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
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import org.retrostack.trs80.Machine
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
