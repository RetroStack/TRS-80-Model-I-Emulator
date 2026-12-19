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

    // The window's safe insets on a phone on its side: a cutout at each side, deeper on the right,
    // the status bar on top, and a gesture navigation strip along the bottom.
    private val safe = Edges(left = 32f, top = 24f, right = 48f, bottom = 16f)

    @Test
    fun `with the bars out, each bar clears its own edge and the screen only the sides`() {
        val c = clearances(safe, barsHidden = false, inspectorBeside = false)
        assertEquals(Edges(32f, 24f, 48f, 0f), c.toolbar)
        assertEquals("the status bar does its own bottom (see statusBottom)", Edges(32f, 0f, 48f, 0f), c.status)
        assertEquals("the inspector still clears the whole strip", 16f, c.inspector.bottom)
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

    @Test
    fun `a one-line status bar reaches into a gesture strip, but never under what can be tapped`() {
        assertEquals("on the edge, beside the gesture handle", 0f, statusBottom(oneLine = true, safeBottom = 16f, hardBottom = 0f))
        assertEquals("above three-button navigation", 48f, statusBottom(oneLine = true, safeBottom = 48f, hardBottom = 48f))
        assertEquals("never more than the whole inset", 16f, statusBottom(oneLine = true, safeBottom = 16f, hardBottom = 24f))
    }

    @Test
    fun `a two-line status bar keeps the whole strip, so the handle never sits on its lamps`() {
        assertEquals(16f, statusBottom(oneLine = false, safeBottom = 16f, hardBottom = 0f))
    }
}
