package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.retrostack.trs80.ui.addingLine
import org.retrostack.trs80.ui.keysMatching
import org.retrostack.trs80.ui.stickDirection

/**
 * What the Android polish decided, out of the views: the row shown while a file copies in, the
 * key picker's filter, and the stick's held direction for TalkBack.
 */
class AndroidPolishTest {
    @Test
    fun `a file being copied in is said`() {
        assertEquals("Adding game.dsk…", addingLine("game.dsk"))
        assertNull(addingLine(null))
    }

    @Test
    fun `the key picker filters by what is typed`() {
        val keys = listOf(
            KeyLayout.Assignable(1, "A"),
            KeyLayout.Assignable(2, "BREAK"),
            KeyLayout.Assignable(3, "SPACE"),
            KeyLayout.Assignable(4, "up arrow"),
        )
        assertEquals(keys, keysMatching(keys, ""))
        assertEquals(listOf("BREAK"), keysMatching(keys, "brea").map { it.label })
        assertEquals(listOf("up arrow"), keysMatching(keys, "ARROW").map { it.label })
    }

    @Test
    fun `the stick says where it is held`() {
        assertEquals("centred", stickDirection(0f, 0f, 30))
        assertEquals("centred", stickDirection(0.2f, -0.1f, 30))
        assertEquals("up", stickDirection(0f, -0.9f, 30))
        assertEquals("down and right", stickDirection(0.7f, 0.7f, 30))
        assertEquals("left", stickDirection(-0.9f, 0.1f, 30))
    }
}
