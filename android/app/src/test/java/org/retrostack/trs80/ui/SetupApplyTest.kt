package org.retrostack.trs80.ui

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * What Apply says. It never said how many changes were waiting, though the sheet's KDoc promised
 * it. (The count itself comes from the library, whose own test pins it; `org.json` is a stub in
 * these JVM tests, so the answer's parsing is tested on iOS.)
 */
class SetupApplyTest {
    @Test
    fun `Apply says how many changes`() {
        assertEquals("Apply and restart", applyLabel(0))
        assertEquals("Apply 1 change and restart", applyLabel(1))
        assertEquals("Apply 3 changes and restart", applyLabel(3))
    }
}
