package org.retrostack.trs80.ui

import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The tip a first launch shows. The machine asks MEM SIZE? and waits, and nothing said what to
 * press or where software comes from.
 */
class FirstRunTest {
    @Test
    fun `the tip says what to press and names the Media button by its caption`() {
        val tip = firstRunTip()
        assertTrue(tip, tip.contains("ENTER"))
        assertTrue(tip, tip.contains("MEM SIZE?"))
        assertTrue(tip, tip.contains(Tool.MEDIA.caption))
    }
}
