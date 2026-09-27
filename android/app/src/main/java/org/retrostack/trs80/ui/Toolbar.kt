package org.retrostack.trs80.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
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
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.log10
import kotlin.math.pow
import kotlin.math.roundToInt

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
 * right-hand edge — full screen, the debugger and the settings. It is the order of how
 * often a thing is reached for, with the two that open another screen last so they are
 * not next to Reset.
 *
 * ## Why the bar is the colour of its buttons
 *
 * A panel fill a few steps from the buttons on it reads as an unfinished strip rather
 * than as a bar. The two share `surfaceVariant`, so the toolbar is one surface.
 */
@Composable
fun Toolbar(
    paused: Boolean,
    speed: Double,
    disksDirty: Boolean,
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
    Row(
        modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.surfaceVariant)
            .padding(horizontal = 6.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconButton(Icon.POWER, "Power", onPower)
        IconButton(Icon.RESET, "Reset", onReset)
        IconButton(
            if (paused) Icon.PLAY else Icon.PAUSE,
            if (paused) "Run" else "Pause",
            onPlayPause,
        )

        Spacer(Modifier.width(10.dp))
        SpeedGroup(speed, onSpeed)
        Spacer(Modifier.width(10.dp))

        IconButton(Icon.MEDIA, "Media", onMedia)
        IconButton(Icon.SAVE_STATE, "Save", onSaveState)
        IconButton(Icon.LOAD_STATE, "Load", onLoadState)
        // Off when there is nothing to write. A button that looks ready and does nothing
        // is worse than one that says why it is not.
        IconButton(Icon.WRITE_DISKS, "Write", onWriteDisks, enabled = disksDirty)
        IconButton(Icon.CAMERA, "Shot", onScreenshot)

        Spacer(Modifier.weight(1f))

        IconButton(Icon.KEYBOARD, "Keys", onKeyboard)
        IconButton(Icon.GAMEPAD, "Pad", onPad)
        IconButton(Icon.LISTING, "Code", onEditor)
        IconButton(Icon.CHIP, "Debug", onDebug)
        IconButton(Icon.GEAR, "Setup", onSettings)
    }
}

/** A drawn icon with its caption under it — the desktop's shape, at a finger's size. */
@Composable
fun IconButton(
    icon: Icon,
    caption: String,
    onClick: () -> Unit,
    enabled: Boolean = true,
    selected: Boolean = false,
) {
    val colors = MaterialTheme.colorScheme
    val ink = when {
        !enabled -> colors.onSurfaceVariant.copy(alpha = 0.35f)
        selected -> colors.primary
        else -> colors.onSurfaceVariant
    }
    Column(
        Modifier
            .width(52.dp)
            .clip(RoundedCornerShape(8.dp))
            // 48 dp is the smallest target a finger hits reliably, and this is 52 by 54.
            // Shrinking the toolbar to fit more buttons is the single most common way a
            // phone port becomes unusable.
            .height(54.dp)
            .clickable(enabled = enabled, onClick = onClick)
            .semantics { contentDescription = caption }
            .padding(top = 6.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Canvas(Modifier.size(26.dp)) {
            drawIcon(icon, Rect(0f, 0f, size.width, size.height), ink)
        }
        Spacer(Modifier.height(2.dp))
        Text(
            caption,
            color = ink,
            fontSize = 9.sp,
            maxLines = 1,
            textAlign = TextAlign.Center,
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
@Composable
private fun SpeedGroup(speed: Double, onSpeed: (Double) -> Unit) {
    val max = speed <= 0.0
    val shown = if (max) 20.0 else speed
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(
            if (max) "Max" else "${format(shown)}x",
            style = Mono,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.width(40.dp),
            textAlign = TextAlign.End,
        )
        Spacer(Modifier.width(6.dp))
        Slider(
            value = log10(shown.coerceIn(0.1, 20.0)).toFloat(),
            onValueChange = { onSpeed(10.0.pow(it.toDouble())) },
            valueRange = -1f..log10(20.0).toFloat(),
            modifier = Modifier.width(140.dp),
            colors = SliderDefaults.colors(
                // The track has to read as a groove against a bar that is already the
                // colour of its buttons. Sharing the bar's colour makes the handle look
                // like it is floating on nothing, which is a slider nobody tries to drag.
                inactiveTrackColor = MaterialTheme.colorScheme.background,
            ),
        )
        Spacer(Modifier.width(4.dp))
        Text(
            "Max",
            style = Mono,
            color = if (max) MaterialTheme.colorScheme.primary
            else MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier
                .clip(RoundedCornerShape(4.dp))
                .clickable { onSpeed(if (max) 1.0 else 0.0) }
                .padding(horizontal = 6.dp, vertical = 6.dp),
        )
    }
}

/** One decimal below ten, none above: `0.5x`, `4x`, `20x`. */
private fun format(v: Double): String =
    if (v < 10.0 && v != v.roundToInt().toDouble()) String.format("%.1f", v)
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
