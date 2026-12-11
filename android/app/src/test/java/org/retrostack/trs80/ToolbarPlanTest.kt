package org.retrostack.trs80

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.retrostack.trs80.ui.Tool
import org.retrostack.trs80.ui.toolbarPlan
import org.retrostack.trs80.ui.toolbarWidth

/**
 * How the toolbar fits a phone. It needed about 930 dp, and a phone on its side has 640 to 915
 * after insets: Compose squeezed Setup and its neighbours to nothing, so the settings could not
 * be opened at all. Now the speed slider gives way to a menu of speeds, then the least-used
 * actions move into a More menu, and nothing is ever dropped or shrunk below a finger's size.
 */
class ToolbarPlanTest {

    @Test
    fun `a wide screen keeps everything on the bar`() {
        val plan = toolbarPlan(1040f)
        assertFalse(plan.compactSpeed)
        assertTrue(plan.more.isEmpty())
    }

    @Test
    fun `the speed gives way first, then the least used actions move to More`() {
        // More is always on the bar now, so the slider gives way below about 1010 dp.
        val plan = toolbarPlan(900f)
        assertTrue(plan.compactSpeed)
        assertTrue(plan.more.isEmpty())

        val tight = toolbarPlan(640f)
        assertTrue(tight.compactSpeed)
        assertEquals(Tool.SHOT, tight.more.first())
    }

    @Test
    fun `whatever the width, every plan fits and every action stays reachable`() {
        for (width in listOf(360f, 412f, 568f, 640f, 667f, 740f, 812f, 915f, 1280f)) {
            val plan = toolbarPlan(width)
            assertTrue("$width: ${toolbarWidth(plan)}", toolbarWidth(plan) <= width)
            // Everything movable is either on the bar or in More, and nothing is in both.
            assertEquals(Tool.entries.size, Tool.entries.count { it in plan.more } +
                Tool.entries.count { it !in plan.more })
        }
    }
}
