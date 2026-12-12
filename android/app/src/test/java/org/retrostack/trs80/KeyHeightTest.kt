package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.retrostack.trs80.ui.KEYBOARD_SHARE
import org.retrostack.trs80.ui.keyboardHeight
import org.retrostack.trs80.ui.overlayCapHeight
import org.retrostack.trs80.ui.startsWithKeyboard

/**
 * How tall the drawn keyboard's caps are. It hovers over the screen rather than sitting under it,
 * so it is sized from the screen box it covers: docked under the screen on a phone on its side, it
 * left the picture 0 to 75 dp tall.
 */
class KeyHeightTest {
    private val rows = 5

    @Test
    fun `a tall screen keeps full size caps`() {
        assertEquals(46f, overlayCapHeight(box = 900f, rows = rows))
    }

    @Test
    fun `caps shrink so the keyboard covers no more than its share of the box, down to a floor`() {
        for (box in listOf(200f, 238f, 260f, 300f, 360f, 480f, 600f, 700f)) {
            val cap = overlayCapHeight(box, rows)
            assertTrue("$box: $cap", cap in 24f..46f)
            if (cap > 24f) {
                val covered = keyboardHeight(cap, rows)
                assertTrue("$box: covers $covered", covered <= box * KEYBOARD_SHARE)
            }
        }
    }

    @Test
    fun `with both bars put away a phone on its side gets bigger caps`() {
        assertTrue(overlayCapHeight(box = 356f, rows = rows) > overlayCapHeight(box = 238f, rows = rows))
    }

    @Test
    fun `a phone on its side starts with the keyboard put away`() {
        assertTrue(startsWithKeyboard(column = 800f))
        assertTrue(!startsWithKeyboard(column = 360f))
    }
}
