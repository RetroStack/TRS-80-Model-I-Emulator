package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * How the editor shares its height out, checked as rules rather than as numbers that happen to
 * come out right.
 *
 * In pixels, as the layout has them: controls 300 high, tabs 60 and a status bar 50, with the
 * source and the open panel given 100 at least and the panel 400 at most, and the chat 250 at
 * least.
 */
class EditorLayoutTest {

    private fun share(
        visible: Int,
        open: Boolean = true,
        typing: Boolean = false,
        chat: Int = 0,
        chatting: Boolean = false,
    ) = split(
        visible, TOP, TABS, STATUS,
        open = open, typing = typing, least = LEAST, most = MOST, chat = chat, chatting = chatting,
    )

    /** Enough for the source and the open panel at their least, with nothing left over. */
    private val roomy = TOP + TABS + STATUS + 2 * LEAST

    /** The same, with the chat open. */
    private val roomyChat = TOP + TABS + STATUS + LEAST + CHAT

    @Test
    fun `a tall sheet gives the panel its most and the source the rest`() {
        val s = share(2000)
        assertEquals(MOST, s.body)
        assertEquals(2000 - TOP - TABS - STATUS - MOST, s.source)
    }

    @Test
    fun `a shorter sheet shares what is left evenly between the source and the panel`() {
        assertEquals(Split(source = 150, body = 150), share(TOP + TABS + STATUS + 300))
    }

    @Test
    fun `folding the panel gives its room to the source rather than leaving a gap`() {
        for (visible in listOf(roomy, 800, 2000)) {
            val open = share(visible)
            val folded = share(visible, open = false)
            assertEquals(0, folded.body)
            assertEquals("at $visible", open.source + open.body, folded.source)
        }
    }

    // Filled exactly, so the foot of the status bar is on the bottom edge of the screen.
    @Test
    fun `with room for them the parts fill exactly the height that shows`() {
        for (visible in roomy..3000 step 7) {
            for (open in listOf(true, false)) {
                val s = share(visible, open)
                assertEquals("at $visible", visible, TOP + s.source + TABS + s.body + STATUS)
            }
        }
    }

    // Below that, the parts scroll instead: a source a line high is no source at all.
    @Test
    fun `short of room the source and the open panel keep their least`() {
        for (visible in 0 until roomy) {
            val s = share(visible)
            assertTrue("the source at $visible", s.source >= LEAST)
            assertTrue("the panel at $visible", s.body >= LEAST)
            val column = TOP + s.source + TABS + s.body + STATUS
            assertTrue("more than shows at $visible", column > visible)
            val folded = share(visible, open = false)
            assertEquals("folded at $visible", 0, folded.body)
            assertTrue("the folded source at $visible", folded.source >= LEAST)
        }
    }

    // A drag upwards only ever gives room.
    @Test
    fun `more of the sheet on the screen never means less of anything`() {
        for (chat in listOf(0, CHAT)) {
            for (open in listOf(true, false)) {
                var last = share(0, open, chat = chat)
                for (visible in 1..3000) {
                    val s = share(visible, open, chat = chat)
                    assertTrue("the source at $visible", s.source >= last.source)
                    assertTrue("the panel at $visible", s.body >= last.body)
                    last = s
                }
            }
        }
    }

    // In the least another panel is given, the chat would be its prompt and nothing else.
    @Test
    fun `the open chat keeps room for a conversation however short the sheet`() {
        for (visible in 0 until roomyChat) {
            val s = share(visible, chat = CHAT)
            assertTrue("the chat at $visible", s.body >= CHAT)
            assertTrue("the source at $visible", s.source >= LEAST)
            val column = TOP + s.source + TABS + s.body + STATUS
            assertTrue("more than shows at $visible", column > visible)
        }
    }

    // A conversation uses whatever it is given, so the chat is not held to the panels' most.
    @Test
    fun `the open chat has half of what is left, past the most of the other panels`() {
        val rest = 2000 - TOP - TABS - STATUS
        assertEquals(Split(source = rest - rest / 2, body = rest / 2), share(2000, chat = CHAT))
        assertTrue(share(2000, chat = CHAT).body > MOST)
        for (visible in roomyChat..3000 step 7) {
            val s = share(visible, chat = CHAT)
            assertEquals("at $visible", visible, TOP + s.source + TABS + s.body + STATUS)
        }
    }

    @Test
    fun `a folded chat gives the source its room as any panel does`() {
        for (visible in listOf(0, roomyChat, 2000)) {
            assertEquals("at $visible", share(visible, open = false), share(visible, open = false, chat = CHAT))
        }
    }

    // The keyboard can leave less than the controls need, and the lines being typed still show.
    @Test
    fun `while typing the source has the whole of what shows`() {
        for (visible in listOf(LEAST, TOP - 1, 700)) {
            for (open in listOf(true, false)) {
                val s = share(visible, open, typing = true)
                assertEquals("at $visible", Split(source = visible, body = 0), s)
            }
        }
    }

    // Squeezed to nothing, the text view would lose the focus and the keyboard with it.
    @Test
    fun `while typing the source keeps its least however little shows`() {
        for (visible in listOf(0, 1, LEAST - 1)) {
            val s = share(visible, typing = true)
            assertEquals("at $visible", Split(source = LEAST, body = 0), s)
        }
    }

    // The keyboard is up for the chat's prompt: the prompt and the newest of the conversation
    // are what has to show, and the source waits at no height for the keyboard to go.
    @Test
    fun `while chatting the open panel has the whole of what shows`() {
        for (visible in listOf(LEAST, TOP - 1, 700)) {
            assertEquals("at $visible", Split(source = 0, body = visible), share(visible, chatting = true))
        }
        assertEquals(Split(source = 0, body = LEAST), share(1, chatting = true))
        assertEquals(share(700), share(700, chatting = false))
    }

    private companion object {
        const val TOP = 300
        const val TABS = 60
        const val STATUS = 50
        const val LEAST = 100
        const val MOST = 400
        const val CHAT = 250
    }
}
