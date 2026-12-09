package org.retrostack.trs80.ui

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The status bar with lamps a finger's size. At 30 dp each they were too small to hit, and on a
 * phone held upright the row already ran off the edge, the speaker's switch with it.
 */
class StatusBarLayoutTest {
    @Test
    fun `the lamps share the readouts' line only where all of it fits`() {
        // 204 dp of readouts, seven 48 dp lamps, the bar's edges and room for a message.
        val needed = 204f + 7 * 48f + 20f + 80f
        assertTrue(statusOnOneLine(needed))
        assertTrue("a phone on its side", statusOnOneLine(780f))
        assertFalse("a phone held upright", statusOnOneLine(411f))
        assertFalse(statusOnOneLine(needed - 1f))
    }
}
