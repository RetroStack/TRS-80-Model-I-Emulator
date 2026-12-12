package org.retrostack.trs80.ui

import kotlinx.coroutines.delay
import androidx.compose.foundation.layout.Column
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.border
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
import androidx.compose.runtime.mutableIntStateOf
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
    // Bytes a row in the dump, set once the pane's width is known: see `dumpWidth`.
    var perRow by remember { mutableIntStateOf(8) }
    var page by remember { mutableStateOf(machine.memory(memAddr, 128 / perRow, perRow, memAddr)) }
    // Read again at each new stop, when a field changes, and on a timer while it runs.
    LaunchedEffect(debuggerKey(paused, status.cycles), at, memAddr, perRow) {
        while (true) {
            debug = machine.debug()
            listing = machine.disassemble(from(), 16)
            page = machine.memory(memAddr, 128 / perRow, perRow, memAddr)
            if (machine.status.value.paused) break
            delay(DEBUGGER_MS)
        }
    }

    var registersOpen by rememberSaveable { mutableStateOf(true) }
    var listingOpen by rememberSaveable { mutableStateOf(true) }
    var memoryOpen by rememberSaveable { mutableStateOf(true) }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
    // Bytes a row in the dump: 16 where a whole line fits, else 8, read for the same 128 bytes.
    val fits = dumpWidth(maxWidth.value - FOLD_INSET, MONO_CHAR)
    LaunchedEffect(fits) { perRow = fits }
    // The disassembly and the dump side by side where both have room, as on a tablet.
    val sideBySide = maxWidth.value >= SIDE_BY_SIDE
    Column(Modifier.fillMaxWidth()) {
        // The editor's row draws the same five, as icons alone; the stop condition beside them.
        Row(Modifier.heightIn(min = 36.dp), verticalAlignment = Alignment.CenterVertically) {
            DebugControls(machine, paused, atPc = true, onAtPc = { at = "" }, compact = true)
            // A halted processor and dropped audio frames: read every frame and shown nowhere.
            debug.condition?.let {
                Text(
                    it,
                    fontSize = 12.sp,
                    color = MaterialTheme.colorScheme.error,
                    maxLines = 2,
                    modifier = Modifier.padding(start = 6.dp),
                )
            }
        }

        Fold(stringResource(R.string.registers), summary = null, open = registersOpen, onToggle = { registersOpen = !registersOpen }) {
            RegisterPills(debug.groups, debug.flash)
        }

        val listingFold: @Composable (Modifier) -> Unit = { modifier ->
            Column(modifier) {
                Fold(
                    stringResource(R.string.disassembly),
                    summary = null,
                    open = listingOpen,
                    onToggle = { listingOpen = !listingOpen },
                    // In the header rather than a row of its own inside. Hex digits only, as the
                    // memory field keeps them: any letter got in, and a field that did not read as
                    // hex silently showed PC instead.
                    trailing = {
                        HexField(at, "PC", stringResource(R.string.from_hex_blank_for_pc)) { at = hexOnly(it) }
                    },
                ) {
                    Text(listing, style = Mono, softWrap = false, modifier = Modifier.horizontalScroll(rememberScrollState()))
                }
            }
        }
        val memoryFold: @Composable (Modifier) -> Unit = { modifier ->
            Column(modifier) {
                Fold(
                    stringResource(R.string.memory),
                    summary = null,
                    open = memoryOpen,
                    onToggle = { memoryOpen = !memoryOpen },
                    trailing = { HexField(memAt, "3C00", stringResource(R.string.at_hex)) { memAt = hexOnly(it) } },
                ) {
                    // The browser's page, so the character column is the machine's own set: a
                    // graphics byte shows as the shape the screen would draw rather than as a dot.
                    Text(
                        page.rows.joinToString("\n") { row ->
                            hex4(row.addr) + "  " +
                                row.bytes.joinToString(" ") { it.toString(16).uppercase().padStart(2, '0') } +
                                "  " + row.text
                        },
                        style = DUMP,
                        softWrap = false,
                        modifier = Modifier.horizontalScroll(rememberScrollState()),
                    )
                }
            }
        }
        if (sideBySide) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listingFold(Modifier.weight(1f))
                memoryFold(Modifier.weight(1f))
            }
        } else {
            listingFold(Modifier.fillMaxWidth())
            memoryFold(Modifier.fillMaxWidth())
        }
    }
    }
}

/** The dump's type, a size under [Mono]'s, so an 8-byte line fits a phone's column whole. */
private val DUMP = Mono.copy(fontSize = 11.sp)

/** A monospaced character's width at [DUMP]'s 11 sp, near enough, in dp. */
private const val MONO_CHAR = 6.6f

/** What a fold's box and the pane's margins take from the dump's width, in dp. */
private const val FOLD_INSET = 16f

/** How wide the pane is before the disassembly and the dump go side by side, in dp. */
private const val SIDE_BY_SIDE = 640f

/**
 * How many bytes a row of the memory dump shows, in [width] dp of [char]-dp characters: 16 where a
 * whole line fits, the address, the bytes and their characters, else 8. A phone's column is 300 dp,
 * and a 16-byte line, 71 characters, wrapped into an unreadable block.
 */
internal fun dumpWidth(width: Float, char: Float): Int = if (dumpLine(16) * char <= width) 16 else 8

/** A dump line's length in characters, for [bytes] a row: the address, the bytes, their characters. */
internal fun dumpLine(bytes: Int): Int = 4 + 2 + (3 * bytes - 1) + 2 + bytes

/** An address field in a fold's header: four hex digits, 76 by 32 dp, [blank] while empty. */
@Composable
private fun HexField(value: String, blank: String, label: String, onChange: (String) -> Unit) {
    val colors = MaterialTheme.colorScheme
    val digits = Mono.copy(color = colors.onSurface, fontSize = 13.sp)
    BasicTextField(
        value = value,
        onValueChange = onChange,
        singleLine = true,
        textStyle = digits,
        cursorBrush = SolidColor(colors.primary),
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Characters, autoCorrectEnabled = false),
        modifier = Modifier.width(76.dp).height(32.dp).semantics { contentDescription = label },
        decorationBox = { inner ->
            Box(
                Modifier.border(1.dp, colors.outline, RoundedCornerShape(6.dp)).padding(horizontal = 8.dp),
                contentAlignment = Alignment.CenterStart,
            ) {
                if (value.isEmpty()) Text(blank, style = digits.copy(color = colors.onSurfaceVariant))
                inner()
            }
        },
    )
}
