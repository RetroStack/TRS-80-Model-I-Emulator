package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The editor's controls are one row of icons, which fits a phone on its side: the narrowest the
 * app is checked on is 569 dp, less the sheet's 16 dp margins either side.
 */
class EditorBarTest {
    @Test
    fun `the editor's row fits a phone on its side`() {
        assertTrue("the row is ${editorBarWidth()} dp", editorBarWidth() <= 569f - 32f)
    }

    @Test
    fun `the row is the origin, ten buttons and two rules`() {
        assertEquals(ORIGIN_W + ORIGIN_GAP + 10 * ICON_ONLY_W + 2 * GROUP_RULE_W, editorBarWidth(), 0.001f)
    }
}
