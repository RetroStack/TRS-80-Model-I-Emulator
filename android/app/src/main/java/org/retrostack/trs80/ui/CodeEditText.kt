package org.retrostack.trs80.ui

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.text.InputType
import android.text.Spanned
import android.text.style.ForegroundColorSpan
import android.util.TypedValue
import android.view.Gravity
import android.view.InputDevice
import android.view.ActionMode
import android.view.KeyEvent
import android.view.Menu
import android.view.MenuItem
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.TextView
import androidx.core.view.AccessibilityDelegateCompat
import androidx.core.view.ViewCompat
import androidx.core.view.accessibility.AccessibilityNodeInfoCompat
import androidx.core.view.WindowInsetsCompat
import org.retrostack.trs80.EditorKey
import org.retrostack.trs80.Tip
import org.retrostack.trs80.editorKeyOf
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

    /**
     * What the word at a place in the source holds — the whole buffer, and the place in UTF-16
     * units — or null when it holds nothing worth saying. Asked when a word is tapped while the
     * source is not being typed in, or when a mouse rests on one.
     */
    var onInspect: (String, Int) -> Tip? = { _, _ -> null }

    /**
     * A hardware keyboard's Ctrl or Meta shortcut while the source has the focus: true when the
     * editor acted on it. Ctrl+S, B, L and R are the assembler's, as on the desktop; every other
     * key is the text's.
     */
    var onShortcut: (EditorKey) -> Boolean = { false }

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

    /**
     * The bubble a tapped word's value shows in, over the text and above the word.
     *
     * Declared before the text view, which can scroll — and so hide the bubble — while it is
     * still being set up.
     */
    private val bubble = TextView(context).apply {
        visibility = GONE
        typeface = Typeface.MONOSPACE
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
        setPadding(dp(8f), dp(5f), dp(8f), dp(5f))
        elevation = dp(6f).toFloat()
        background = GradientDrawable().apply { cornerRadius = dp(6f).toFloat() }
    }

    /** The tip in the bubble, while there is one. */
    private var shownTip: Tip? = null

    /**
     * Whether the tip in the bubble is the mouse's. A press of the mouse's button ends its hover
     * before the press arrives, and that must not take away a tip a tap showed: the press is a tap
     * of its own, and on the same word it is for the text.
     */
    private var shownByHover = false
    private val hideLater = Runnable { hideTip() }

    val editor = object : EditText(context) {
        // The text scrolls inside the `EditText`, and nothing tells the parent — which draws the
        // line numbers, the marks and the band. Without this they are drawn once, against the
        // first screenful, and stay there while the text moves under them.
        override fun onScrollChanged(horiz: Int, vert: Int, oldHoriz: Int, oldVert: Int) {
            super.onScrollChanged(horiz, vert, oldHoriz, oldVert)
            this@CodeEditText.invalidate()
            // The word it named has moved out from under it.
            this@CodeEditText.hideTip()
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

    /** Whether the touch in progress may be a tap asking what a word holds. */
    private var inspectTouch = false

    /** The tip that was showing when the touch in progress began. */
    private var tipOnDown: Tip? = null

    /** Where a mouse is resting in the text, and the wait before its value shows. */
    private var hoverAt: Int? = null
    private val hoverShow = Runnable {
        val at = hoverAt ?: return@Runnable
        onInspect(source(), at)?.let { showTip(it, byHover = true) } ?: hideTip()
    }

    init {
        addView(
            editor,
            LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT),
        )
        addView(
            bubble,
            LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT),
        )
        setWillNotDraw(false)
        editor.setOnFocusChangeListener { _, has -> onFocus(has) }
        // For a screen reader: what the field is, a breakpoint without the gutter, and the way to
        // the line the machine stopped on. The gutter is drawn, so a tap on a line number, the
        // only way to set one, was never offered; and nothing found the stopped line.
        ViewCompat.setAccessibilityDelegate(editor, object : AccessibilityDelegateCompat() {
            override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfoCompat) {
                super.onInitializeAccessibilityNodeInfo(host, info)
                info.hintText = "Assembly source"
            }
        })
        ViewCompat.addAccessibilityAction(editor, "Toggle breakpoint on this line") { _, _ ->
            onGutterTap(lineOf(source(), editor.selectionStart))
            true
        }
        ViewCompat.addAccessibilityAction(editor, "Go to the line the machine stopped on") { _, _ ->
            val line = current ?: return@addAccessibilityAction false
            editor.setSelection(lineStart(source(), line))
            showLine(line)
            true
        }
        // Toggle breakpoint in the menu a tap on the caret or a selection brings up: the line
        // numbers it otherwise takes are about 16 dp tall.
        val breakpointItem = object : ActionMode.Callback {
            override fun onCreateActionMode(mode: ActionMode, menu: Menu): Boolean {
                menu.add(Menu.NONE, TOGGLE_BREAKPOINT, Menu.CATEGORY_SECONDARY, "Toggle breakpoint")
                return true
            }
            override fun onPrepareActionMode(mode: ActionMode, menu: Menu) = false
            override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
                if (item.itemId != TOGGLE_BREAKPOINT) return false
                onGutterTap(lineOf(source(), editor.selectionStart))
                mode.finish()
                return true
            }
            override fun onDestroyActionMode(mode: ActionMode) = Unit
        }
        editor.customInsertionActionModeCallback = breakpointItem
        editor.customSelectionActionModeCallback = breakpointItem
        // A value shown in the bubble is read out as it appears: it was there for four seconds,
        // and silent.
        ViewCompat.setAccessibilityLiveRegion(bubble, ViewCompat.ACCESSIBILITY_LIVE_REGION_POLITE)
        // A mouse, on a tablet or a Chromebook, can do what a desktop's pointer does: rest on a
        // word and be told what it holds.
        editor.setOnHoverListener { _, ev ->
            if (ev.isFromSource(InputDevice.SOURCE_MOUSE)) {
                when (ev.actionMasked) {
                    MotionEvent.ACTION_HOVER_MOVE -> {
                        // In the text view's coordinates, which [charAt] takes in this one's.
                        val at = charAt(ev.x + editor.left, ev.y + editor.top)
                        if (at != hoverAt) {
                            hoverAt = at
                            removeCallbacks(hoverShow)
                            val same = at != null &&
                                shownTip?.let { at in it.start until it.start + it.len } == true
                            if (!same) hideTip()
                            if (at != null) postDelayed(hoverShow, HOVER_MS)
                        }
                    }
                    MotionEvent.ACTION_HOVER_EXIT -> {
                        hoverAt = null
                        removeCallbacks(hoverShow)
                        if (shownByHover) hideTip()
                    }
                }
            }
            false
        }
        editor.addTextChangedListener(
            object : android.text.TextWatcher {
                override fun afterTextChanged(s: android.text.Editable?) {
                    // The gutter has to keep up with a line being added or removed.
                    invalidate()
                    hideTip()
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
        // The bubble in the text's own colour with its ink reversed, as a tooltip is drawn.
        (bubble.background as GradientDrawable).setColor(text)
        bubble.setTextColor(
            if (android.graphics.Color.luminance(text) > 0.5f) {
                android.graphics.Color.BLACK
            } else {
                android.graphics.Color.WHITE
            },
        )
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
     * A tap in the gutter is a breakpoint, and nothing else; a tap on a word, while nobody is
     * typing, is a question about what it holds.
     *
     * The gutter is the `EditText`'s own left padding, so the text view sees the touch first —
     * and a tap there would move the caret to the start of the line and raise the keyboard. So a
     * touch that starts in the gutter is watched: if it moves past the touch slop it is a scroll
     * and is left alone; if it lifts without moving, the text view is told the gesture was
     * cancelled rather than finished, and the tap goes to [onGutterTap] instead.
     *
     * A tap on the text is watched the same way while the source is not being typed in. When it
     * lands on a word Rust has a value for, the text view is told it was cancelled and the value
     * shows in a bubble, so stepping through code does not raise a keyboard over the machine with
     * every question. A second tap on that word, or any tap while typing, is a tap on text as it
     * always was. Any touch at all takes the bubble away.
     */
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) {
            val command = event.isCtrlPressed || event.isMetaPressed
            val key = editorKeyOf(event.keyCode, command, event.isShiftPressed)
            if (key != null && onShortcut(key)) return true
        }
        return super.dispatchKeyEvent(event)
    }

    override fun dispatchTouchEvent(ev: MotionEvent): Boolean {
        when (ev.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                gutterTouch = ev.x < gutterWidth
                downX = ev.x
                downY = ev.y
                tipOnDown = shownTip
                hideTip()
                inspectTouch = !gutterTouch && !typing()
            }
            MotionEvent.ACTION_MOVE -> {
                val moved = abs(ev.x - downX) > slop || abs(ev.y - downY) > slop
                if (gutterTouch && moved) gutterTouch = false
                if (inspectTouch && moved) inspectTouch = false
            }
            MotionEvent.ACTION_UP -> {
                if (gutterTouch) {
                    gutterTouch = false
                    cancel(ev)
                    lineAt(ev.y)?.let(onGutterTap)
                    return true
                }
                if (inspectTouch) {
                    inspectTouch = false
                    val quick = ev.eventTime - ev.downTime < ViewConfiguration.getLongPressTimeout()
                    val tip = charAt(ev.x, ev.y)?.takeIf { quick }?.let { onInspect(source(), it) }
                    val again = tip != null && tipOnDown?.start == tip.start
                    if (tip != null && !again) {
                        cancel(ev)
                        showTip(tip)
                        return true
                    }
                }
            }
            MotionEvent.ACTION_CANCEL, MotionEvent.ACTION_POINTER_DOWN -> {
                gutterTouch = false
                inspectTouch = false
            }
        }
        return super.dispatchTouchEvent(ev)
    }

    /** Tell the text view the gesture in progress was cancelled rather than finished. */
    private fun cancel(ev: MotionEvent) {
        val cancel = MotionEvent.obtain(ev).apply { action = MotionEvent.ACTION_CANCEL }
        super.dispatchTouchEvent(cancel)
        cancel.recycle()
    }

    /** Whether the source is being typed in: it has the focus, and the keyboard is up. */
    private fun typing(): Boolean =
        editor.hasFocus() &&
            ViewCompat.getRootWindowInsets(this)?.isVisible(WindowInsetsCompat.Type.ime()) == true

    /**
     * The character under a point in this view, as an offset into the text, or null where there
     * is none — past the end of a line, or below the last.
     *
     * `getOffsetForHorizontal` answers the nearest gap *between* characters, so over the right
     * half of a letter it names the one after; this asks whose box the point is in.
     */
    private fun charAt(x: Float, y: Float): Int? {
        val layout = editor.layout ?: return null
        val lx = x - editor.left - editor.totalPaddingLeft + editor.scrollX
        val ly = y - editor.top - editor.totalPaddingTop + editor.scrollY
        if (lx < 0 || ly < 0 || ly >= layout.height) return null
        val line = layout.getLineForVertical(ly.toInt())
        if (lx > layout.getLineRight(line)) return null
        var at = layout.getOffsetForHorizontal(line, lx)
        if (at > layout.getLineStart(line) && layout.getPrimaryHorizontal(at) > lx) at -= 1
        return at.takeIf { it < layout.getLineEnd(line) }
    }

    /** Show a word's value in the bubble, above the word, or below it at the top of the view. */
    private fun showTip(tip: Tip, byHover: Boolean = false) {
        val layout = editor.layout ?: return
        val length = editor.text?.length ?: return
        if (tip.start < 0 || tip.start + tip.len > length) return
        bubble.text = tip.text
        bubble.measure(
            MeasureSpec.makeMeasureSpec((width - dp(16f)).coerceAtLeast(0), MeasureSpec.AT_MOST),
            MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED),
        )
        val line = layout.getLineForOffset(tip.start)
        val shift = editor.top + editor.totalPaddingTop - editor.scrollY
        val x = editor.left + editor.totalPaddingLeft - editor.scrollX +
            layout.getPrimaryHorizontal(tip.start)
        val edge = dp(4f).toFloat()
        bubble.translationX =
            x.coerceIn(edge, (width - bubble.measuredWidth - edge).coerceAtLeast(edge))
        val above = shift + layout.getLineTop(line) - bubble.measuredHeight - edge
        bubble.translationY = if (above >= 0) above else shift + layout.getLineBottom(line) + edge
        bubble.visibility = VISIBLE
        bubble.bringToFront()
        shownTip = tip
        shownByHover = byHover
        removeCallbacks(hideLater)
        postDelayed(hideLater, TIP_MS)
    }

    private fun hideTip() {
        if (shownTip == null) return
        shownTip = null
        bubble.visibility = GONE
        removeCallbacks(hideLater)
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
        val (start, end) = selectionAt(text, line, column, length) ?: return
        editor.requestFocus()
        editor.setSelection(start, end)
        // Setting the selection moves the caret and tells the scroll nothing, so on a long file
        // the selection lands off screen and the tap looks ignored.
        editor.post {
            val layout = editor.layout ?: return@post
            val row = layout.getLineForOffset(start)
            editor.scrollTo(0, (layout.getLineTop(row) - editor.height / 3).coerceAtLeast(0))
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

        /** How long a tapped word's value stays up when nothing else takes it away. */
        const val TIP_MS = 4000L

        /** How long a mouse rests on a word before its value shows: a desktop's tooltip delay. */
        const val HOVER_MS = 500L

        /** The menu item Toggle breakpoint adds to the text's own menu. */
        const val TOGGLE_BREAKPOINT = 0x7D00
    }
}

/**
 * The selection the assembler's 1-based [line], **byte** [column] and byte [length] name, in
 * UTF-16 units as a text view counts them, or null past the last line. A [length] of 0 or less
 * runs to the end of the line.
 *
 * Lines end at LF only, as the assembler counts them, and a CR before the LF is left off the end
 * of its line. They were split as `lineSequence` splits them, which takes CRLF as one ending,
 * and each was counted one character long, so every CRLF line above the error put the caret one
 * place early.
 */
internal fun selectionAt(text: String, line: Int, column: Int, length: Int): Pair<Int, Int>? {
    if (line < 1 || line > lineOf(text, text.length)) return null
    val at = lineStart(text, line)
    val end = text.indexOf('\n', at).let { if (it < 0) text.length else it }
    val bytes = text.substring(at, end).removeSuffix("\r").toByteArray(Charsets.UTF_8)
    val from = column.coerceIn(0, bytes.size)
    val to = if (length <= 0) bytes.size else (from + length).coerceAtMost(bytes.size)
    val head = String(bytes, 0, from, Charsets.UTF_8).length
    val body = String(bytes, from, to - from, Charsets.UTF_8).length
    val start = (at + head).coerceIn(0, text.length)
    return start to (start + body).coerceIn(start, text.length)
}

/** The 1-based line [offset] is on, in UTF-16 units as a text view counts them. */
internal fun lineOf(text: String, offset: Int): Int {
    val end = offset.coerceIn(0, text.length)
    var line = 1
    for (i in 0 until end) if (text[i] == '\n') line++
    return line
}

/** Where 1-based [line] starts, in UTF-16 units; the end of the text past its last line. */
internal fun lineStart(text: String, line: Int): Int {
    var n = 1
    for (i in text.indices) {
        if (n >= line) return i
        if (text[i] == '\n') n++
    }
    return text.length
}
