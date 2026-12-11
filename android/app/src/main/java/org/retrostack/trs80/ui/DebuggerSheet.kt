package org.retrostack.trs80.ui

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
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import org.retrostack.trs80.Machine
import androidx.compose.ui.res.stringResource
import org.retrostack.trs80.R
import org.retrostack.trs80.text

/**
 * What the debugger's reads are keyed on: the stop the machine is at, which a Step moves though
 * the machine stays paused, or null while it runs, when they are read on a timer instead.
 */
internal fun debuggerKey(paused: Boolean, cycles: Long): Long? = cycles.takeIf { paused }

/** How often the debugger reads the machine again while it runs, in milliseconds. */
private const val DEBUGGER_MS = 250L

/**
 * The inspector's Debugger pane.
 *
 * Registers, a disassembly window and a memory window, refreshed while the machine runs
 * — which is only safe because every read goes through `peek`, the machine's `&self` path.
 * A reader that went through the CPU's path would acknowledge interrupts and consume the
 * floppy's data register just by being open, so opening the debugger to find out why a
 * driver was stuck would be what stopped it.
 */
@Composable
fun DebuggerPane(machine: Machine) {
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

    var registersOpen by rememberSaveable { mutableStateOf(true) }
    var listingOpen by rememberSaveable { mutableStateOf(true) }
    var memoryOpen by rememberSaveable { mutableStateOf(true) }
    Column(Modifier.fillMaxWidth()) {
        // The editor's strip draws the same five, in a row.
        Row(verticalAlignment = Alignment.CenterVertically) {
            DebugControls(machine, paused, atPc = true, onAtPc = { at = "" })
        }
        // A halted processor and dropped audio frames: read every frame and shown nowhere.
        debug.condition?.let { Text(it, fontSize = 12.sp, color = MaterialTheme.colorScheme.error) }

        Fold(stringResource(R.string.registers), summary = null, open = registersOpen, onToggle = { registersOpen = !registersOpen }) {
            RegisterPills(debug.groups, debug.flash)
        }

        Fold(stringResource(R.string.disassembly), summary = null, open = listingOpen, onToggle = { listingOpen = !listingOpen }) {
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
        }

        Fold(stringResource(R.string.memory), summary = null, open = memoryOpen, onToggle = { memoryOpen = !memoryOpen }) {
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
        }
    }
}
