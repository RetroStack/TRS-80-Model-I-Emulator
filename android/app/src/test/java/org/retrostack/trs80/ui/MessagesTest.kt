package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.retrostack.trs80.Machine.Message

/**
 * The status message: when it leaves the bar, and the recent messages kept behind it.
 *
 * Nothing ever cleared the bar, so a success sat beside the live readouts for the rest of the
 * session; and each message replaced the last, so an error could not be read again or copied.
 */
class MessagesTest {
    private val second = 1_000_000_000L

    @Test
    fun `a success leaves the bar after its lifetime`() {
        val ok = Message("drive 0 ejected", failed = false, at = 0)
        assertEquals(8_000L, ok.remaining(0))
        assertEquals(3_000L, ok.remaining(5 * second))
        assertEquals(0L, ok.remaining(20 * second))
    }

    @Test
    fun `a failure stays until it is replaced or opened`() {
        assertNull(Message("could not read game.cas", failed = true, at = 0).remaining(60 * second))
    }

    @Test
    fun `the newest messages are kept, oldest first`() {
        var kept = emptyList<Message>()
        for (n in 0 until Message.KEPT + 2) {
            kept = Message.keeping(kept, Message("m$n", failed = n % 2 == 1, at = n.toLong()))
        }
        assertEquals(Message.KEPT, kept.size)
        assertEquals("m2", kept.first().text)
        assertEquals("m${Message.KEPT + 1}", kept.last().text)
        assertEquals(true, kept.last().failed)
    }

    @Test
    fun `copied messages are newest first, with failures in words`() {
        val history = listOf(
            Message("drive 0 ejected", failed = false, at = 0),
            Message("could not read game.cas", failed = true, at = 30 * second),
        )
        assertEquals(
            "Error: could not read game.cas (1 min ago)\ndrive 0 ejected (1 min ago)",
            messagesText(history, now = 90 * second),
        )
    }

    @Test
    fun `how long ago reads in the largest whole unit`() {
        assertEquals("just now", ago(0))
        assertEquals("8 s ago", ago(8 * second))
        assertEquals("3 min ago", ago(200 * second))
        assertEquals("2 h ago", ago(7300 * second))
    }
}
