package org.retrostack.trs80.ui

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The status bar, as tall as its content: one line of readouts and lamps drawn at 20 in boxes
 * 28 dp tall. Each lamp was a 48 dp square, which made the bar 56 dp on a phone on its side, where
 * the height is the one thing there is too little of.
 */
class StatusBarLayoutTest {
    @Test
    fun `the lamps share the readouts' line only where all of it fits`() {
        // The three readouts, seven lamps, the bar's edges and the least of a message.
        val needed = 62f + 56f + 60f + 7 * 40f + 2 * 10f + 32f
        assertTrue(statusOnOneLine(needed))
        assertFalse(statusOnOneLine(needed - 1f))
        assertTrue("a phone on its side", statusOnOneLine(780f))
        assertTrue("a small phone on its side, beside a navigation bar", statusOnOneLine(521f))
        assertFalse("a phone held upright", statusOnOneLine(411f))
    }

    @Test
    fun `a lamp is no taller than the line of text beside it needs`() {
        assertTrue("taller than a lamp's icon", LAMP_H >= 20f)
        assertTrue("no taller than the bar was meant to be", LAMP_H <= 30f)
        assertTrue("wider than tall: the bar has width to spare", LAMP_W > LAMP_H)
    }
}
