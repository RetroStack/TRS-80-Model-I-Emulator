package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.retrostack.trs80.R

/**
 * The rail that puts the toolbar and the status bar away: each chevron points the way its bar
 * will go, each button says what it will do, and the side is the one Settings names.
 */
class RailTest {
    @Test
    fun `with both bars out, each chevron points the way its bar would go`() {
        val plan = railPlan(Chrome())
        assertEquals("the toolbar goes up", Icon.CHEVRON_UP, plan.toolbarIcon)
        assertEquals("the status bar goes down", Icon.CHEVRON_DOWN, plan.statusIcon)
        assertEquals(R.string.hide_the_toolbar, plan.toolbarSays)
        assertEquals(R.string.hide_the_status_bar, plan.statusSays)
    }

    @Test
    fun `with both bars away, each chevron points the way its bar would come back`() {
        val plan = railPlan(Chrome(toolbarHidden = true, statusHidden = true))
        assertEquals(Icon.CHEVRON_DOWN, plan.toolbarIcon)
        assertEquals(Icon.CHEVRON_UP, plan.statusIcon)
        assertEquals(R.string.show_the_toolbar, plan.toolbarSays)
        assertEquals(R.string.show_the_status_bar, plan.statusSays)
    }

    @Test
    fun `the rail is on the right unless Settings puts it on the left`() {
        assertFalse(railPlan(Chrome()).left)
        assertTrue(railPlan(Chrome(railLeft = true)).left)
    }
}
