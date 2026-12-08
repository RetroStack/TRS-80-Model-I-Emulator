package org.retrostack.trs80.ui

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Load waits for a quick save, as Write waits for a disk with changes: on a fresh install it was
 * enabled, and pressing it failed.
 */
class ToolEnabledTest {
    @Test
    fun loadWaitsForAQuickSave() {
        assertFalse(toolEnabled(Tool.LOAD, disksDirty = false, quickSaved = false))
        assertTrue(toolEnabled(Tool.LOAD, disksDirty = false, quickSaved = true))
    }

    @Test
    fun writeStillWaitsForChangesAndTheRestAreOn() {
        assertFalse(toolEnabled(Tool.WRITE, disksDirty = false, quickSaved = true))
        assertTrue(toolEnabled(Tool.WRITE, disksDirty = true, quickSaved = false))
        assertTrue(toolEnabled(Tool.SAVE, disksDirty = false, quickSaved = false))
    }
}
