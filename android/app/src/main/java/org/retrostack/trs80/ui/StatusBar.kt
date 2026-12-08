package org.retrostack.trs80.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.retrostack.trs80.Lamp
import org.retrostack.trs80.Status

/**
 * The readout: what the machine is, and what it is doing.
 *
 * Informational only, with one exception that earns its place — a lamp can be tapped to
 * open the part of the settings that configures it, because a person who has just noticed
 * "no floppy controller" is exactly the person who wants that switch.
 *
 * The numbers are held against the left and the lamps against the right, so neither moves
 * when the other changes length. A status bar whose contents shuffle sideways sixty times
 * a second is unreadable even when every character in it is correct.
 */
@Composable
fun StatusBar(
    status: Status,
    lamps: List<Lamp.State>,
    message: String?,
    failed: Boolean,
    onLamp: (Lamp) -> Unit,
    modifier: Modifier = Modifier,
    undo: String? = null,
    onUndo: () -> Unit = {},
) {
    val colors = MaterialTheme.colorScheme
    Row(
        modifier
            .fillMaxWidth()
            .background(colors.surface)
            .padding(horizontal = 10.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            "%.2f MHz".format(status.measuredMhz),
            style = Mono,
            color = colors.onSurfaceVariant,
            modifier = Modifier.width(72.dp),
        )
        Text(
            "%.1fs".format(status.millis / 1000.0),
            style = Mono,
            color = colors.onSurfaceVariant,
            modifier = Modifier.width(64.dp),
        )
        Text(
            "PC %04X".format(status.pc),
            style = Mono,
            color = colors.onSurfaceVariant,
            modifier = Modifier.width(68.dp),
        )

        // Offered for a few seconds after Power or a load, which threw memory away.
        if (undo != null) {
            Spacer(Modifier.width(8.dp))
            TextButton(onClick = onUndo) { Text("Undo", style = Mono) }
        }

        // Whatever happened last, truncated rather than allowed to push the lamps off the
        // edge. It is the one variable-length thing on the bar, so it is the one that has
        // to give.
        if (message != null) {
            Spacer(Modifier.width(8.dp))
            Text(
                message,
                style = Mono,
                color = if (failed) colors.error else colors.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f, fill = false),
            )
        }

        Spacer(Modifier.weight(1f))
        LampRow(lamps, onLamp)
    }
}

/** The seven lamps, in the order of the machine they describe. */
@Composable
fun LampRow(lamps: List<Lamp.State>, onLamp: (Lamp) -> Unit) {
    val dark = isSystemInDarkTheme()
    val onSurface = MaterialTheme.colorScheme.onSurface
    Row(verticalAlignment = Alignment.CenterVertically) {
        Lamp.entries.forEachIndexed { i, lamp ->
            val state = lamps.getOrElse(i) { Lamp.State(Lamp.Level.IDLE, false) }
            // Amber *replaces* the level's colour rather than blending with it: a flash
            // has to be legible over all four levels, and `Absent` is a 0.3 alpha, so a
            // blend would land somewhere different for every lamp.
            val ink = if (state.flashing) flashColor(dark)
            else lampColor(state.level, dark, onSurface)

            Box(
                Modifier
                    .size(30.dp)
                    .clickable { onLamp(lamp) }
                    .semantics { contentDescription = "${lamp.label}: ${describe(state)}" },
                contentAlignment = Alignment.Center,
            ) {
                // The lowercase lamp draws the letter rather than an icon. It was drawn
                // from a bowl and a stem first — which is what a single-storey `a` is —
                // and it simply looked worse than the letter does. There is no font
                // hazard here the way there was for the emoji this row used to be: `a` is
                // ASCII, so every font on every device has it.
                if (lamp == Lamp.LOWERCASE) {
                    Text(
                        "a",
                        color = ink,
                        fontSize = 17.sp,
                        fontFamily = FontFamily.SansSerif,
                    )
                } else {
                    Canvas(Modifier.size(20.dp)) {
                        drawIcon(iconFor(lamp), Rect(0f, 0f, size.width, size.height), ink)
                    }
                }
            }
        }
    }
}

private fun iconFor(lamp: Lamp): Icon = when (lamp) {
    Lamp.FLOPPY -> Icon.FLOPPY
    Lamp.CASSETTE -> Icon.MEDIA
    Lamp.PRINTER -> Icon.PRINTER
    Lamp.RS232 -> Icon.SERIAL
    Lamp.CLOCK -> Icon.CLOCK
    Lamp.SOUND -> Icon.SPEAKER
    // Unreachable: handled above with the letter. Kept exhaustive so that adding a lamp
    // is a compile error here rather than a blank space on the bar.
    Lamp.LOWERCASE -> Icon.KEYBOARD
}

/** What a screen reader hears, since the icon carries the whole message otherwise. */
private fun describe(state: Lamp.State): String {
    val level = when (state.level) {
        Lamp.Level.ABSENT -> "not fitted"
        Lamp.Level.IDLE -> "fitted, empty"
        Lamp.Level.LIVE -> "in use"
        Lamp.Level.ATTENTION -> "needs attention"
    }
    return if (state.flashing) "$level, busy" else level
}
