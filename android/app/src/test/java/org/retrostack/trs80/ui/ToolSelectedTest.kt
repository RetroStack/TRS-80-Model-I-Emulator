package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * What the toolbar reports to a screen reader beyond its captions. Keys never said it was on,
 * and the speed slider's position was read as a percent.
 */
class ToolSelectedTest {
    @Test
    fun `Keys and Pad say whether they are on, and the rest have no such state`() {
        assertEquals(true, toolSelected(Tool.KEYS, keyboardOpen = true, padOn = false))
        assertEquals(false, toolSelected(Tool.KEYS, keyboardOpen = false, padOn = true))
        assertEquals(true, toolSelected(Tool.PAD, keyboardOpen = false, padOn = true))
        assertNull(toolSelected(Tool.MEDIA, keyboardOpen = true, padOn = true))
        assertNull(toolSelected(Tool.SAVE, keyboardOpen = true, padOn = true))
    }

    @Test
    fun `the speed is said as the caption shows it`() {
        assertEquals("1x", speedSays(1.0))
        assertEquals("1.5x", speedSays(1.5))
        assertEquals("20x", speedSays(20.0))
        assertEquals("Max", speedSays(0.0))
    }

    @Test
    fun `a terse caption is said in full`() {
        assertEquals("Screenshot", Tool.SHOT.label)
        assertEquals("Write disks back", Tool.WRITE.label)
        assertEquals("Load State", Tool.LOAD.label)
        assertEquals("Save State", Tool.SAVE.label)
        for (tool in Tool.entries) {
            assertTrue("${tool.name} says less than it shows", tool.label.length >= tool.caption.length)
        }
    }
}
