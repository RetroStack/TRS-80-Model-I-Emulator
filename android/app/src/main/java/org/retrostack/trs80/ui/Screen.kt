package org.retrostack.trs80.ui

import android.graphics.Bitmap
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import org.retrostack.trs80.Machine
import org.retrostack.trs80.Native
import java.nio.ByteBuffer
import kotlin.math.min
import kotlin.math.roundToInt
import androidx.compose.ui.res.stringResource
import org.retrostack.trs80.R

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
private const val PIXEL_ASPECT = 0.52f

@Composable
fun Screen(machine: Machine, modifier: Modifier = Modifier, generation: Long) {
    val bitmap = remember {
        Bitmap.createBitmap(Native.SCREEN_W, Native.FRAME_H, Bitmap.Config.ARGB_8888)
    }

    // For TalkBack, what the screen says, as VoiceOver reads it on iOS: the canvas gave a screen
    // reader nothing. Read from Rust only when the semantics are asked for, which is when a
    // screen reader is listening, and again with each new frame.
    val text = remember(generation) { lazy { machine.screenText() } }
    val screenName = stringResource(R.string.trs_80_screen)
    Canvas(
        modifier.fillMaxSize().semantics {
            contentDescription = screenName
            stateDescription = text.value
        },
    ) {
        // `generation` is read so that a new frame recomposes this. It is the video RAM's
        // version, which the machine only bumps on a real byte change — at a READY prompt
        // it never moves, because the Level II cursor does not blink, and this draws
        // exactly as often as something happens.
        @Suppress("UNUSED_EXPRESSION") generation

        val buffer: ByteBuffer = machine.drawInto()
        bitmap.copyPixelsFromBuffer(buffer)

        drawTube(bitmap)
    }
}

/** Fit the picture into the box, letterboxed, with the machine's own dot shape. */
private fun DrawScope.drawTube(bitmap: Bitmap) {
    // The picture's logical size: one unit per emulated dot, squeezed horizontally. The
    // extra texture rows are resolution and not geometry, so they do not appear here.
    val wantW = Native.SCREEN_W * PIXEL_ASPECT
    val wantH = Native.SCREEN_H.toFloat()
    val scale = min(size.width / wantW, size.height / wantH)
    val w = (wantW * scale).roundToInt()
    val h = (wantH * scale).roundToInt()
    val left = ((size.width - w) / 2).roundToInt()
    val top = ((size.height - h) / 2).roundToInt()

    // Black behind, not the app's surface: the area around the picture is the inside of a
    // cabinet, and a light grey letterbox around a dark tube looks like a bug.
    drawRect(Color.Black)
    drawImage(
        image = bitmap.asImageBitmap(),
        srcOffset = IntOffset.Zero,
        srcSize = IntSize(bitmap.width, bitmap.height),
        dstOffset = IntOffset(left, top),
        dstSize = IntSize(w, h),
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

/** The screen with something drawn over it — a message, or a paused overlay. */
@Composable
fun ScreenWith(
    machine: Machine,
    generation: Long,
    modifier: Modifier = Modifier,
    overlay: @Composable BoxScope.() -> Unit,
) {
    Box(modifier) {
        Screen(machine, Modifier.fillMaxSize(), generation)
        overlay()
    }
}
