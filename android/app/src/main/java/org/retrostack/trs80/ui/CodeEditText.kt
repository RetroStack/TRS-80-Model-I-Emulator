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
import android.view.ViewGroup
import android.widget.EditText
import android.widget.FrameLayout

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

    /** Called with the whole buffer whenever it changes. */
    var onTextChanged: (String) -> Unit = {}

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

    private val gutterWidth = dp(44f)

    val editor = EditText(context).apply {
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

    init {
        addView(
            editor,
            LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT),
        )
        setWillNotDraw(false)
        editor.addTextChangedListener(
            object : android.text.TextWatcher {
                override fun afterTextChanged(s: android.text.Editable?) {
                    // The gutter has to keep up with a line being added or removed.
                    invalidate()
                    onTextChanged(s?.toString() ?: "")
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
        val was = onTextChanged
        onTextChanged = {}
        editor.setText(text)
        onTextChanged = was
        invalidate()
    }

    fun source(): String = editor.text?.toString() ?: ""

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

    /** Colours, which an `AndroidView` cannot read from the Compose theme. */
    fun paint(text: Int, dim: Int) {
        editor.setTextColor(text)
        editor.setHintTextColor(dim)
        numbers.color = dim
        numbers.textSize = editor.textSize * 0.85f
        invalidate()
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

    override fun onScrollChanged(l: Int, t: Int, oldl: Int, oldt: Int) {
        super.onScrollChanged(l, t, oldl, oldt)
        colourVisible()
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
        for (row in first..last) {
            val y = layout.getLineBaseline(row) - editor.scrollY + editor.paddingTop
            canvas.drawText("${row + 1}", gutterWidth.toFloat(), y.toFloat(), numbers)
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
