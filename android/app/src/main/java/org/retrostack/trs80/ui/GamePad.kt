package org.retrostack.trs80.ui

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.runtime.Composable
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import org.retrostack.trs80.KeyLayout
import org.retrostack.trs80.Machine
import kotlin.math.abs
import kotlin.math.min
import kotlin.math.roundToInt
import androidx.compose.ui.res.stringResource
import org.retrostack.trs80.Pad
import org.retrostack.trs80.R

/**
 * A two-handed game pad, drawn over the screen.
 *
 * A joystick under the left thumb for the arrow keys, and two buttons under the right for
 * whatever the game uses to fire — `SPACE` and `CLEAR` unless they have been changed.
 *
 * ## It does not work out which key the thumb is on
 *
 * Every gesture goes straight to Rust as a position, and what comes back is what is held.
 * The dead zone, the eight sectors and the hysteresis that stops a thumb on a boundary
 * chattering the matrix are all in `pad.rs`, where a test can reach them without a device in
 * anyone's hand. Drawn held state comes from [Machine.padLit] for the same reason: it is what
 * was actually posted, including the second key of a diagonal, which nothing here would know
 * about.
 *
 * ## It posts on a plane of its own
 *
 * The pad and the drawn keyboard both have arrows and both have `SPACE`. Posting as one
 * source, a thumb lifting off the pad's SPACE would release the space bar the other hand was
 * holding — so the pad posts as `SOURCE_PAD` and the matrix wire-ORs the two, exactly as two
 * parallel switches on one key would be. That is handled below this, in `Emu::pad_*`.
 */
@Composable
fun BoxScope.GamePad(
    machine: Machine,
    pad: Pad,
    shift: ShiftLatch,
    modifier: Modifier = Modifier,
) {
    if (!pad.on || pad.buttons.isEmpty()) return

    val haptics = LocalHapticFeedback.current
    // What the machine says is held, refreshed after every gesture rather than polled. A
    // frame-by-frame poll would cross the boundary sixty times a second to learn nothing.
    var lit by remember { mutableLongStateOf(0L) }
    val alpha = (pad.opacity.coerceIn(20, 100)) / 100f
    BoxWithConstraints(modifier.matchParentSize()) {
        // The size asked for, or less where the stick and the buttons would otherwise overlap: six
        // buttons at 140% on a phone on its side are wider than the screen.
        val scale = padFit(maxWidth.value, maxHeight.value, pad.scale.coerceIn(70, 140), pad.buttons.size)
        val stickSize = (STICK * scale).dp
        val buttonSize = (BUTTON * scale).dp

        // A thumb on the pad means the keyboard's sticky shift is not what was wanted: it would
        // otherwise ride along on every pad key and stay latched for ever, since only a keyboard
        // cap coming up ever releases it.
        fun used() {
            shift.release()
            haptics.performHapticFeedback(HapticFeedbackType.LongPress)
        }

        val stickSide = if (pad.leftHanded) Alignment.BottomEnd else Alignment.BottomStart
        val buttonSide = if (pad.leftHanded) Alignment.BottomStart else Alignment.BottomEnd

        Stick(
            machine = machine,
            pad = pad,
            lit = lit,
            alpha = alpha,
            onLit = { lit = it },
            onUsed = { used() },
            modifier = Modifier
                .align(stickSide)
                .padding(18.dp)
                .size(stickSize)
                // A thumb on the stick, 18 dp from the edge, is not a swipe for Back: with gesture
                // navigation it was, and Back could take the app away mid-game.
                .systemGestureExclusion(),
        )

        Buttons(
            machine = machine,
            pad = pad,
            lit = lit,
            alpha = alpha,
            size = buttonSize,
            onLit = { lit = it },
            onUsed = { used() },
            modifier = Modifier
                .align(buttonSide)
                .padding(18.dp)
                .systemGestureExclusion(),
        )
    }
}

/** The stick's and a button's size at 100%, the gap between buttons, and the margins, in dp. */
private const val STICK = 150f
private const val BUTTON = 76f
private const val BUTTON_GAP = 14f

/**
 * How many columns and rows [n] buttons take: one column of up to two, as they always were; then
 * two high and as wide as it takes, so a thumb reaches each without looking. Four is two by two,
 * six three by two.
 */
internal fun buttonColumns(n: Int): Int = if (n <= 2) 1 else (n + 1) / 2
internal fun buttonRows(n: Int): Int = if (n <= 1) 1 else 2

/**
 * Where button [i] sits: its column counted in from the screen's edge, and its row from the
 * bottom. `buttons[0]` is at the bottom of the outermost column, where the thumb rests.
 */
internal fun buttonSlot(i: Int, n: Int): Pair<Int, Int> = if (n <= 2) 0 to i else i / 2 to i % 2

/**
 * The pad's size as a fraction of its own: [scale] percent, or less where the stick and [n]
 * buttons would not fit side by side in a box [width] by [height] dp, with their margins.
 */
internal fun padFit(width: Float, height: Float, scale: Int, n: Int): Float {
    val asked = scale / 100f
    val cols = buttonColumns(n)
    val rows = buttonRows(n)
    val grid = cols * BUTTON + (cols - 1) * BUTTON_GAP
    val gridTall = rows * BUTTON + (rows - 1) * BUTTON_GAP
    // Each side's 18 dp margin, and at least 24 between the stick and the buttons.
    val acrossFits = (width - 18f * 2 - 24f) / (STICK + grid)
    val upFits = (height - 18f * 2) / maxOf(STICK, gridTall)
    return minOf(asked, acrossFits, upFits).coerceAtLeast(0.4f)
}

/**
 * Where the stick is held, in words for TalkBack: "centred" inside the dead zone, else up, down,
 * left, right or two of them. It said only "joystick".
 */
fun stickDirection(dx: Float, dy: Float, deadZone: Int): String {
    val dead = deadZone.coerceIn(10, 50) / 100f
    if (dx * dx + dy * dy < dead * dead) return "centred"
    // An axis counts when it is at least half the other's lean, as eight ways need.
    val vertical = when {
        dy < 0 && -dy >= abs(dx) / 2 -> "up"
        dy > 0 && dy >= abs(dx) / 2 -> "down"
        else -> null
    }
    val horizontal = when {
        dx < 0 && -dx >= abs(dy) / 2 -> "left"
        dx > 0 && dx >= abs(dy) / 2 -> "right"
        else -> null
    }
    return listOfNotNull(vertical, horizontal).joinToString(" and ")
}

/** The eight-way stick: a ring, a hub, and the thumb's own position drawn on top. */
@Composable
private fun Stick(
    machine: Machine,
    pad: Pad,
    lit: Long,
    alpha: Float,
    onLit: (Long) -> Unit,
    onUsed: () -> Unit,
    modifier: Modifier,
) {
    var thumb by remember { mutableLongStateOf(0L) }
    val ink = Color.White.copy(alpha = alpha)
    val dim = Color.White.copy(alpha = alpha * 0.35f)

    val joystickName = stringResource(R.string.joystick)
    Box(
        modifier
            .semantics {
                contentDescription = joystickName
                val tx = ((thumb shr 16) and 0xFFFF).toShort() / 1000f
                val ty = (thumb and 0xFFFF).toShort() / 1000f
                stateDescription = stickDirection(tx, ty, pad.deadZone)
            }
            .drawBehind {
                val r = min(size.width, size.height) / 2f
                val centre = Offset(size.width / 2f, size.height / 2f)
                drawCircle(Color.Black.copy(alpha = alpha * 0.45f), r, centre)
                drawCircle(dim, r, centre, style = Stroke(width = 2.dp.toPx()))
                // The dead zone, drawn, so its size is not a mystery when it is changed.
                drawCircle(
                    dim,
                    r * (pad.deadZone.coerceIn(10, 50) / 100f),
                    centre,
                    style = Stroke(width = 1.dp.toPx()),
                )
                // Where the thumb is, unpacked from the two shorts it was stored in.
                val hasThumb = thumb != 0L
                val tx = ((thumb shr 16) and 0xFFFF).toShort() / 1000f
                val ty = (thumb and 0xFFFF).toShort() / 1000f
                val at = if (hasThumb) centre + Offset(tx * r, ty * r) else centre
                drawCircle(ink, r * 0.30f, at)
            }
            .pointerInput(pad) {
                awaitEachGesture {
                    val first = awaitFirstDown(requireUnconsumed = false)
                    onUsed()
                    val r = min(size.width, size.height) / 2f
                    val centre = Offset(size.width / 2f, size.height / 2f)

                    fun send(at: Offset) {
                        val dx = ((at.x - centre.x) / r).coerceIn(-1f, 1f)
                        val dy = ((at.y - centre.y) / r).coerceIn(-1f, 1f)
                        machine.padStick(dx, dy)
                        onLit(machine.padLit())
                        thumb = pack(dx, dy)
                    }

                    send(first.position)
                    first.consume()
                    while (true) {
                        val event = awaitPointerEvent()
                        val touch = event.changes.firstOrNull { it.id == first.id } ?: break
                        if (!touch.pressed) break
                        send(touch.position)
                        touch.consume()
                    }
                    // Straight back to the middle: a thumb that left the screen, or slid off
                    // the edge of it, is not still pointing anywhere.
                    machine.padStick(0f, 0f)
                    onLit(machine.padLit())
                    thumb = 0L
                }
            }
    ) {
        // The four legends, so a remapped stick says what it now does.
        Arrow(pad.stick.up, lit, alpha, Alignment.TopCenter)
        Arrow(pad.stick.down, lit, alpha, Alignment.BottomCenter)
        Arrow(pad.stick.left, lit, alpha, Alignment.CenterStart)
        Arrow(pad.stick.right, lit, alpha, Alignment.CenterEnd)
    }
}

/** One of the stick's four legends, lit when that key is actually down. */
@Composable
private fun BoxScope.Arrow(code: Int, lit: Long, alpha: Float, where: Alignment) {
    val down = lit and (1L shl (code and 63)) != 0L
    val label = remember(code) { KeyLayout.labelOf(code) }
    androidx.compose.material3.Text(
        label,
        color = Color.White.copy(alpha = if (down) alpha else alpha * 0.55f),
        fontSize = drawnSize(13f),
        textAlign = TextAlign.Center,
        modifier = Modifier.align(where).padding(6.dp),
    )
}

/**
 * The right hand's buttons, in [buttonSlot]'s places: the first at the bottom of the column
 * nearest the screen's edge, where the thumb rests. Mirrored for the left hand.
 */
@Composable
private fun Buttons(
    machine: Machine,
    pad: Pad,
    lit: Long,
    alpha: Float,
    size: androidx.compose.ui.unit.Dp,
    onLit: (Long) -> Unit,
    onUsed: () -> Unit,
    modifier: Modifier,
) {
    val n = pad.buttons.size
    val columns = buttonColumns(n)
    val rows = buttonRows(n)
    val gap = (BUTTON_GAP * size.value / BUTTON).dp
    androidx.compose.foundation.layout.Row(
        modifier,
        horizontalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(gap),
        verticalAlignment = Alignment.Bottom,
    ) {
        // Drawn left to right: the edge's column last on the right, first on the left.
        val order = (0 until columns).let { if (pad.leftHanded) it.toList() else it.reversed() }
        for (column in order) {
            androidx.compose.foundation.layout.Column(
                verticalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(gap),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                // Drawn top-down, so the top row first.
                for (row in (0 until rows).reversed()) {
                    val i = (0 until n).firstOrNull { buttonSlot(it, n) == column to row } ?: continue
                    val button = pad.buttons[i]
                    val down = lit and (1L shl (button.code and 63)) != 0L
                    PadButton(
                        label = button.label,
                        down = down,
                        alpha = alpha,
                        size = size,
                        onDown = {
                            onUsed()
                            machine.padButton(i, true)
                            onLit(machine.padLit())
                        },
                        onUp = {
                            machine.padButton(i, false)
                            onLit(machine.padLit())
                        },
                        onTap = {
                            onUsed()
                            machine.tap(button.code)
                        },
                    )
                }
            }
        }
    }
}

@Composable
private fun PadButton(
    label: String,
    down: Boolean,
    alpha: Float,
    size: androidx.compose.ui.unit.Dp,
    onDown: () -> Unit,
    onUp: () -> Unit,
    onTap: () -> Unit,
) {
    val measurer = rememberTextMeasurer()
    val ink = Color.White.copy(alpha = alpha)
    Box(
        Modifier
            .size(size)
            // A screen reader's double-tap presses the button's key, held until the ROM has seen
            // it: the thumb's path below never sees a tap with no hold.
            .semantics {
                contentDescription = label
                role = Role.Button
                onClick {
                    onTap()
                    true
                }
            }
            .drawBehind {
                val r = min(size.toPx(), this.size.height) / 2f
                val centre = Offset(this.size.width / 2f, this.size.height / 2f)
                drawCircle(
                    Color.Black.copy(alpha = alpha * if (down) 0.75f else 0.45f),
                    r,
                    centre,
                )
                drawCircle(ink, r, centre, style = Stroke(width = 2.dp.toPx()))
                // Drawn on the button, so sized with it rather than with the font scale.
                val style = TextStyle(color = ink, fontSize = 13.dp.toSp(), textAlign = TextAlign.Center)
                val laid = measurer.measure(label, style)
                drawText(
                    laid,
                    topLeft = centre - Offset(laid.size.width / 2f, laid.size.height / 2f),
                )
            }
            .pointerInput(label) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false).also { it.consume() }
                    onDown()
                    // Waits for the finger to lift *or* to be cancelled, and releases either
                    // way. Without that, a button under a finger that slid off stays down.
                    while (true) {
                        val event = awaitPointerEvent()
                        if (event.changes.none { it.pressed }) break
                        event.changes.forEach { it.consume() }
                    }
                    onUp()
                }
            }
    )
}

/**
 * Two fractions in one `Long`, as thousandths.
 *
 * Only so that the thumb's position can live in a `mutableLongStateOf` and not box a pair of
 * floats on every touch move — which is sixty allocations a second for the whole time a
 * thumb is on the stick.
 */
private fun pack(dx: Float, dy: Float): Long {
    val x = (dx * 1000).roundToInt().coerceIn(-1000, 1000).toShort().toInt() and 0xFFFF
    val y = (dy * 1000).roundToInt().coerceIn(-1000, 1000).toShort().toInt() and 0xFFFF
    return (x.toLong() shl 16) or y.toLong()
}
