package org.retrostack.trs80.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import org.retrostack.trs80.Machine

/**
 * The machine's own keyboard, drawn.
 *
 * ## Why not the system keyboard
 *
 * A Model I has no lowercase without the modification, no Escape, no function keys and no
 * Backspace — `←` is the backspace, `@` sits where a modern keyboard puts `'`, and `BREAK`
 * is how a program is stopped. A QWERTY overlay hides every one of those and leaves
 * someone pressing `SHIFT`-`2` expecting `@` and getting `"`. It also has no `BREAK` at
 * all, which means a runaway program cannot be stopped.
 *
 * The layout comes from Rust — [Machine.keyboard] — so it cannot drift from the matrix,
 * and the app decides only how a cap looks.
 *
 * ## Shift is held, not toggled
 *
 * `SHIFT` is a position in the matrix, and the ROM reads the whole matrix and debounces
 * it. So it is posted down and up like any other key. It is *also* latching here, because
 * a phone has one finger free and holding shift with the other is not practical: tapping
 * it holds it down until the next key comes back up, which is what a sticky-keys setting
 * does on every desktop.
 *
 * ## Press and release, not click
 *
 * `detectTapGestures` with `onPress` gives the down and the up separately, which is what
 * a key needs: a game reading the matrix wants to know how long a key was held, and a
 * click event has already thrown that away.
 */
@Composable
fun Keyboard(machine: Machine, shift: ShiftLatch, modifier: Modifier = Modifier) {
    val rows = remember { runCatching { Machine.keyboard() }.getOrDefault(emptyList()) }
    val shifted = shift.on
    val haptics = LocalHapticFeedback.current

    Column(
        modifier
            .fillMaxWidth()
            .background(MaterialTheme.colorScheme.surfaceVariant)
            .padding(horizontal = 4.dp, vertical = 4.dp),
        verticalArrangement = Arrangement.spacedBy(3.dp),
    ) {
        rows.forEach { row ->
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(3.dp),
            ) {
                row.forEach { cap ->
                    Cap(
                        cap = cap,
                        shifted = shifted,
                        held = shifted && cap.code == SHIFT_CODE,
                        modifier = Modifier.weight(cap.units.toFloat()),
                        onDown = {
                            haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                            if (cap.code == SHIFT_CODE) {
                                // Latching: a tap holds it, a second tap lets it go.
                                shift.toggle()
                            } else {
                                machine.key(cap.code, true)
                            }
                        },
                        onUp = {
                            if (cap.code != SHIFT_CODE) {
                                machine.key(cap.code, false)
                                // The latch releases with the key it modified, which is
                                // what makes one finger enough.
                                shift.release()
                            }
                        },
                    )
                }
            }
        }
    }
}

/** `SHIFT` is row 7, bit 0 of the matrix. */
const val SHIFT_CODE = 56

/**
 * The sticky `SHIFT` the drawn keyboard latches, held outside the keyboard so that the game
 * pad can clear it too.
 *
 * It used to be a `remember` inside [Keyboard], which made it unreachable from anywhere else
 * in the tree. That is a problem the moment a second control exists: the pad posts on its own
 * plane of the matrix, but `SHIFT` on the keyboard's plane is wire-OR'd in just the same, so a
 * pad button pressed while shift was latched would send SHIFT plus that key and leave the
 * latch on indefinitely — nothing but a *keyboard* cap coming up ever released it.
 */
class ShiftLatch(private val machine: Machine) {
    var on by mutableStateOf(false)
        private set

    /** A tap on a `SHIFT` cap. */
    fun toggle() {
        on = !on
        machine.key(SHIFT_CODE, on)
    }

    /** Let it go if it is held — when the key it modified comes up, and when the pad is used. */
    fun release() {
        if (!on) return
        on = false
        machine.key(SHIFT_CODE, false)
    }
}

@Composable
private fun Cap(
    cap: Machine.Cap,
    shifted: Boolean,
    held: Boolean,
    modifier: Modifier,
    onDown: () -> Unit,
    onUp: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    var down by remember { mutableStateOf(false) }
    val lit = down || held
    // What is printed: the shifted legend when shift is held and there is one to show.
    val text = if (shifted && cap.shifted.isNotEmpty()) cap.shifted else cap.label
    val wordy = text.length > 2

    Box(
        modifier
            .height(46.dp)
            .clip(RoundedCornerShape(6.dp))
            .background(if (lit) colors.primary else colors.surface)
            .pointerInput(cap.code) {
                detectTapGestures(
                    onPress = {
                        down = true
                        onDown()
                        // Waits for the finger to lift *or* to be cancelled by a scroll,
                        // and releases either way. Without the cancel branch, a key under
                        // a finger that slid off stays down for ever.
                        tryAwaitRelease()
                        down = false
                        onUp()
                    }
                )
            }
            .semantics { contentDescription = cap.label },
        contentAlignment = Alignment.Center,
    ) {
        Text(
            text,
            color = if (lit) colors.onPrimary else colors.onSurface,
            fontSize = if (wordy) 10.sp else 16.sp,
            fontWeight = if (wordy) FontWeight.Medium else FontWeight.Normal,
            textAlign = TextAlign.Center,
            maxLines = 1,
        )
    }
}
