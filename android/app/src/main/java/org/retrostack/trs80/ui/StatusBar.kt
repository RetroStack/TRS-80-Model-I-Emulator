package org.retrostack.trs80.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.PlainTooltip
import androidx.compose.material3.TooltipBox
import androidx.compose.material3.TooltipDefaults
import androidx.compose.material3.rememberTooltipState
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.retrostack.trs80.Lamp
import org.retrostack.trs80.Machine
import org.retrostack.trs80.Status
import java.util.Locale
import androidx.compose.ui.res.stringResource
import org.retrostack.trs80.R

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
    onMessage: () -> Unit = {},
    /** The window's bottom inset, and the part of it a one-line bar must still clear (see [statusBottom]). */
    safeBottom: Float = 0f,
    hardBottom: Float = 0f,
) {
    val colors = MaterialTheme.colorScheme
    // One line of 12 sp text and lamps drawn at 20, so the bar is as tall as a lamp's box and no
    // taller: 56 dp, when each lamp was a 48 dp square, of which a phone on its side has none to
    // spare. Where the window is too narrow for all of it on one line, the lamps take a line of
    // their own under the readouts rather than running off the edge.
    BoxWithConstraints(modifier.fillMaxWidth().background(colors.surface)) {
        val oneLine = statusOnOneLine(maxWidth.value)
        // On one line it sits on the bottom edge beside a gesture handle; the background fills
        // whatever it does keep clear of.
        val bottom = statusBottom(oneLine, safeBottom, hardBottom)
        Column(Modifier.padding(horizontal = BAR_EDGE.dp, vertical = 2.dp).padding(bottom = bottom.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Readouts(status, message, failed, undo, onUndo, onMessage)
                if (oneLine) LampRow(lamps, onLamp)
            }
            if (!oneLine) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                    LampRow(lamps, onLamp)
                }
            }
        }
    }
}

/** A lamp's box, in dp: a little wider than tall, since the bar has width to spare and not height. */
internal const val LAMP_W = 40f
internal const val LAMP_H = 28f

/** The three readouts' widths, in dp, each held so that nothing moves as the numbers change. */
internal const val MHZ_W = 62f
internal const val SECONDS_W = 56f
internal const val PC_W = 60f

/** The bar's side padding, in dp. */
internal const val BAR_EDGE = 10f

/** The least of a message worth showing beside the lamps, in dp. */
internal const val MESSAGE_LEAST = 32f

/** What the status bar needs, in dp, to hold the readouts, some message and the lamps on one line. */
internal fun statusOnOneLine(width: Float): Boolean =
    width >= MHZ_W + SECONDS_W + PC_W + Lamp.entries.size * LAMP_W + 2 * BAR_EDGE + MESSAGE_LEAST

/** The numbers, the undo and the last message: the part of the bar that is not lamps. */
@Composable
private fun RowScope.Readouts(
    status: Status,
    message: String?,
    failed: Boolean,
    undo: String?,
    onUndo: () -> Unit,
    onMessage: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    // One stop for TalkBack rather than three: the speed, the time and where the processor is.
    Row(Modifier.semantics(mergeDescendants = true) {}) {
        Text(
            mhz(status.measuredMhz),
            style = Mono,
            color = colors.onSurfaceVariant,
            modifier = Modifier.widthIn(min = MHZ_W.dp),
        )
        Text(
            seconds(status.millis),
            style = Mono,
            color = colors.onSurfaceVariant,
            modifier = Modifier.widthIn(min = SECONDS_W.dp),
        )
        Text(
            "PC %04X".format(status.pc),
            style = Mono,
            color = colors.onSurfaceVariant,
            modifier = Modifier.widthIn(min = PC_W.dp),
        )
    }

    // Offered for a few seconds after Power or a load, which threw memory away. A word that can
    // be tapped rather than a Material button: a button is 48 dp tall at the least, and the bar
    // grew by half again for the ten seconds Undo was offered.
    if (undo != null) {
        Spacer(Modifier.width(8.dp))
        Text(
            stringResource(R.string.undo),
            style = Mono,
            color = colors.primary,
            modifier = Modifier
                .clickable(role = Role.Button, onClick = onUndo)
                .padding(horizontal = 6.dp, vertical = 4.dp),
        )
    }

    // Whatever happened last, truncated rather than allowed to push the lamps off the
    // edge. It is the one variable-length thing on the bar, so it is the one that has
    // to give. It takes all the room the lamps leave: it shared it with the gap beside the
    // lamps, which left it about 24 characters. A tap opens the recent messages, where the
    // whole of it can be read and copied, and TalkBack reads each new one as it arrives.
    if (message != null) {
        Spacer(Modifier.width(8.dp))
        Text(
            shown(message, failed),
            style = Mono,
            color = if (failed) colors.error else colors.onSurfaceVariant,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier
                .weight(1f)
                .clickable(onClickLabel = stringResource(R.string.show_recent_messages), onClick = onMessage)
                .semantics { liveRegion = LiveRegionMode.Polite },
        )
    } else {
        Spacer(Modifier.weight(1f))
    }
}

/**
 * A message as the bar and the messages dialog show it: a failure says so in words as well as
 * in colour, for a reader who cannot tell the colours apart, and on the clipboard.
 */
internal fun shown(text: String, failed: Boolean): String = if (failed) "Error: $text" else text

/** How long ago, from a span of [System.nanoTime], in the largest unit that is at least one. */
internal fun ago(nanos: Long): String {
    val s = maxOf(0L, nanos) / 1_000_000_000L
    return when {
        s == 0L -> "just now"
        s < 60 -> "$s s ago"
        s < 3600 -> "${s / 60} min ago"
        else -> "${s / 3600} h ago"
    }
}

/** Every message as plain text, newest first, each saying how long ago it was. */
internal fun messagesText(history: List<Machine.Message>, now: Long): String =
    history.asReversed().joinToString("\n") { "${shown(it.text, it.failed)} (${ago(now - it.at)})" }

/**
 * The recent messages, newest first, each in full, with Copy for a bug report. The bar holds
 * one line of the newest, and each one replaced the last without a trace.
 */
@Composable
fun MessagesDialog(history: List<Machine.Message>, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val now = System.nanoTime()
    AlertDialog(
        onDismissRequest = onDismiss,
        confirmButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.close)) } },
        dismissButton = {
            TextButton(
                onClick = {
                    val board = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                    board?.setPrimaryClip(ClipData.newPlainText("TRS-80 messages", messagesText(history, now)))
                },
                enabled = history.isNotEmpty(),
            ) { Text(stringResource(R.string.copy)) }
        },
        title = { Text(stringResource(R.string.recent_messages)) },
        text = {
            Column(
                Modifier
                    .fillMaxWidth()
                    .heightIn(max = 380.dp)
                    .verticalScroll(rememberScrollState()),
            ) {
                if (history.isEmpty()) Text(stringResource(R.string.nothing_has_been_said_yet))
                history.asReversed().forEach { m ->
                    Text(
                        ago(now - m.at),
                        fontSize = 11.sp,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(top = 8.dp),
                    )
                    Text(
                        shown(m.text, m.failed),
                        color = if (m.failed) MaterialTheme.colorScheme.error
                        else MaterialTheme.colorScheme.onSurface,
                    )
                }
            }
        },
    )
}

/**
 * What a long press on a lamp shows: its state in words, and for the speaker what a tap does.
 * The colours were all a lamp had.
 */
internal fun lampTip(lamp: Lamp, state: Lamp.State): String = when (lamp) {
    Lamp.SOUND -> if (state.level == Lamp.Level.LIVE) {
        "Sound on: tap to turn it off"
    } else {
        "Sound off: tap to turn it on"
    }
    else -> "${lamp.label.replaceFirstChar { it.uppercase() }}: ${lamp.words(state)}"
}

/** The seven lamps, in the order of the machine they describe. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun LampRow(lamps: List<Lamp.State>, onLamp: (Lamp) -> Unit) {
    val dark = isSystemInDarkTheme()
    val onSurface = MaterialTheme.colorScheme.onSurface
    Row(verticalAlignment = Alignment.CenterVertically) {
        Lamp.entries.forEachIndexed { i, lamp ->
            val state = lamps.getOrElse(i) { Lamp.State(Lamp.Level.IDLE, false) }
            val soundName = stringResource(R.string.sound_lamp)
            // Amber *replaces* the level's colour rather than blending with it: a flash
            // has to be legible over all four levels, and `Absent` is a 0.3 alpha, so a
            // blend would land somewhere different for every lamp.
            val ink = if (state.flashing) flashColor(dark)
            else lampColor(state.level, dark, onSurface)

            // The speaker lamp is a switch, and a screen reader says so with its state; every
            // other lamp opens what it is about, and says what that is.
            val target = if (lamp == Lamp.SOUND) {
                Modifier
                    .toggleable(
                        value = state.level == Lamp.Level.LIVE,
                        role = Role.Switch,
                        onValueChange = { onLamp(lamp) },
                    )
                    .semantics { contentDescription = soundName }
            } else {
                Modifier
                    .clickable(
                        onClickLabel = if (lamp.section == Lamp.Section.STORAGE) "open Media" else "open Settings",
                    ) { onLamp(lamp) }
                    .semantics { contentDescription = "${lamp.label}: ${lamp.words(state)}" }
            }
            // A long press shows the words, for anyone who cannot tell the colours apart.
            TooltipBox(
                positionProvider = TooltipDefaults.rememberPlainTooltipPositionProvider(),
                tooltip = { PlainTooltip { Text(lampTip(lamp, state)) } },
                state = rememberTooltipState(),
            ) {
                // As tall as the bar and a little wider: the bar has width to spare, not height.
                Box(
                    Modifier
                        .size(width = LAMP_W.dp, height = LAMP_H.dp)
                        .then(target),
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
                            fontSize = drawnSize(17f),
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

/** The measured speed, with a dot whatever the phone's locale, as iOS writes it. */
internal fun mhz(v: Double): String = "%.2f MHz".format(Locale.ROOT, v)

/** Emulated time in seconds, likewise. */
internal fun seconds(millis: Double): String = "%.1fs".format(Locale.ROOT, millis / 1000.0)
