package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.retrostack.trs80.ui.capHeight
import org.retrostack.trs80.ui.keyboardHeight
import org.retrostack.trs80.ui.startsWithKeyboard

/**
 * How tall the drawn keyboard's caps are. Fixed at 46 dp the keyboard took about 250 dp, and on a
 * phone on its side, with the toolbar and the status bar, it left the emulated screen 0 to 75 dp
 * tall.
 */
class KeyHeightTest {
    private val rows = 5
    private val reserved = 92f

    @Test
    fun `a tall screen keeps full size caps`() {
        assertEquals(46f, capHeight(column = 900f, reserved = reserved, rows = rows))
    }

    @Test
    fun `caps shrink so the screen keeps a third of the column, down to a floor`() {
        for (column in listOf(360f, 393f, 412f, 480f, 600f, 700f)) {
            val cap = capHeight(column, reserved, rows)
            assertTrue("$column: $cap", cap in 24f..46f)
            val screen = column - reserved - keyboardHeight(cap, rows)
            if (cap > 24f) assertTrue("$column: screen $screen", screen >= column * 0.35f)
        }
    }

    @Test
    fun `a phone on its side starts with the keyboard put away`() {
        assertTrue(startsWithKeyboard(column = 800f))
        assertTrue(!startsWithKeyboard(column = 360f))
    }
}
