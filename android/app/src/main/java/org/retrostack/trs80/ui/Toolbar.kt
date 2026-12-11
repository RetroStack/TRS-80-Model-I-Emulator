package org.retrostack.trs80.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.minimumInteractiveComponentSize
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.getValue
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.DropdownMenu
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.foundation.layout.heightIn
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.log10
import kotlin.math.pow
import kotlin.math.roundToInt
import java.util.Locale
import androidx.compose.ui.res.stringResource
import org.retrostack.trs80.R

/**
 * The bar of things that do something.
 *
 * The rule that decides what is up here and what is on the status bar at the bottom: the
 * top is **controls**, the bottom is a **readout**. A person reaching for Reset should
 * not have to look at a row that is otherwise a list of numbers, and a number that
 * changes sixty times a second should not sit between two buttons.
 *
 * ## The order
 *
 * Power, Reset, Pause, then the speed, then the media group, then — held against the
 * right-hand edge — the keyboard, the pad, the assembler, the debugger and the settings. It is
 * the order of how
 * often a thing is reached for, with the two that open another screen last so they are
 * not next to Reset.
 *
 * ## Why the bar is the colour of its buttons
 *
 * A panel fill a few steps from the buttons on it reads as an unfinished strip rather
 * than as a bar. The two share `surfaceVariant`, so the toolbar is one surface.
 */
/**
 * The actions that can move into More when the bar is too short for them, in the order they go:
 * least reached for first. Power, Reset, Pause and Settings always stay on the bar.
 */
enum class Tool(val icon: Icon, val caption: String, val label: String) {
    SHOT(Icon.CAMERA, "Shot", "Screenshot"),
    WRITE(Icon.WRITE_DISKS, "Write", "Write disks back"),
    LOAD(Icon.LOAD_STATE, "Load", "Load State"),
    SAVE(Icon.SAVE_STATE, "Save", "Save State"),
    DEBUG(Icon.CHIP, "Debug", "Debugger"),
    PAD(Icon.GAMEPAD, "Pad", "Game pad settings"),
    CODE(Icon.LISTING, "Code", "Assembler"),
    KEYS(Icon.KEYBOARD, "Keys", "Drawn keyboard"),
    MEDIA(Icon.MEDIA, "Media", "Media: disks and tapes"),
}

/**
 * How the bar fits a width: [compactSpeed] when the slider gives way to a menu of speeds, and
 * [more] the actions moved into the More menu.
 */
internal data class ToolbarPlan(val compactSpeed: Boolean, val more: List<Tool>)

// What the bar's pieces take, in dp: a button, the bar's two edges, the two gaps around the
// speed, and the speed as a slider or as a chip.
private const val BUTTON = 52f
private const val EDGES = 12f
private const val GAPS = 20f
private const val SPEED_FULL = 250f
private const val SPEED_CHIP = 64f
private const val ALWAYS = 4

/** The width [plan] needs, in dp. */
internal fun toolbarWidth(plan: ToolbarPlan): Float {
    val buttons = ALWAYS + Tool.entries.size - plan.more.size + if (plan.more.isEmpty()) 0 else 1
    return EDGES + GAPS + buttons * BUTTON + if (plan.compactSpeed) SPEED_CHIP else SPEED_FULL
}

/**
 * How the bar fits [width] dp. The bar needed about 930 dp and a phone on its side has 640 to
 * 915, so Compose squeezed Setup and its neighbours to nothing. Now the slider gives way first,
 * then actions move into More, least used first: nothing is dropped, and nothing is made smaller
 * than a finger.
 */
internal fun toolbarPlan(width: Float): ToolbarPlan {
    val full = ToolbarPlan(compactSpeed = false, more = emptyList())
    if (toolbarWidth(full) <= width) return full
    for (moved in 0..Tool.entries.size) {
        val plan = ToolbarPlan(compactSpeed = true, more = Tool.entries.take(moved))
        if (toolbarWidth(plan) <= width) return plan
    }
    return ToolbarPlan(compactSpeed = true, more = Tool.entries.toList())
}

/**
 * Whether [tool] has something to act on: Write a disk with changes, Load a quick save. A button
 * that looks ready and does nothing is worse than one that says why it is not.
 */
fun toolEnabled(tool: Tool, disksDirty: Boolean, quickSaved: Boolean): Boolean = when (tool) {
    Tool.WRITE -> disksDirty
    Tool.LOAD -> quickSaved
    else -> true
}

/**
 * Whether [tool] is on, for the two that stay on: Keys while the drawn keyboard is out, and Pad
 * while the game pad is. Null for the rest, which act and are done. Keys never said it was on to
 * a screen reader, and only the colour said so to anyone.
 */
fun toolSelected(tool: Tool, keyboardOpen: Boolean, padOn: Boolean): Boolean? = when (tool) {
    Tool.KEYS -> keyboardOpen
    Tool.PAD -> padOn
    else -> null
}

/** The speed as a screen reader says it: the slider's position read as a percent meant nothing. */
fun speedSays(speed: Double): String = if (speed <= 0.0) "Max" else "${format(speed)}x"

@Composable
fun Toolbar(
    paused: Boolean,
    speed: Double,
    disksDirty: Boolean,
    quickSaved: Boolean,
    keyboardOpen: Boolean,
    padOn: Boolean,
    onPower: () -> Unit,
    onReset: () -> Unit,
    onPlayPause: () -> Unit,
    onSpeed: (Double) -> Unit,
    onMedia: () -> Unit,
    onSaveState: () -> Unit,
    onLoadState: () -> Unit,
    onWriteDisks: () -> Unit,
    onScreenshot: () -> Unit,
    onKeyboard: () -> Unit,
    onPad: () -> Unit,
    onEditor: () -> Unit,
    onDebug: () -> Unit,
    onSettings: () -> Unit,
    modifier: Modifier = Modifier,
) {
    fun action(tool: Tool): () -> Unit = when (tool) {
        Tool.SHOT -> onScreenshot
        Tool.WRITE -> onWriteDisks
        Tool.LOAD -> onLoadState
        Tool.SAVE -> onSaveState
        Tool.DEBUG -> onDebug
        Tool.PAD -> onPad
        Tool.CODE -> onEditor
        Tool.KEYS -> onKeyboard
        Tool.MEDIA -> onMedia
    }
    fun enabled(tool: Tool) = toolEnabled(tool, disksDirty, quickSaved)

    BoxWithConstraints(modifier.fillMaxWidth()) {
        val plan = toolbarPlan(maxWidth.value)
        @Composable
        fun Shown(tool: Tool) {
            if (tool !in plan.more) {
                IconButton(
                    tool.icon,
                    tool.caption,
                    action(tool),
                    enabled(tool),
                    selected = toolSelected(tool, keyboardOpen, padOn),
                    label = tool.label,
                )
            }
        }
        Row(
            Modifier
                .fillMaxWidth()
                .background(MaterialTheme.colorScheme.surfaceVariant)
                .padding(horizontal = 6.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconButton(Icon.POWER, stringResource(R.string.power), onPower, label = stringResource(R.string.power_off_and_on))
            IconButton(Icon.RESET, stringResource(R.string.reset), onReset, label = stringResource(R.string.reset_button))
            // Resume, as the desktop and the debug controls say it: it was Run here.
            IconButton(
                if (paused) Icon.PLAY else Icon.PAUSE,
                if (paused) "Resume" else "Pause",
                onPlayPause,
            )

            Spacer(Modifier.width(10.dp))
            if (plan.compactSpeed) SpeedChip(speed, onSpeed) else SpeedGroup(speed, onSpeed)
            Spacer(Modifier.width(10.dp))

            listOf(Tool.MEDIA, Tool.SAVE, Tool.LOAD, Tool.WRITE, Tool.SHOT).forEach { Shown(it) }

            Spacer(Modifier.weight(1f))

            listOf(Tool.KEYS, Tool.PAD, Tool.CODE, Tool.DEBUG).forEach { Shown(it) }
            if (plan.more.isNotEmpty()) {
                MoreMenu(plan.more.reversed(), ::action, ::enabled)
            }
            IconButton(Icon.GEAR, stringResource(R.string.settings), onSettings)
        }
    }
}

/** The actions that did not fit, behind one button, each still at a finger's size. */
@Composable
private fun MoreMenu(tools: List<Tool>, action: (Tool) -> () -> Unit, enabled: (Tool) -> Boolean) {
    var open by remember { mutableStateOf(false) }
    val ink = MaterialTheme.colorScheme.onSurfaceVariant
    Box {
        IconButton(Icon.MORE, stringResource(R.string.more), { open = true })
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            tools.forEach { tool ->
                DropdownMenuItem(
                    text = { Text(tool.label) },
                    leadingIcon = {
                        Canvas(Modifier.size(22.dp)) {
                            drawIcon(tool.icon, Rect(0f, 0f, size.width, size.height), ink)
                        }
                    },
                    enabled = enabled(tool),
                    onClick = {
                        open = false
                        action(tool)()
                    },
                )
            }
        }
    }
}

/** The speeds the chip offers when there is no room for the slider. */
private val PRESETS = listOf(0.25, 0.5, 1.0, 2.0, 4.0, 10.0, 20.0, 0.0)

/** The speed as a chip that opens a menu of speeds, for a bar too short for the slider. */
@Composable
private fun SpeedChip(speed: Double, onSpeed: (Double) -> Unit) {
    var open by remember { mutableStateOf(false) }
    fun label(v: Double) = if (v <= 0.0) "Max" else "${format(v)}x"
    Box {
        Text(
            label(speed),
            style = Mono,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
            modifier = Modifier
                .width(SPEED_CHIP.dp)
                .height(48.dp)
                .clip(RoundedCornerShape(8.dp))
                .clickable { open = true }
                .semantics { contentDescription = "Speed ${label(speed)}" }
                .padding(top = 14.dp),
        )
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            PRESETS.forEach { v ->
                DropdownMenuItem(
                    text = { Text(label(v)) },
                    onClick = {
                        open = false
                        onSpeed(v)
                    },
                )
            }
        }
    }
}

/** A drawn icon with its caption under it — the desktop's shape, at a finger's size. */
@Composable
fun IconButton(
    icon: Icon,
    caption: String,
    onClick: () -> Unit,
    enabled: Boolean = true,
    selected: Boolean? = null,
    // What a screen reader says: the caption is a 9 sp word that fits under the icon, and
    // "Shot" or "Write" alone said little.
    label: String = caption,
) {
    val colors = MaterialTheme.colorScheme
    val on = selected == true
    val ink = when {
        !enabled -> colors.onSurfaceVariant.copy(alpha = 0.35f)
        on -> colors.primary
        else -> colors.onSurfaceVariant
    }
    Column(
        Modifier
            .width(52.dp)
            .clip(RoundedCornerShape(8.dp))
            // A button that stays on says so by a shape as well as the colour.
            .background(if (on) colors.primary.copy(alpha = 0.14f) else Color.Transparent)
            // 48 dp is the smallest target a finger hits reliably, and this is 52 by 54.
            // Shrinking the toolbar to fit more buttons is the single most common way a
            // phone port becomes unusable. At least that tall, and taller for a caption the
            // font scale has grown.
            .heightIn(min = 54.dp)
            .clickable(enabled = enabled, onClick = onClick)
            .semantics {
                contentDescription = label
                role = Role.Button
                // Only for a button that stays on; the rest have no selected state to report.
                if (selected != null) this.selected = selected
            }
            .padding(top = 6.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Canvas(Modifier.size(26.dp)) {
            drawIcon(icon, Rect(0f, 0f, size.width, size.height), ink)
        }
        Spacer(Modifier.height(2.dp))
        // 11 sp, and cut short rather than clipped: at 9 sp it was hard to read, and at twice the
        // font scale it ran out of its 52 dp.
        Text(
            caption,
            color = ink,
            fontSize = 11.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            textAlign = TextAlign.Center,
            modifier = Modifier.padding(horizontal = 2.dp, vertical = 2.dp),
        )
    }
}

/**
 * The speed control: a logarithmic slider from a tenth to twenty times, and a Max detent.
 *
 * Logarithmic because the useful range is not linear — the difference between 1x and 2x
 * matters and the difference between 18x and 20x does not — and a linear slider spends
 * nine tenths of its travel above 2x.
 *
 * `0.0` is Max, which is past the end of the slider rather than on it: an emulator
 * running as fast as it can is a different mode, not a faster speed, and putting it on
 * the scale means it can be reached by accident with a thumb.
 */
/** The speed slider's ends: the host's `Speed::SLIDER_LOW` and `SLIDER_HIGH`, pinned by a test. */
internal const val SLIDER_LOW = 0.1
internal const val SLIDER_HIGH = 20.0

@Composable
private fun SpeedGroup(speed: Double, onSpeed: (Double) -> Unit) {
    val max = speed <= 0.0
    val shown = if (max) SLIDER_HIGH else speed
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(
            if (max) "Max" else "${format(shown)}x",
            style = Mono,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.width(40.dp),
            textAlign = TextAlign.End,
        )
        Spacer(Modifier.width(6.dp))
        val speedName = stringResource(R.string.speed)
        Slider(
            value = log10(shown.coerceIn(SLIDER_LOW, SLIDER_HIGH)).toFloat(),
            onValueChange = { onSpeed(10.0.pow(it.toDouble())) },
            valueRange = log10(SLIDER_LOW).toFloat()..log10(SLIDER_HIGH).toFloat(),
            modifier = Modifier
                .width(140.dp)
                .semantics {
                    contentDescription = speedName
                    stateDescription = speedSays(speed)
                },
            colors = SliderDefaults.colors(
                // The track has to read as a groove against a bar that is already the
                // colour of its buttons. Sharing the bar's colour makes the handle look
                // like it is floating on nothing, which is a slider nobody tries to drag.
                inactiveTrackColor = MaterialTheme.colorScheme.background,
            ),
        )
        Spacer(Modifier.width(4.dp))
        val maxName = stringResource(R.string.max_speed)
        Text(
            stringResource(R.string.max),
            style = Mono,
            color = if (max) MaterialTheme.colorScheme.primary
            else MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier
                // A finger's size to tap: the word alone was about 34 by 28.
                .minimumInteractiveComponentSize()
                .clip(RoundedCornerShape(4.dp))
                // A switch, on at Max: a tap there goes back to 1x.
                .toggleable(value = max, role = Role.Switch) { onSpeed(if (max) 1.0 else 0.0) }
                .semantics { contentDescription = maxName }
                .padding(horizontal = 10.dp, vertical = 12.dp),
            textAlign = TextAlign.Center,
        )
    }
}

/** One decimal below ten, none above: `0.5x`, `4x`, `20x`. */
private fun format(v: Double): String =
    if (v < 10.0 && v != v.roundToInt().toDouble()) String.format(Locale.ROOT, "%.1f", v)
    else v.roundToInt().toString()

/** A thin rule under the toolbar, so the bar and the tube do not bleed into each other. */
@Composable
fun BarRule() {
    Box(
        Modifier
            .fillMaxWidth()
            .height(1.dp)
            .background(MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.20f))
    )
}

/** Spacing used by both bars, so they line up. */
val BarPadding = Arrangement.spacedBy(2.dp)
