package org.retrostack.trs80.ui

import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.ScrollableState
import androidx.compose.foundation.gestures.scrollable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt

/** How the editor's height is shared out, in pixels: the source's part, and the open panel's. */
data class Split(val source: Int, val body: Int)

/**
 * Share [visible] pixels among the editor's parts, top to bottom: the controls, [top] high; the
 * source; the tabs, [tabs] high; the panel's body; and the status bar, [status] high.
 *
 * The controls, the tabs and the status bar take what they need. The open panel takes half of
 * what that leaves, up to [most], and the source the rest, so folding the panel gives the source
 * its room. Short of room, neither goes below [least], which must not be more than [most]: the
 * parts then add up to more than shows, and all but the status bar scroll.
 *
 * While [typing], the source has all of it. The keyboard has taken half the screen already, and
 * what is left can be shorter than the controls alone: the lines being typed are what has to stay
 * in view. The rest comes back when the keyboard goes. Even then it keeps [least], because a text
 * view squeezed to nothing loses the focus, and the keyboard with it.
 *
 * The chat is a panel unlike the others: in [least] it would be its prompt and nothing else. So
 * while the open panel is the chat, [chat] is the least it takes, rather than 0. It then has half
 * of what is left with no most, as a conversation uses whatever it is given, and never less than
 * [chat]. Short of room the parts scroll, as they do for any panel.
 *
 * While [chatting], with the keyboard up for the chat's prompt, the open panel has all of it, for
 * the same reason as typing: the prompt and the newest of the conversation are what has to stay in
 * view. The source is kept, at no height, so it is still there when the keyboard goes.
 */
internal fun split(
    visible: Int,
    top: Int,
    tabs: Int,
    status: Int,
    open: Boolean,
    typing: Boolean,
    least: Int,
    most: Int,
    chat: Int = 0,
    chatting: Boolean = false,
): Split {
    if (typing) return Split(source = visible.coerceAtLeast(least), body = 0)
    if (chatting) return Split(source = 0, body = visible.coerceAtLeast(least))
    val rest = visible - top - tabs - status
    val body = when {
        !open -> 0
        chat > 0 -> (rest / 2).coerceAtLeast(chat)
        else -> (rest / 2).coerceIn(least, most)
    }
    return Split(source = (rest - body).coerceAtLeast(least), body = body)
}

/** The least the source and the open panel are given before the editor scrolls instead. */
private val PANEL_LEAST = 100.dp

/** The most the open panel takes, however tall the sheet: the rest goes to the source. */
private val PANEL_MOST = 200.dp

/** The least the chat takes: its prompt and its buttons, and a few lines of the conversation. */
private val CHAT_LEAST = 240.dp

/**
 * How far the parts above the status bar are scrolled, when they are taller than the room there
 * is for them.
 */
private class ColumnScroll {
    var offset by mutableFloatStateOf(0f)

    /** How far they can scroll, set each time they are measured. */
    var most = 0

    val state = ScrollableState { delta ->
        val was = offset.coerceIn(0f, most.toFloat())
        offset = (was - delta).coerceIn(0f, most.toFloat())
        was - offset
    }

    /**
     * Scrolls as far down as the parts go, however far that turns out to be once they are
     * measured: placing them holds the offset to [most].
     */
    fun toEnd() {
        offset = Float.MAX_VALUE
    }
}

/**
 * Keeps whatever scroll the editor's parts leave over from reaching the sheet.
 *
 * The sheet takes leftover scroll as a drag of its own, and with no stop short of closed to land
 * on, a quick swipe down on the buttons or the panel would close the editor — an easy thing to do
 * while scrolling. The handle row above the editor is outside this, so it still drags the sheet.
 */
private object KeepInSheet : NestedScrollConnection {
    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource) =
        available

    override suspend fun onPostFling(consumed: Velocity, available: Velocity) = available
}

/**
 * The editor, laid out in the part of its sheet that is on the screen.
 *
 * A sheet being dragged down, or sliding in or out, is not a shorter sheet. It is the whole
 * height, moved partly off the bottom of the screen. Laid out as one column, the status bar would
 * sit at the foot of the sheet, off the screen, for all of that. So this places its parts within
 * the part that shows: the status bar sits on the bottom edge of the screen at every point of a
 * drag. Where the rest do not fit above it, as on a phone on its side, they scroll behind it.
 *
 * It always takes the whole height it is given, whatever is folded or hidden, because the sheet
 * sets its place from its own height: a shorter editor would stop short of the top of the screen,
 * and jump every time the panel folded.
 *
 * [below] is how far the sheet's top edge is below the top of the space it slides in, which is
 * how much of it is off the screen, or null before the sheet has placed itself. It is read while
 * measuring, so a drag lays the parts out again without composing anything. [body] is not
 * measured while the panel is folded. While [chat] says the open panel is the chat, it is given
 * the room a conversation needs, and when it opens the parts scroll down to it, as on a short
 * screen it is below what shows. [status] is given the height from the top of the bar to
 * the foot of the sheet, and has to be opaque: the parts that scroll pass behind it.
 */
@Composable
fun EditorLayout(
    below: () -> Float?,
    open: Boolean,
    typing: Boolean,
    chat: Boolean,
    chatting: Boolean,
    top: @Composable () -> Unit,
    source: @Composable () -> Unit,
    tabs: @Composable () -> Unit,
    body: @Composable () -> Unit,
    status: @Composable () -> Unit,
    modifier: Modifier = Modifier,
) {
    val scroll = remember { ColumnScroll() }
    LaunchedEffect(chat) {
        if (chat) scroll.toEnd()
    }
    Layout(
        listOf(top, source, tabs, body, status),
        modifier.nestedScroll(KeepInSheet).clipToBounds().scrollable(scroll.state, Orientation.Vertical),
    ) { parts, constraints ->
        val full = constraints.maxHeight
        val width = constraints.maxWidth
        // Past its bottom stop the sheet is further down than it is tall, so this is clamped.
        val visible = (full - (below() ?: full.toFloat())).roundToInt().coerceIn(0, full)
        val natural = Constraints(minWidth = width, maxWidth = width, maxHeight = full)
        val controls = parts[0].single().measure(natural)
        val row = parts[2].single().measure(natural)
        // Asked for rather than measured, because the bar is measured once, below, to reach
        // the foot of the sheet.
        val barHeight = parts[4].single().maxIntrinsicHeight(width)
        val share = split(
            visible = visible,
            top = controls.height,
            tabs = row.height,
            status = barHeight,
            open = open,
            typing = typing,
            least = PANEL_LEAST.roundToPx(),
            most = PANEL_MOST.roundToPx(),
            chat = if (chat) CHAT_LEAST.roundToPx() else 0,
            chatting = chatting,
        )
        val text = parts[1].single().measure(Constraints.fixed(width, share.source))
        val panel = parts[3].singleOrNull()
            ?.takeIf { share.body > 0 }
            ?.measure(Constraints.fixed(width, share.body))
        // What is above the status bar, which stays put at the foot of what shows.
        val room = (visible - barHeight).coerceAtLeast(0)
        val column = controls.height + share.source + row.height + share.body
        scroll.most = if (typing || chatting) 0 else (column - room).coerceAtLeast(0)
        val bar = parts[4].single().measure(Constraints.fixed(width, full - room))
        layout(width, full) {
            if (typing) {
                text.place(0, 0)
            } else if (chatting) {
                panel?.place(0, 0)
            } else {
                // Read here, so a scroll places the parts again without measuring them.
                var y = -scroll.offset.roundToInt().coerceIn(0, scroll.most)
                controls.place(0, y)
                y += controls.height
                text.place(0, y)
                y += share.source
                row.place(0, y)
                y += row.height
                panel?.place(0, y)
                // Placed last, so it is drawn over whatever has scrolled behind it.
                bar.place(0, room)
            }
        }
    }
}
