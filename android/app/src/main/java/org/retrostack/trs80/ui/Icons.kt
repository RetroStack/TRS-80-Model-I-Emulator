package org.retrostack.trs80.ui

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import kotlin.math.cos
import kotlin.math.sin

/**
 * The toolbar's icons, drawn rather than typed.
 *
 * They are drawn from lines and arcs for the same reason the desktop's are, and the
 * reason is worth keeping: emoji do not survive. `🖨` U+1F5A8, the obvious printer, is in
 * none of the fonts a toolkit bundles; a glyph from an icon font renders at a different
 * scale on a different device; and a missing glyph is a hollow box on somebody else's
 * phone and a perfectly good picture on the machine it was tested on. Drawing removes the
 * whole class of failure, makes the ink density uniform — which is what lets a dimmed
 * icon read as dimmed — and means the printer can be a printer.
 *
 * Every icon is drawn inside a unit box and scaled, so one set works at a 24 dp status
 * lamp and a 44 dp toolbar button without a second set of coordinates.
 */
enum class Icon {
    POWER, RESET, PAUSE, PLAY, MEDIA, SAVE_STATE, LOAD_STATE, WRITE_DISKS,
    CAMERA, GEAR, CHIP, KEYBOARD, FLOPPY, PRINTER, SERIAL, CLOCK, SPEAKER,
    STEP, OVER, AT_PC, RECORD, GAMEPAD, LISTING, CHEVRON_DOWN, CHEVRON_UP, CLOSE, MORE,
    COMPILE, LOAD_PROGRAM, COMPILE_RUN, FILE_MENU, SAVE_FILE, NEW_FILE,
    FULL_VIEW, EXIT_FULL_VIEW,
}

/** Relative stroke width: a fraction of the box, so it scales with the icon. */
private const val STROKE = 0.0625f

/**
 * Draw [icon] inside [rect] in [color].
 *
 * `Stroke` with a round cap throughout, because a butt cap on a two-pixel line at a
 * phone's density leaves a visible notch where two segments meet.
 */
fun DrawScope.drawIcon(icon: Icon, rect: Rect, color: Color) {
    val s = rect.width
    val stroke = Stroke(width = s * STROKE, cap = StrokeCap.Round)

    /** A point at a fraction of the box, from its top-left. */
    fun p(x: Float, y: Float) = Offset(rect.left + s * x, rect.top + rect.height * y)

    fun line(x1: Float, y1: Float, x2: Float, y2: Float) =
        drawLine(color, p(x1, y1), p(x2, y2), stroke.width, StrokeCap.Round)

    fun box(x: Float, y: Float, w: Float, h: Float, fill: Boolean = false) {
        val topLeft = p(x, y)
        val size = Size(s * w, rect.height * h)
        if (fill) drawRect(color, topLeft, size)
        else drawRect(color, topLeft, size, style = stroke)
    }

    fun dot(x: Float, y: Float, r: Float, fill: Boolean = true) {
        if (fill) drawCircle(color, s * r, p(x, y))
        else drawCircle(color, s * r, p(x, y), style = stroke)
    }

    /** An arc of a circle centred on the box, in degrees clockwise from east. */
    fun arc(radius: Float, from: Float, sweep: Float) {
        val d = s * radius * 2
        drawArc(
            color = color,
            startAngle = from,
            sweepAngle = sweep,
            useCenter = false,
            topLeft = Offset(rect.center.x - d / 2, rect.center.y - d / 2),
            size = Size(d, d),
            style = stroke,
        )
    }

    /**
     * An arrowhead at [at], pointing along [heading] degrees.
     *
     * The barbs lean 140 degrees either side of the direction of travel, so [heading] is
     * where the arrow is *going*. Getting that sign wrong puts the barbs in front of the
     * tip, which looks equally deliberate and is the bug the desktop shipped once.
     */
    fun head(at: Offset, heading: Float, len: Float) {
        for (side in listOf(-140f, 140f)) {
            val a = Math.toRadians((heading + side).toDouble())
            drawLine(
                color,
                at,
                Offset(at.x + (len * cos(a)).toFloat(), at.y + (len * sin(a)).toFloat()),
                stroke.width,
                StrokeCap.Round,
            )
        }
    }

    when (icon) {
        // A broken ring with a bar through the gap: IEC 5009, which is on the machine.
        Icon.POWER -> {
            arc(0.34f, -60f, 300f)
            line(0.5f, 0.10f, 0.5f, 0.42f)
        }

        // A circular arrow. The head is at the *end* of the arc, pointing the way it is
        // travelling — the desktop had this backwards once and it read as a rewind.
        Icon.RESET -> {
            arc(0.34f, 30f, 300f)
            val a = Math.toRadians(330.0)
            val tip = Offset(
                rect.center.x + s * 0.34f * cos(a).toFloat(),
                rect.center.y + s * 0.34f * sin(a).toFloat(),
            )
            head(tip, 330f + 90f, s * 0.22f)
        }

        Icon.PAUSE -> {
            box(0.30f, 0.18f, 0.14f, 0.64f, fill = true)
            box(0.56f, 0.18f, 0.14f, 0.64f, fill = true)
        }

        Icon.PLAY -> {
            val path = Path().apply {
                moveTo(p(0.32f, 0.16f).x, p(0.32f, 0.16f).y)
                lineTo(p(0.78f, 0.50f).x, p(0.78f, 0.50f).y)
                lineTo(p(0.32f, 0.84f).x, p(0.32f, 0.84f).y)
                close()
            }
            drawPath(path, color)
        }

        // A cassette: a landscape shell with two hubs and the window between them.
        Icon.MEDIA, Icon.RECORD -> {
            box(0.10f, 0.26f, 0.80f, 0.48f)
            dot(0.35f, 0.50f, 0.09f, fill = icon == Icon.RECORD)
            dot(0.65f, 0.50f, 0.09f, fill = icon == Icon.RECORD)
            if (icon == Icon.RECORD) dot(0.50f, 0.50f, 0.05f)
        }

        // An arrow into a tray, and the same arrow out of it.
        Icon.SAVE_STATE, Icon.LOAD_STATE -> {
            val down = icon == Icon.SAVE_STATE
            line(0.5f, if (down) 0.14f else 0.56f, 0.5f, if (down) 0.56f else 0.14f)
            head(p(0.5f, if (down) 0.56f else 0.14f), if (down) 90f else 270f, s * 0.20f)
            line(0.18f, 0.74f, 0.82f, 0.74f)
            line(0.18f, 0.60f, 0.18f, 0.74f)
            line(0.82f, 0.60f, 0.82f, 0.74f)
        }

        // A floppy with an arrow going into it: write the disks back.
        Icon.WRITE_DISKS -> {
            box(0.14f, 0.16f, 0.72f, 0.68f)
            box(0.32f, 0.16f, 0.36f, 0.22f, fill = true)
            line(0.5f, 0.46f, 0.5f, 0.70f)
            head(p(0.5f, 0.70f), 90f, s * 0.16f)
        }

        // A camera: a body, a lens and the viewfinder bump.
        Icon.CAMERA -> {
            box(0.10f, 0.28f, 0.80f, 0.50f)
            line(0.36f, 0.28f, 0.42f, 0.18f)
            line(0.64f, 0.28f, 0.58f, 0.18f)
            line(0.42f, 0.18f, 0.58f, 0.18f)
            dot(0.50f, 0.53f, 0.15f, fill = false)
        }

        // More: three dots in a row, the usual sign for what did not fit.
        Icon.MORE -> {
            dot(0.22f, 0.5f, 0.07f)
            dot(0.50f, 0.5f, 0.07f)
            dot(0.78f, 0.5f, 0.07f)
        }

        // A gear: a ring and six teeth, which reads at 24 dp where eight does not.
        Icon.GEAR -> {
            dot(0.5f, 0.5f, 0.20f, fill = false)
            for (i in 0 until 6) {
                val a = Math.toRadians((i * 60).toDouble())
                val (cx, cy) = rect.center.x to rect.center.y
                drawLine(
                    color,
                    Offset(cx + s * 0.26f * cos(a).toFloat(), cy + s * 0.26f * sin(a).toFloat()),
                    Offset(cx + s * 0.40f * cos(a).toFloat(), cy + s * 0.40f * sin(a).toFloat()),
                    stroke.width,
                    StrokeCap.Round,
                )
            }
        }

        // A chip: a square body with three legs a side.
        Icon.CHIP -> {
            box(0.26f, 0.26f, 0.48f, 0.48f)
            for (f in listOf(0.36f, 0.50f, 0.64f)) {
                line(0.14f, f, 0.26f, f)
                line(0.74f, f, 0.86f, f)
                line(f, 0.14f, f, 0.26f)
                line(f, 0.74f, f, 0.86f)
            }
        }

        // A keyboard: a frame with three rows of keys and a space bar.
        Icon.KEYBOARD -> {
            box(0.08f, 0.28f, 0.84f, 0.44f)
            for (row in 0 until 2) {
                val y = 0.38f + row * 0.12f
                for (col in 0 until 4) line(0.18f + col * 0.17f, y, 0.26f + col * 0.17f, y)
            }
            line(0.32f, 0.63f, 0.68f, 0.63f)
        }

        // A page of source with a caret on it — what says this one can be typed in.
        Icon.LISTING -> {
            box(0.22f, 0.06f, 0.56f, 0.88f)
            line(0.32f, 0.26f, 0.68f, 0.26f)
            line(0.32f, 0.42f, 0.58f, 0.42f)
            line(0.32f, 0.58f, 0.66f, 0.58f)
            box(0.32f, 0.70f, 0.08f, 0.14f, fill = true)
        }

        // A page with a tick on it: assemble, and say whether it went.
        Icon.COMPILE -> {
            box(0.22f, 0.06f, 0.56f, 0.88f)
            line(0.32f, 0.22f, 0.68f, 0.22f)
            line(0.34f, 0.56f, 0.46f, 0.70f)
            line(0.46f, 0.70f, 0.68f, 0.40f)
        }

        // An arrow down into a chip: put the program in the machine.
        Icon.LOAD_PROGRAM -> {
            box(0.30f, 0.46f, 0.40f, 0.40f)
            for (f in listOf(0.58f, 0.74f)) {
                line(0.18f, f, 0.30f, f)
                line(0.70f, f, 0.82f, f)
            }
            line(0.5f, 0.06f, 0.5f, 0.36f)
            head(p(0.5f, 0.36f), 90f, s * 0.16f)
        }

        // A page with a run arrow over its corner: assemble, load and start. Not the bare triangle
        // of Resume, which sits beside it in the same row.
        Icon.COMPILE_RUN -> {
            box(0.12f, 0.08f, 0.46f, 0.76f)
            line(0.22f, 0.24f, 0.48f, 0.24f)
            line(0.22f, 0.40f, 0.42f, 0.40f)
            val path = Path().apply {
                moveTo(p(0.56f, 0.46f).x, p(0.56f, 0.46f).y)
                lineTo(p(0.90f, 0.68f).x, p(0.90f, 0.68f).y)
                lineTo(p(0.56f, 0.90f).x, p(0.56f, 0.90f).y)
                close()
            }
            drawPath(path, color)
        }

        // A folder: the editor's files, and a new one.
        Icon.FILE_MENU -> {
            box(0.10f, 0.30f, 0.80f, 0.52f)
            line(0.10f, 0.30f, 0.10f, 0.20f)
            line(0.10f, 0.20f, 0.38f, 0.20f)
            line(0.38f, 0.20f, 0.46f, 0.30f)
        }

        // A 3½-inch disk, the sign for saving everywhere: save the source. Not the 5¼-inch drive
        // lamp, nor Write Disks's arrow.
        Icon.SAVE_FILE -> {
            box(0.16f, 0.14f, 0.68f, 0.72f)
            box(0.30f, 0.14f, 0.34f, 0.22f)
            box(0.52f, 0.18f, 0.08f, 0.14f, fill = true)
            box(0.28f, 0.52f, 0.44f, 0.34f)
        }

        // A page with a plus on it: a new buffer.
        Icon.NEW_FILE -> {
            box(0.22f, 0.06f, 0.56f, 0.88f)
            line(0.50f, 0.32f, 0.50f, 0.68f)
            line(0.32f, 0.50f, 0.68f, 0.50f)
        }

        // Full view: two arrows out to opposite corners, the screen growing into the room the
        // toolbar and the status bar leave.
        Icon.FULL_VIEW -> {
            line(0.56f, 0.44f, 0.82f, 0.18f)
            line(0.82f, 0.18f, 0.58f, 0.18f)
            line(0.82f, 0.18f, 0.82f, 0.42f)
            line(0.44f, 0.56f, 0.18f, 0.82f)
            line(0.18f, 0.82f, 0.42f, 0.82f)
            line(0.18f, 0.82f, 0.18f, 0.58f)
        }

        // Out of full view: the same two arrows turned inward, the screen giving the bars back.
        Icon.EXIT_FULL_VIEW -> {
            line(0.84f, 0.16f, 0.58f, 0.42f)
            line(0.58f, 0.42f, 0.80f, 0.42f)
            line(0.58f, 0.42f, 0.58f, 0.20f)
            line(0.16f, 0.84f, 0.42f, 0.58f)
            line(0.42f, 0.58f, 0.20f, 0.58f)
            line(0.42f, 0.58f, 0.42f, 0.80f)
        }

        // A game pad: a stick on the left, two buttons on the right.
        Icon.GAMEPAD -> {
            dot(0.30f, 0.52f, 0.20f, fill = false)
            dot(0.30f, 0.52f, 0.07f, fill = true)
            dot(0.70f, 0.38f, 0.09f, fill = false)
            dot(0.70f, 0.66f, 0.09f, fill = true)
        }

        // A 5¼-inch floppy: the sleeve, the label and the hub.
        Icon.FLOPPY -> {
            box(0.14f, 0.14f, 0.72f, 0.72f)
            box(0.32f, 0.14f, 0.36f, 0.24f, fill = true)
            dot(0.50f, 0.62f, 0.10f, fill = false)
        }

        // A printer: paper above, the body, and the sheet coming out.
        Icon.PRINTER -> {
            box(0.28f, 0.14f, 0.44f, 0.16f)
            box(0.14f, 0.32f, 0.72f, 0.28f, fill = true)
            box(0.28f, 0.62f, 0.44f, 0.22f)
        }

        // A D-shell connector, which is what an RS-232 card ends in.
        Icon.SERIAL -> {
            val path = Path().apply {
                moveTo(p(0.12f, 0.36f).x, p(0.12f, 0.36f).y)
                lineTo(p(0.88f, 0.36f).x, p(0.88f, 0.36f).y)
                lineTo(p(0.76f, 0.66f).x, p(0.76f, 0.66f).y)
                lineTo(p(0.24f, 0.66f).x, p(0.24f, 0.66f).y)
                close()
            }
            drawPath(path, color, style = stroke)
            for (x in listOf(0.36f, 0.50f, 0.64f)) dot(x, 0.50f, 0.035f)
        }

        // A clock face with two hands.
        Icon.CLOCK -> {
            dot(0.5f, 0.5f, 0.36f, fill = false)
            line(0.5f, 0.5f, 0.5f, 0.28f)
            line(0.5f, 0.5f, 0.66f, 0.58f)
        }

        // A speaker cone and two waves.
        Icon.SPEAKER -> {
            val path = Path().apply {
                moveTo(p(0.14f, 0.38f).x, p(0.14f, 0.38f).y)
                lineTo(p(0.30f, 0.38f).x, p(0.30f, 0.38f).y)
                lineTo(p(0.48f, 0.20f).x, p(0.48f, 0.20f).y)
                lineTo(p(0.48f, 0.80f).x, p(0.48f, 0.80f).y)
                lineTo(p(0.30f, 0.62f).x, p(0.30f, 0.62f).y)
                lineTo(p(0.14f, 0.62f).x, p(0.14f, 0.62f).y)
                close()
            }
            drawPath(path, color)
            arc(0.22f, -55f, 110f)
            arc(0.34f, -50f, 100f)
        }

        // An arrow that stops at a bar: one instruction and no further.
        Icon.STEP -> {
            line(0.16f, 0.5f, 0.62f, 0.5f)
            head(p(0.62f, 0.5f), 0f, s * 0.18f)
            line(0.78f, 0.24f, 0.78f, 0.76f)
        }

        // An arc that jumps over a dot and comes down past it: a call run to the line after it,
        // rather than stepped into. The desktop's drawing, so the two read as one control.
        Icon.OVER -> {
            val r = s * 0.34f
            val centre = p(0.5f, 0.62f)
            drawArc(
                color = color,
                startAngle = 180f,
                sweepAngle = 180f,
                useCenter = false,
                topLeft = Offset(centre.x - r, centre.y - r),
                size = Size(r * 2, r * 2),
                style = stroke,
            )
            head(Offset(centre.x + r, centre.y), 90f, s * 0.18f)
            dot(0.5f, 0.80f, 0.08f)
        }

        // A crosshair: go to where the program counter is.
        Icon.AT_PC -> {
            dot(0.5f, 0.5f, 0.26f, fill = false)
            line(0.5f, 0.08f, 0.5f, 0.24f)
            line(0.5f, 0.76f, 0.5f, 0.92f)
            line(0.08f, 0.5f, 0.24f, 0.5f)
            line(0.76f, 0.5f, 0.92f, 0.5f)
            dot(0.5f, 0.5f, 0.06f)
        }

        // An X, for the way out of the editor, which fills the screen.
        Icon.CLOSE -> {
            line(0.22f, 0.22f, 0.78f, 0.78f)
            line(0.78f, 0.22f, 0.22f, 0.78f)
        }

        // A V, pointing the way the editor's panel will go: down to fold it away, up to bring it
        // back. The desktop's drawing, so the two read as one control.
        Icon.CHEVRON_DOWN, Icon.CHEVRON_UP -> {
            val (rim, point) = if (icon == Icon.CHEVRON_DOWN) 0.36f to 0.66f else 0.64f to 0.34f
            line(0.20f, rim, 0.50f, point)
            line(0.50f, point, 0.80f, rim)
        }
    }
}
