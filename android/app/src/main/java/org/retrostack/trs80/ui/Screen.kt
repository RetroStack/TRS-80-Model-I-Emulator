package org.retrostack.trs80.ui

import android.graphics.Bitmap
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import org.retrostack.trs80.Machine
import org.retrostack.trs80.Native
import java.nio.ByteBuffer
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import androidx.compose.ui.res.stringResource
import org.retrostack.trs80.R

/** A dot's width over its height: the core's `PIXEL_ASPECT`, held to it by a contract test. */
private const val PIXEL_ASPECT = 0.52f

/**
 * The tube.
 *
 * ## The aspect ratio is not 4 : 3 and is not square
 *
 * A Model I draws 384 active dots inside a 112-character line and 192 active scanlines
 * inside a 264-line frame, so the lit area covers about 57% of the width and 73% of the
 * height of a 4 : 3 tube. A dot is therefore about **half as wide as it is tall**.
 * Rendering the framebuffer with square pixels stretches everything horizontally against
 * a photograph of the real machine — which is what almost every screenshot of this
 * machine on the internet does, and why the letters look wrong in them.
 *
 * ## Nearest, never filtered
 *
 * A dot is a dot. Bilinear filtering turns the block graphics into a grey smear and makes
 * the scanline dimming — which is half a dot tall — average itself away entirely, so the
 * toggle would appear to do nothing.
 *
 * ## Why a Bitmap and not an ImageBitmap built per frame
 *
 * One `Bitmap` is allocated for the life of the composition and `copyPixelsFromBuffer`
 * writes into it. Building an `ImageBitmap` per frame is 590 KB of allocation sixty times
 * a second; on a phone that is a battery cost before it is a stutter.
 */
@Composable
fun Screen(
    machine: Machine,
    modifier: Modifier = Modifier,
    generation: Long,
    keyboardTop: Float? = null,
    cursorRow: Int? = null,
    /** The top-left corner the full-view button takes, in dp; the picture keeps clear of it. */
    cornerDp: Float = 0f,
) {
    val bitmap = remember {
        Bitmap.createBitmap(Native.SCREEN_W, Native.FRAME_H, Bitmap.Config.ARGB_8888)
    }

    // For TalkBack, what the screen says, as VoiceOver reads it on iOS: the canvas gave a screen
    // reader nothing. Read from Rust only when the semantics are asked for, which is when a
    // screen reader is listening, and again with each new frame.
    val text = remember(generation) { lazy { machine.screenText() } }
    val screenName = stringResource(R.string.trs_80_screen)
    val surround = surroundColor(isSystemInDarkTheme())
    Canvas(
        modifier.fillMaxSize().semantics {
            contentDescription = screenName
            stateDescription = text.value
        },
    ) {
        // `generation` is read so that a new frame recomposes this. It moves when `poll` says
        // the picture changed (the video RAM's version, which only a real byte change bumps, or
        // the width) and when the look changes. At a READY prompt it never moves, because the
        // Level II cursor does not blink, so this draws exactly as often as something happens.
        @Suppress("UNUSED_EXPRESSION") generation

        val buffer: ByteBuffer = machine.drawInto()
        bitmap.copyPixelsFromBuffer(buffer)

        val corner = cornerDp.dp.toPx()
        val picture = pictureRect(size.width, size.height, keyboardTop, Size(corner, corner))
        drawTube(bitmap, surround, picture)
        if (keyboardTop != null) stripFor(cursorRow, picture, keyboardTop)?.let { strip ->
            drawStrip(bitmap, surround, strip, cursorRow!!, keyboardTop)
        }
    }
}

/** The screen's rows of text: a character row is [Native.FRAME_H] / this rows of the texture. */
private const val TEXT_ROWS = 16

/**
 * Where the picture goes in a box [w] by [h]: fitted with the machine's own dot shape and centred,
 * then moved up out of the keyboard's way as far as the room above it allows, when [keyboardTop]
 * says where a keyboard hovering over the box begins. On a tablet that is clear of it; on a phone
 * on its side there is no room, and the keyboard covers the bottom of the picture.
 *
 * Where the picture would reach under [corner], the full-view button's corner at the top left, it
 * moves down clear of it, as far as the box allows; it is never shrunk. On a phone on its side
 * it starts far to the right of the button and nothing moves; in split screen, with the keyboard
 * out, the prompt at column 0 was under the button. The editor's Screen tab and the inspector's
 * sums have no button, and pass no corner.
 */
internal fun pictureRect(w: Float, h: Float, keyboardTop: Float?, corner: Size = Size.Zero): Rect {
    // The picture's logical size: one unit per emulated dot, squeezed horizontally. The extra
    // texture rows are resolution and not geometry, so they do not appear here.
    val wantW = Native.SCREEN_W * PIXEL_ASPECT
    val wantH = Native.SCREEN_H.toFloat()
    val scale = min(w / wantW, h / wantH)
    val pw = wantW * scale
    val ph = wantH * scale
    val left = (w - pw) / 2
    val centred = (h - ph) / 2
    var top = if (keyboardTop == null) centred else min(centred, max(0f, keyboardTop - ph))
    if (left < corner.width && top < corner.height) top = max(top, min(corner.height, h - ph))
    return Rect(left, top, left + pw, top + ph)
}

/**
 * Where the cursor's [row] is lifted to, just above the keyboard, when the keyboard covers it; null
 * while the row is still in sight. At the picture's own scale and across, so it reads as that row
 * of the screen lifted up.
 */
internal fun stripFor(row: Int?, picture: Rect, keyboardTop: Float): Rect? {
    if (row == null || row !in 0 until TEXT_ROWS) return null
    val rowH = picture.height / TEXT_ROWS
    if (picture.top + (row + 1) * rowH <= keyboardTop) return null
    val gap = rowH / 4
    return Rect(picture.left, keyboardTop - gap - rowH, picture.right, keyboardTop - gap)
}

/** Fit the picture into [picture], with the surround around it. */
private fun DrawScope.drawTube(bitmap: Bitmap, surround: Color, picture: Rect) {
    // Grey around, black within: the tube is black whatever the game draws, and in the black
    // letterbox it had no edge, so where the screen ended could not be seen. The grey is the
    // surround role.
    drawRect(surround)
    drawRect(Color.Black, topLeft = picture.topLeft, size = picture.size)
    drawImage(
        image = bitmap.asImageBitmap(),
        srcOffset = IntOffset.Zero,
        srcSize = IntSize(bitmap.width, bitmap.height),
        dstOffset = IntOffset(picture.left.roundToInt(), picture.top.roundToInt()),
        dstSize = IntSize(picture.width.roundToInt(), picture.height.roundToInt()),
        filterQuality = FilterQuality.None,
    )
}

/**
 * The cursor's row, lifted into [strip] above the keyboard: a band of the surround from the strip to
 * the keyboard, with a hairline along its top, and the row's own texture rows drawn into it. The same
 * bitmap the picture is drawn from, so there is no second copy of the frame.
 */
private fun DrawScope.drawStrip(bitmap: Bitmap, surround: Color, strip: Rect, row: Int, keyboardTop: Float) {
    val gap = keyboardTop - strip.bottom
    val bandTop = strip.top - gap
    drawRect(surround, topLeft = Offset(0f, bandTop), size = Size(size.width, keyboardTop - bandTop))
    drawLine(Color.White.copy(alpha = 0.35f), Offset(0f, bandTop), Offset(size.width, bandTop), strokeWidth = 1f)
    drawRect(Color.Black, topLeft = strip.topLeft, size = strip.size)
    val rows = bitmap.height / TEXT_ROWS
    drawImage(
        image = bitmap.asImageBitmap(),
        srcOffset = IntOffset(0, row * rows),
        srcSize = IntSize(bitmap.width, rows),
        dstOffset = IntOffset(strip.left.roundToInt(), strip.top.roundToInt()),
        dstSize = IntSize(strip.width.roundToInt(), strip.height.roundToInt()),
        filterQuality = FilterQuality.None,
    )
}

/** The picture's width over its height, with the machine's own dot shape. */
val SCREEN_ASPECT = Native.SCREEN_W * PIXEL_ASPECT / Native.SCREEN_H

/**
 * The screen, redrawn as the machine moves, for a place that must not itself be recomposed with
 * every frame: [generation] is read here, so only this recomposes. The assembler's Screen tab.
 */
@Composable
fun LiveScreen(machine: Machine, generation: () -> Long, modifier: Modifier = Modifier) {
    Screen(machine, modifier, generation())
}
