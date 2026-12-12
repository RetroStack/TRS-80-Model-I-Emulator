package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The drawn pad's buttons: never taller than two, so a thumb reaches each without looking, the
 * first always at the bottom of the column nearest the edge; and a pad that would not fit beside
 * its stick is drawn smaller rather than over it.
 */
class PadGridTest {
    @Test
    fun `one or two buttons are a column, as they always were`() {
        assertEquals(1, buttonColumns(1))
        assertEquals(1, buttonColumns(2))
        assertEquals(0 to 0, buttonSlot(0, 2))
        assertEquals("the second above the first", 0 to 1, buttonSlot(1, 2))
    }

    @Test
    fun `more buttons are two high and as wide as it takes`() {
        assertEquals(2, buttonColumns(3))
        assertEquals(2, buttonColumns(4))
        assertEquals(3, buttonColumns(5))
        assertEquals(3, buttonColumns(6))
        for (n in 1..6) assertTrue("$n buttons are at most two high", buttonRows(n) <= 2)
    }

    @Test
    fun `every button has a place of its own, the first under the thumb`() {
        for (n in 1..6) {
            val slots = (0 until n).map { buttonSlot(it, n) }
            assertEquals("$n buttons share a place: $slots", n, slots.toSet().size)
            assertEquals(0 to 0, slots[0])
            slots.forEach { (column, row) ->
                assertTrue(column < buttonColumns(n))
                assertTrue(row < buttonRows(n))
            }
        }
    }

    @Test
    fun `the size asked for is kept where it fits`() {
        assertEquals(1.0f, padFit(900f, 400f, 100, 2), 0.001f)
        assertEquals(1.4f, padFit(1200f, 600f, 140, 2), 0.001f)
    }

    @Test
    fun `six buttons at the largest size shrink to fit a phone on its side`() {
        // A phone at 640 by 400 dp, less the rail: the stick and a three-wide grid at 140% need
        // over 700.
        val fit = padFit(560f, 330f, 140, 6)
        assertTrue("drawn at $fit", fit < 1.4f)
        val stick = 150f * fit
        val grid = (3 * 76f + 2 * 14f) * fit
        assertTrue("the stick and the grid overlap at $fit", 18f + stick + 24f + grid + 18f <= 560f + 0.5f)
    }
}
