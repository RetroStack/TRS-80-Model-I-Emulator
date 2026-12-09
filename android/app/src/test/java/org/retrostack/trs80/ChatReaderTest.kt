package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * The chat tab reads the transcript only when the chat has moved on. It decoded the whole of it
 * ten times a second for as long as an answer was coming in, and the version that says whether
 * anything changed went unasked.
 */
class ChatReaderTest {
    private var version = 0L
    private var reads = 0
    private val reader = ChatReader({ version }) {
        reads++
        ChatState(version = version)
    }

    @Test
    fun `the state is read the first time, and then only when the version moves`() {
        val first = reader.next(ChatState())
        assertEquals(1, reads)
        assertEquals(0L, first?.version)

        assertNull("nothing moved", reader.next(first!!))
        assertNull(reader.next(first))
        assertEquals(1, reads)

        version = 3
        val moved = reader.next(first)
        assertEquals(2, reads)
        assertEquals(3L, moved?.version)
        assertNull(reader.next(moved!!))
        assertEquals(2, reads)
    }
}
