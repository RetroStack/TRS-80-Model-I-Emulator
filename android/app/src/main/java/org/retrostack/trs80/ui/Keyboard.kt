package org.retrostack.trs80.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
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
    val layout = remember {
        runCatching { Machine.keyboard() }
            .getOrDefault(Machine.Layout(1, emptyList(), DEAD_PALETTE))
    }
    val shifted = shift.on
    val haptics = LocalHapticFeedback.current

    Column(
        modifier
            .fillMaxWidth()
            // A thin rim of the silver case around the charcoal recess the keys sit in.
            .background(Color(layout.palette.case))
            .padding(3.dp)
            .background(Color(layout.palette.panel))
            .padding(4.dp),
        verticalArrangement = Arrangement.spacedBy(3.dp),
    ) {
        layout.rows.forEach { row ->
            // Every row is weighted against the *widest* row, not against its own width.
            // Laid out per row, each row stretches to fill the panel and the columns stop
            // lining up — which is most of what makes a drawn keyboard read as a phone
            // keypad rather than as a keyboard.
            val slack = layout.width - row.sumOf { it.units + it.indent }
            Row(
                Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(3.dp),
            ) {
                row.forEach { cap ->
                    if (cap.indent > 0) Spacer(Modifier.weight(cap.indent.toFloat()))
                    Cap(
                        cap = cap,
                        palette = layout.palette,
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
                // The bare case at the right-hand end of a row that is not the widest.
                if (slack > 0) Spacer(Modifier.weight(slack.toFloat()))
            }
        }
    }
}

/** `SHIFT` is row 7, bit 0 of the matrix. */
const val SHIFT_CODE = 56

/** One key's width, in the layout's quarter-units. */
private const val ONE_KEY = 4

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
    palette: Machine.Palette,
    shifted: Boolean,
    held: Boolean,
    modifier: Modifier,
    onDown: () -> Unit,
    onUp: () -> Unit,
) {
    var down by remember { mutableStateOf(false) }
    val lit = down || held
    // Every cap is black but ENTER, which is light grey, as on the machine.
    val enter = cap.family == Machine.Family.ENTER
    val face = when {
        lit -> Color(palette.lit)
        enter -> Color(palette.enter)
        else -> Color(palette.cap)
    }
    val legend = Color(if (enter) palette.enterLegend else palette.legend)
    // A word rather than a character: BREAK, CLEAR, ENTER, SHIFT, SPACE.
    val wordy = cap.label.length > 2
    // Both legends at once on the keys that have two, the shifted one small and above —
    // which is how the real caps are printed. The old behaviour swapped the legend in only
    // while shift was held, so `SHIFT`-`2` being `"` was invisible until after you had
    // committed to it.
    val twoLegends = cap.shifted.isNotEmpty()

    Box(
        modifier
            .height(46.dp)
            // Nearly square, with a small radius. Phone-keypad rounding is the single
            // biggest thing that stops this reading as a 1977 keyboard.
            .clip(RoundedCornerShape(3.dp))
            .drawBehind { bevel(face, Color(palette.bevelLight), Color(palette.bevelDark)) }
            .pointerInput(cap.id) {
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
            .semantics {
                contentDescription =
                    if (twoLegends) "${cap.label} ${cap.shifted}" else cap.label
            },
        contentAlignment = Alignment.Center,
    ) {
        if (twoLegends) {
            Column(
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.Center,
            ) {
                Text(
                    cap.shifted,
                    color = Color(palette.legendSmall),
                    fontSize = 9.sp,
                    maxLines = 1,
                )
                Text(
                    cap.label,
                    color = legend,
                    fontSize = 15.sp,
                    textAlign = TextAlign.Center,
                    maxLines = 1,
                )
            }
        } else {
            Text(
                cap.label,
                color = legend,
                // A word on a one-key cap is printed smaller, as BREAK and CLEAR are on the
                // machine. Never wrapped: with no shrink-to-fit here, a word too wide for its
                // cap would otherwise be cut short on a small phone with large text.
                fontSize = when {
                    !wordy -> 17.sp
                    cap.units <= ONE_KEY -> 8.sp
                    else -> 10.sp
                },
                fontWeight = if (wordy) FontWeight.Medium else FontWeight.Normal,
                textAlign = TextAlign.Center,
                maxLines = 1,
                softWrap = false,
            )
        }
    }
}

/// A moulded cap: the face, a lit top and left edge, a shaded bottom and right.
///
/// Drawn rather than built from nested `Box`es. There are 58 caps on screen and each would
/// otherwise cost two more layout nodes, measured and placed on every recomposition, for
/// two one-pixel lines.
private fun DrawScope.bevel(face: Color, light: Color, dark: Color) {
    drawRect(face)
    val w = 1.dp.toPx()
    drawLine(light, Offset(0f, 0f), Offset(size.width, 0f), w)
    drawLine(light, Offset(0f, 0f), Offset(0f, size.height), w)
    drawLine(dark, Offset(0f, size.height - w), Offset(size.width, size.height - w), w)
    drawLine(dark, Offset(size.width - w, 0f), Offset(size.width - w, size.height), w)
}

/// What to draw if the layout could not be read at all — which would mean the native library
/// failed to load, and a blank panel says that more honestly than a keyboard of black keys.
private val DEAD_PALETTE = Machine.Palette(
    case = 0xFF303030,
    panel = 0xFF303030,
    cap = 0xFF303030,
    enter = 0xFF303030,
    enterLegend = 0xFF808080,
    legend = 0xFF808080,
    legendSmall = 0xFF808080,
    bevelLight = 0xFF303030,
    bevelDark = 0xFF303030,
    lit = 0xFF505050,
)
