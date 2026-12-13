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

    // The window's safe insets on a phone on its side: a cutout on the left, the status bar on
    // top, the navigation bar on the right, and a gesture strip along the bottom.
    private val safe = Edges(left = 32f, top = 24f, right = 48f, bottom = 16f)

    @Test
    fun `with the bars out, each bar clears its own edge and the screen only the sides`() {
        val c = clearances(safe, barsHidden = false, inspectorBeside = false)
        assertEquals(Edges(32f, 24f, 48f, 0f), c.toolbar)
        assertEquals(Edges(32f, 0f, 48f, 16f), c.status)
        assertEquals("the bars hold the top and the bottom", Edges(32f, 0f, 48f, 0f), c.overlays)
        assertEquals(Edges(32f, 0f, 48f, 0f), c.keys)
    }

    @Test
    fun `in full view the overlays clear every edge, and the keys only the sides`() {
        val c = clearances(safe, barsHidden = true, inspectorBeside = false)
        assertEquals(Edges(32f, 24f, 48f, 16f), c.overlays)
        assertEquals("the keys reach the bottom edge", Edges(32f, 0f, 48f, 0f), c.keys)
    }

    @Test
    fun `beside the screen, the inspector takes the right-hand edge`() {
        val c = clearances(safe, barsHidden = false, inspectorBeside = true)
        assertEquals(0f, c.toolbar.right)
        assertEquals(0f, c.status.right)
        assertEquals(0f, c.overlays.right)
        assertEquals(0f, c.keys.right)
        assertEquals(Edges(0f, 24f, 48f, 16f), c.inspector)
        assertEquals("the left is still the screen's", 32f, c.keys.left)
    }
}
