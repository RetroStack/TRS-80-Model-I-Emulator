package org.retrostack.trs80.ui

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.text.InputType
import android.text.Spanned
import android.text.style.ForegroundColorSpan
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.widget.EditText
import android.widget.FrameLayout
import kotlin.math.abs

/**
 * A plain-text editor for assembly, with line numbers down its left margin.
 *
 * ## Why `EditText` and not `BasicTextField`
 *
 * Compose lays a document out as one `Paragraph`. The samples here run to 2,644 lines, and
 * re-measuring all of them on every keystroke is a lag you can watch. `EditText` uses
 * `DynamicLayout`, which relayouts only the block that changed.
 *
 * It also brings, for nothing, every part of *being an editor* that would otherwise have to
 * be built: the input method, dictation, selection handles, the magnifier, long-press
 * cut/copy/paste, undo and redo, and a hardware keyboard on a tablet — which is how anybody
 * will actually write 2,644 lines.
 *
 * The costs are real and are being paid deliberately. This is the app's only `AndroidView`,
 * so it sits outside the `safeDrawingPadding` the rest of the UI uses and has to be told its
 * colours rather than reading the theme.
 *
 * ## The input flags are not preferences
 *
 * `TYPE_TEXT_FLAG_NO_SUGGESTIONS` and `IME_FLAG_NO_PERSONALIZED_LEARNING` keep a predictive
 * keyboard from rewriting mnemonics into words and from learning somebody's symbol names.
 * `CAP_CHARACTERS` is on because the machine's world is upper case. And no auto-correct of
 * any kind: a quote turned curly or a hyphen turned into a dash stops the source assembling
 * for a reason that is invisible on screen.
 */
class CodeEditText(context: Context) : FrameLayout(context) {

    /**
     * Called whenever the buffer changes, and not when [setSource] replaces it.
     *
     * Without the text, deliberately: building a string of a 2,644-line buffer on every
     * keystroke, to hand to a listener that only needs to know *that* something changed, is the
     * cost `EditText` was chosen to avoid. [source] reads it when it is actually wanted.
     */
    var onEdited: () -> Unit = {}

    /** A tap on a line number, with the 1-based line it was on. */
    var onGutterTap: (Int) -> Unit = {}

    /** The text gaining or losing the keyboard focus: someone starting or stopping typing here. */
    var onFocus: (Boolean) -> Unit = {}

    /** The lines holding a breakpoint mark, 1-based. */
    var breaks: Set<Int> = emptySet()
        set(value) {
            if (field != value) {
                field = value
                invalidate()
            }
        }

    /**
     * Whether the marks can be trusted. Solid when they can; hollow when the source has been
     * edited since it was compiled, or was never loaded — the breakpoints are still real, but the
     * lines they are drawn beside may not be where they are.
     */
    var live: Boolean = false
        set(value) {
            if (field != value) {
                field = value
                invalidate()
            }
        }

    /** The line the processor is about to execute, 1-based, drawn as a band behind the text. */
    var current: Int? = null
        set(value) {
            if (field != value) {
                field = value
                invalidate()
            }
        }

    /** One line's spans, as flat `start, length, kind` triples. Set to switch colouring on. */
    var classify: ((String) -> IntArray)? = null

    /** A colour per kind, indexed by the third value of each triple. `0` means leave it. */
    var palette: IntArray = IntArray(0)

    /**
     * Colouring is debounced and only ever touches the lines on screen.
     *
     * Two things make a long file typeable, and this is both of them. Re-spanning the whole
     * document on every keystroke is the cost `EditText` was chosen to avoid, and re-spanning
     * on *every* keystroke rather than after a pause does the work again for each letter of a
     * word nobody has finished typing.
     */
    private val recolour = Runnable { colourVisible() }

    /** Room for a breakpoint dot and a four-digit line number. */
    private val gutterWidth = dp(52f)

    val editor = object : EditText(context) {
        // The text scrolls inside the `EditText`, and nothing tells the parent — which draws the
        // line numbers, the marks and the band. Without this they are drawn once, against the
        // first screenful, and stay there while the text moves under them.
        override fun onScrollChanged(horiz: Int, vert: Int, oldHoriz: Int, oldVert: Int) {
            super.onScrollChanged(horiz, vert, oldHoriz, oldVert)
            this@CodeEditText.invalidate()
            // Coloured once the scroll settles: re-spanning every visible line on every frame of
            // a fling costs a relayout per frame.
            this@CodeEditText.removeCallbacks(recolour)
            this@CodeEditText.postDelayed(recolour, DEBOUNCE)
        }

        // A text view scrolls its caret into view after every layout, whether or not anybody is
        // typing. The editor is re-measured on every frame of the sheet being dragged and whenever
        // its panel folds, and each of those pulled the view back to the caret — at line 1, just
        // after a document is opened — undoing the scroll that follows the machine to its line.
        // The caret has a claim on the view only while somebody is typing here.
        override fun bringPointIntoView(offset: Int): Boolean =
            hasFocus() && super.bringPointIntoView(offset)

        override fun bringPointIntoView(offset: Int, requestRectWithoutFocus: Boolean): Boolean =
            hasFocus() && super.bringPointIntoView(offset, requestRectWithoutFocus)

        // Grown, it shows lines nobody has coloured: colouring goes by what is on screen.
        override fun onSizeChanged(w: Int, h: Int, oldW: Int, oldH: Int) {
            super.onSizeChanged(w, h, oldW, oldH)
            this@CodeEditText.removeCallbacks(recolour)
            this@CodeEditText.postDelayed(recolour, DEBOUNCE)
        }
    }.apply {
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f)
        typeface = Typeface.MONOSPACE
        gravity = Gravity.TOP or Gravity.START
        isSingleLine = false
        setHorizontallyScrolling(true)
        inputType = InputType.TYPE_CLASS_TEXT or
            InputType.TYPE_TEXT_FLAG_MULTI_LINE or
            InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS or
            InputType.TYPE_TEXT_FLAG_CAP_CHARACTERS
        imeOptions = imeOptions or 0x1000000 // IME_FLAG_NO_PERSONALIZED_LEARNING
        setPadding(gutterWidth + dp(6f), dp(6f), dp(6f), dp(6f))
        background = null
    }

    private val numbers = Paint().apply {
        isAntiAlias = true
        typeface = Typeface.MONOSPACE
        textAlign = Paint.Align.RIGHT
    }

    private val dot = Paint().apply { isAntiAlias = true }
    private val band = Paint()

    /** Whether the touch in progress began in the gutter and has not moved far enough to scroll. */
    private var gutterTouch = false
    private var downX = 0f
    private var downY = 0f
    private val slop = ViewConfiguration.get(context).scaledTouchSlop

    init {
        addView(
            editor,
            LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT),
        )
        setWillNotDraw(false)
        editor.setOnFocusChangeListener { _, has -> onFocus(has) }
        editor.addTextChangedListener(
            object : android.text.TextWatcher {
                override fun afterTextChanged(s: android.text.Editable?) {
                    // The gutter has to keep up with a line being added or removed.
                    invalidate()
                    onEdited()
                    removeCallbacks(recolour)
                    postDelayed(recolour, DEBOUNCE)
                }

                override fun beforeTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) = Unit
                override fun onTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) = Unit
            },
        )
    }

    /** Replace the whole buffer, without reporting it back as an edit. */
    fun setSource(text: String) {
        val was = onEdited
        onEdited = {}
        editor.setText(text)
        onEdited = was
        invalidate()
    }

    fun source(): String = editor.text?.toString() ?: ""

    /** Whether there is nothing but white space, read without copying the buffer. */
    fun isBlank(): Boolean = editor.text?.isBlank() ?: true

    /**
     * Colour the lines that are on screen, and nothing else.
     *
     * The language is line-local — a comment runs to the end of its line, an unterminated
     * string is an error rather than a continuation, nothing spans two lines — so the forty
     * lines being shown can be coloured without looking at the other two thousand six
     * hundred. That is the whole reason this is affordable at all.
     *
     * Old spans over the same range are cleared first, or an edit would leave the previous
     * word's colour behind on the new one.
     */
    fun colourVisible() {
        val classify = classify ?: return
        if (palette.isEmpty()) return
        val layout = editor.layout ?: return
        val text = editor.text ?: return
        val bytes = text.toString()

        val top = editor.scrollY
        val first = layout.getLineForVertical(top)
        val last = layout.getLineForVertical(top + height)

        for (row in first..last) {
            val start = layout.getLineStart(row)
            val end = layout.getLineEnd(row)
            if (start >= end) continue
            for (span in text.getSpans(start, end, ForegroundColorSpan::class.java)) {
                text.removeSpan(span)
            }
            val line = bytes.substring(start, end).trimEnd('\n', '\r')
            val triples = classify(line)
            var i = 0
            while (i + 2 < triples.size) {
                val colour = palette.getOrElse(triples[i + 2]) { 0 }
                if (colour != 0) {
                    // Byte offsets, because that is what the assembler works in. Converting
                    // them is this side's job, and it is the same conversion `goTo` needs.
                    val head = String(line.toByteArray(Charsets.UTF_8), 0, triples[i], Charsets.UTF_8).length
                    val body = String(
                        line.toByteArray(Charsets.UTF_8), triples[i], triples[i + 1], Charsets.UTF_8
                    ).length
                    val from = (start + head).coerceIn(start, end)
                    val to = (from + body).coerceIn(from, end)
                    if (to > from) {
                        text.setSpan(
                            ForegroundColorSpan(colour),
                            from,
                            to,
                            Spanned.SPAN_EXCLUSIVE_EXCLUSIVE,
                        )
                    }
                }
                i += 3
            }
        }
    }

    /**
     * Colours, which an `AndroidView` cannot read from the Compose theme. [mark] is the
     * breakpoints' and the current line's.
     */
    fun paint(text: Int, dim: Int, mark: Int) {
        editor.setTextColor(text)
        editor.setHintTextColor(dim)
        numbers.color = dim
        numbers.textSize = editor.textSize * 0.85f
        dot.color = mark
        band.color = (mark and 0x00FFFFFF) or (0x30 shl 24)
        invalidate()
    }

    /**
     * Scroll [line] into view, a third of the way down, if it is not in view already.
     *
     * Without moving the caret and without asking for the keyboard, unlike [goTo]. That one is
     * for a tap on a problem, where you are about to type; this is for the machine stopping,
     * which happened while you were watching it — and raising a keyboard over the screen at
     * that moment would hide the very thing the stop was for.
     */
    fun showLine(line: Int, again: Boolean = true) {
        val layout = editor.layout
        if (layout == null) {
            // Not laid out yet: the sheet has only just opened on a machine that was already
            // stopped. Once more, after it has been.
            if (again) editor.post { showLine(line, again = false) }
            return
        }
        if (layout.lineCount == 0) return
        val row = (line - 1).coerceIn(0, layout.lineCount - 1)
        val seen = editor.height - editor.totalPaddingTop - editor.totalPaddingBottom
        val top = layout.getLineTop(row)
        if (top >= editor.scrollY && layout.getLineBottom(row) <= editor.scrollY + seen) return
        val most = (layout.height - seen).coerceAtLeast(0)
        editor.scrollTo(editor.scrollX, (top - seen / 3).coerceIn(0, most))
    }

    /** The 1-based line at a height in this view, or null below the last one. */
    private fun lineAt(y: Float): Int? {
        val layout = editor.layout ?: return null
        val inside = (y - editor.top - editor.totalPaddingTop + editor.scrollY).toInt()
        if (inside < 0 || inside > layout.height) return null
        return layout.getLineForVertical(inside) + 1
    }

    /**
     * A tap in the gutter is a breakpoint, and nothing else.
     *
     * The gutter is the `EditText`'s own left padding, so the text view sees the touch first —
     * and a tap there would move the caret to the start of the line and raise the keyboard. So a
     * touch that starts in the gutter is watched: if it moves past the touch slop it is a scroll
     * and is left alone; if it lifts without moving, the text view is told the gesture was
     * cancelled rather than finished, and the tap goes to [onGutterTap] instead.
     */
    override fun dispatchTouchEvent(ev: MotionEvent): Boolean {
        when (ev.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                gutterTouch = ev.x < gutterWidth
                downX = ev.x
                downY = ev.y
            }
            MotionEvent.ACTION_MOVE -> if (
                gutterTouch && (abs(ev.x - downX) > slop || abs(ev.y - downY) > slop)
            ) {
                gutterTouch = false
            }
            MotionEvent.ACTION_UP -> if (gutterTouch) {
                gutterTouch = false
                val cancel = MotionEvent.obtain(ev).apply { action = MotionEvent.ACTION_CANCEL }
                super.dispatchTouchEvent(cancel)
                cancel.recycle()
                lineAt(ev.y)?.let(onGutterTap)
                return true
            }
            MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_POINTER_DOWN -> gutterTouch = false
        }
        return super.dispatchTouchEvent(ev)
    }

    /**
     * Put the caret on a line and column, and scroll it into view.
     *
     * Both are what the assembler reports: a 1-based line and a **byte** offset into it. The
     * byte offset is converted here, because a `Spannable` counts characters and a comment
     * with anything non-ASCII above the error would otherwise shift the caret for the rest of
     * the file.
     */
    fun goTo(line: Int, column: Int, length: Int) {
        val text = source()
        var at = 0
        var n = 1
        for (raw in text.lineSequence()) {
            if (n == line) {
                val bytes = raw.toByteArray(Charsets.UTF_8)
                val from = column.coerceIn(0, bytes.size)
                val to = if (length <= 0) bytes.size else (from + length).coerceAtMost(bytes.size)
                val head = String(bytes, 0, from, Charsets.UTF_8).length
                val body = String(bytes, from, to - from, Charsets.UTF_8).length
                val start = (at + head).coerceIn(0, text.length)
                val end = (start + body).coerceIn(start, text.length)
                editor.requestFocus()
                editor.setSelection(start, end)
                // Setting the selection moves the caret and tells the scroll nothing, so on a
                // long file the selection lands off screen and the tap looks ignored.
                editor.post {
                    val layout = editor.layout ?: return@post
                    val row = layout.getLineForOffset(start)
                    editor.scrollTo(0, (layout.getLineTop(row) - editor.height / 3).coerceAtLeast(0))
                }
                return
            }
            at += raw.length + 1
            n++
        }
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val layout = editor.layout ?: return
        // Taken from the layout rather than counted from the top and multiplied, so a row the
        // font substituted into still gets its number beside it rather than drifting away.
        val top = editor.scrollY
        val bottom = top + height
        val first = layout.getLineForVertical(top)
        val last = layout.getLineForVertical(bottom)
        val shift = (editor.paddingTop - editor.scrollY).toFloat()

        // Drawn here, before the `EditText` draws, so the band sits behind the glyphs rather than
        // over them. The `EditText` has no background of its own to cover it.
        current?.let { line ->
            val row = line - 1
            if (row in first..last) {
                canvas.drawRect(
                    gutterWidth.toFloat(),
                    layout.getLineTop(row) + shift,
                    width.toFloat(),
                    layout.getLineBottom(row) + shift,
                    band,
                )
            }
        }

        val radius = dp(4f).toFloat()
        dot.style = if (live) Paint.Style.FILL else Paint.Style.STROKE
        dot.strokeWidth = dp(1.5f).toFloat()
        for (row in first..last) {
            val y = layout.getLineBaseline(row) + shift
            canvas.drawText("${row + 1}", gutterWidth - dp(4f).toFloat(), y, numbers)
            if ((row + 1) in breaks) {
                val middle = (layout.getLineTop(row) + layout.getLineBottom(row)) / 2f + shift
                canvas.drawCircle(dp(9f).toFloat(), middle, radius, dot)
            }
        }
    }

    private fun dp(value: Float): Int =
        TypedValue.applyDimension(
            TypedValue.COMPLEX_UNIT_DIP,
            value,
            context.resources.displayMetrics,
        ).toInt()

    private companion object {
        /** Long enough that a word being typed is spanned once, short enough to feel live. */
        const val DEBOUNCE = 120L
    }
}
