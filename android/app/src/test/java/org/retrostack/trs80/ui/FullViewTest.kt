package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test
import org.retrostack.trs80.R

/**
 * The one button in the screen's top-left corner that puts the toolbar and the status bar away
 * together and brings them back: its icon and words say what a tap will do, and it carries a dot
 * while a message waits where the status bar would have shown it.
 */
class FullViewTest {
    @Test
    fun `with the bars out, the button offers full view`() {
        val plan = fullViewPlan(barsHidden = false)
        assertEquals("arrows out, the screen growing", Icon.FULL_VIEW, plan.icon)
        assertEquals(R.string.hide_the_bars, plan.says)
    }

    @Test
    fun `in full view, the button offers the bars back`() {
        val plan = fullViewPlan(barsHidden = true)
        assertEquals("arrows in, the screen giving the room back", Icon.EXIT_FULL_VIEW, plan.icon)
        assertEquals(R.string.show_the_bars, plan.says)
    }

    @Test
    fun `the bars are out unless full view was chosen`() {
        assertFalse(Chrome().barsHidden)
    }

    @Test
    fun `a dot only in full view, while a message waits, a failure told apart`() {
        assertNull("the status bar shows it", fullViewDot(barsHidden = false, waiting = true, failed = true))
        assertNull("nothing waiting", fullViewDot(barsHidden = true, waiting = false, failed = false))
        assertEquals(Waiting.MESSAGE, fullViewDot(barsHidden = true, waiting = true, failed = false))
        assertEquals(Waiting.FAILURE, fullViewDot(barsHidden = true, waiting = true, failed = true))
    }
}
