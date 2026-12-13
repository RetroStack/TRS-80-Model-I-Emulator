package org.retrostack.trs80.ui

import androidx.compose.foundation.background
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.geometry.Rect
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.absolutePadding
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.ui.graphics.graphicsLayer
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
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import org.retrostack.trs80.KeyLayout
import org.retrostack.trs80.Machine
import org.retrostack.trs80.Readout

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
 * The layout comes from Rust — [KeyLayout.keyboard] — so it cannot drift from the matrix,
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
// The keyboard's frame, in dp: the case rim and the recess around the keys, top and bottom
// together, and the gap between two rows. And how tall a cap can be: full size, and the least a
// finger still hits.
private const val KEYBOARD_EDGES = 14f
private const val ROW_GAP = 3f
private const val MAX_CAP = 46f
private const val MIN_CAP = 24f

/** The keyboard's height, in dp, with [rows] rows of caps [cap] dp tall. */
internal fun keyboardHeight(cap: Float, rows: Int): Float =
    KEYBOARD_EDGES + rows * cap + (rows - 1) * ROW_GAP

/** How much of the screen box the keyboard may cover, at most, while caps can still shrink. */
internal const val KEYBOARD_SHARE = 0.55f

/**
 * How tall a cap is, in dp, for a keyboard hovering over a screen box [box] dp tall.
 *
 * The keyboard is laid over the screen rather than under it, so it takes nothing from the picture:
 * docked under it, on a phone on its side, it left the picture 0 to 75 dp tall. It covers at most
 * [KEYBOARD_SHARE] of the box, down to caps a finger still hits; the row the cursor is on is lifted
 * above it whenever it covers that row.
 */
internal fun overlayCapHeight(box: Float, rows: Int): Float =
    ((box * KEYBOARD_SHARE - 0.5f - keyboardHeight(0f, rows)) / rows).coerceIn(MIN_CAP, MAX_CAP)

/**
 * Whether the keyboard is out on a first launch: not on a screen too short for the keyboard and a
 * usable picture both, which is a phone on its side. Chosen once; the toggle is kept after that.
 */
internal fun startsWithKeyboard(column: Float): Boolean = column >= 480f

/**
 * The drawn keyboard, hovering over a screen box [box] dp tall, [transparency] percent see-through.
 *
 * Every touch inside its rectangle is its own: the gaps between caps and the rim take the touch
 * rather than letting it through to the screen's long press beneath.
 */
@Composable
fun Keyboard(
    machine: Machine,
    shift: ShiftLatch,
    box: Float,
    transparency: Int,
    modifier: Modifier = Modifier,
    /** How far the keys stay in from the sides: a cutout's inset. The case runs edge to edge. */
    sides: Edges = Edges(),
) {
    val layout = remember {
        runCatching { KeyLayout.keyboard() }.getOrElse {
            Readout.failed("keyboard", it)
            KeyLayout.Layout(1, emptyList(), KeyLayout.DEAD_PALETTE)
        }
    }
    val capDp = overlayCapHeight(box, layout.rows.size.coerceAtLeast(1))
    val shifted = shift.on
    val haptics = LocalHapticFeedback.current
    val strip = with(LocalDensity.current) { EDGE_STRIP.dp.toPx() }

    Column(
        modifier
            .fillMaxWidth()
            .graphicsLayer { alpha = 1f - transparency.coerceIn(0, 50) / 100f }
            // The keyboard's rectangle is the keyboard's: a touch between caps went through to
            // the screen beneath, whose long press offers Paste.
            .pointerInput(Unit) { awaitEachGesture { awaitFirstDown(requireUnconsumed = false) } }
            // The outer keys sit a few dp from the screen's edges, where a swipe is the system's
            // Back: a strip down each side is the keyboard's instead.
            .systemGestureExclusion { edgeStrip(it.size.width.toFloat(), it.size.height.toFloat(), strip, left = true) }
            .systemGestureExclusion { edgeStrip(it.size.width.toFloat(), it.size.height.toFloat(), strip, left = false) }
            // A thin rim of the silver case around the charcoal recess the keys sit in.
            .background(Color(layout.palette.case))
            .padding(3.dp)
            .background(Color(layout.palette.panel))
            .padding(4.dp)
            // Inside the case, so the rim and the panel reach the screen's edges, and inside the
            // layer that makes it see-through, so they fade together; only the keys keep clear.
            .absolutePadding(left = sides.left.dp, right = sides.right.dp),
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
                        height = capDp,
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
                        onTap = { shift.tap(cap.code) },
                    )
                }
                // The bare case at the right-hand end of a row that is not the widest.
                if (slack > 0) Spacer(Modifier.weight(slack.toFloat()))
            }
        }
    }
}

/**
 * One side's strip of the keyboard kept from the system's edge swipes: [strip] wide, or the whole
 * keyboard if it is narrower, and the keyboard's height, in its own pixels.
 */
internal fun edgeStrip(width: Float, height: Float, strip: Float, left: Boolean): Rect {
    val w = strip.coerceAtMost(width)
    return if (left) Rect(0f, 0f, w, height) else Rect(width - w, 0f, width, height)
}

/** How wide a strip down each side of the keyboard is kept from the edge swipes, in dp. */
private const val EDGE_STRIP = 32f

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
class ShiftLatch(
    private val key: (code: Int, down: Boolean) -> Unit,
    private val tapKey: (code: Int, shiftUp: Boolean) -> Unit,
) {
    constructor(machine: Machine) : this(
        key = { code, down -> machine.key(code, down) },
        tapKey = { code, shiftUp -> machine.tap(code, shiftUp) },
    )

    var on by mutableStateOf(false)
        private set

    /** A tap on a `SHIFT` cap. */
    fun toggle() {
        on = !on
        key(SHIFT_CODE, on)
    }

    /** Let it go if it is held — when the key it modified comes up, and when the pad is used. */
    fun release() {
        if (!on) return
        on = false
        key(SHIFT_CODE, false)
    }

    /**
     * A screen reader's double-tap on a cap, which has no hold of its own: `SHIFT` latches or lets
     * go as a finger's tap does; any other key is pressed and let go by the machine once the ROM
     * has seen it, and a latched `SHIFT` comes up after it there rather than here, where it would
     * be gone before the ROM looked.
     */
    fun tap(code: Int) {
        if (code == SHIFT_CODE) {
            toggle()
            return
        }
        val latched = on
        on = false
        tapKey(code, latched)
    }

    /**
     * Forget the latch, posting nothing: the machine has just let go of every key at once.
     * Left on, the next tap on SHIFT posted the release of a key no longer held, and the
     * press after it was swallowed.
     */
    fun reset() {
        on = false
    }
}

@Composable
private fun Cap(
    cap: KeyLayout.Cap,
    height: Float,
    palette: KeyLayout.KeyPalette,
    shifted: Boolean,
    held: Boolean,
    modifier: Modifier,
    onDown: () -> Unit,
    onUp: () -> Unit,
    onTap: () -> Unit,
) {
    var down by remember { mutableStateOf(false) }
    val lit = down || held
    // Every cap is black but ENTER, which is light grey, as on the machine.
    val enter = cap.family == KeyLayout.Family.ENTER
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

    // The legends scale with the cap, so a shorter key is the same key, smaller.
    val scale = height / MAX_CAP
    Box(
        modifier
            .height(height.dp)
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
            // A screen reader's double-tap is a click with no hold, which the finger's path above
            // never saw as a press: it gets a press of its own, held until the ROM has seen it.
            // SHIFT says whether it is latched.
            .semantics {
                contentDescription =
                    if (twoLegends) "${cap.label} ${cap.shifted}" else cap.label
                role = Role.Button
                onClick {
                    onTap()
                    true
                }
                if (cap.code == SHIFT_CODE) stateDescription = if (held) "latched" else "not latched"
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
                    fontSize = drawnSize(9f * scale),
                    maxLines = 1,
                )
                Text(
                    cap.label,
                    color = legend,
                    fontSize = drawnSize(15f * scale),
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
                    !wordy -> drawnSize(17f * scale)
                    cap.units <= ONE_KEY -> drawnSize(8f * scale)
                    else -> drawnSize(10f * scale)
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
